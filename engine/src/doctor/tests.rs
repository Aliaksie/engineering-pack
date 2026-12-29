use super::*;

fn bundle() -> Value {
    json!({"path": "/p", "launcher": true, "runtime": "present", "packVersion": "0.0.5",
        "target": "aarch64-apple-darwin", "executable": "ok", "sha256": "ok"})
}

fn facts() -> Value {
    json!({
        "project": "/repo", "craftVersion": "0.0.5",
        "telemetry": {"local": true, "window": {"first": "2026-11-01T00:00:00Z"}, "lastSeen": [
            {"host": "claude", "package": "craft-delivery", "lifecycle": "before-tool", "packVersion": "0.0.5", "at": "2026-11-09T10:00:00Z"},
            {"host": "codex", "package": "craft-delivery", "lifecycle": "session-start", "packVersion": "0.0.5", "at": "2026-11-09T09:00:00Z"}
        ]},
        "claude": {"installed": true, "packages": [
            {"id": "craft-delivery@craft-capabilities", "scope": "local", "version": "0.0.5", "installedAt": "2026-11-08T00:00:00Z", "bundle": bundle()}
        ], "settings": [
            {"layer": "user", "enabledPlugins": {}, "commands": []},
            {"layer": "local", "enabledPlugins": {"craft-delivery@craft-capabilities": true}, "commands": []}
        ]},
        "codex": {"installed": true, "trust": "trusted", "hooksFeature": null, "commands": [], "packages": [
            {"id": "craft-delivery@engineering-pack", "version": "0.0.5", "enabled": "true", "hooks": 8, "unapproved": 0, "bundle": bundle()}
        ]},
        "overlays": [{"host": "cursor", "present": false, "commands": [], "bundles": []}],
    })
}

/// The configuration checks other than the host's own command rules and how each host ends
/// a failed safety hook or switches hooks off.
fn without_host_rules(report: &Value) -> Vec<Value> {
    report["configuration"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| {
            let name = c["check"].as_str().unwrap();
            !["host-rules", "hook-failure-", "hooks-off-"]
                .iter()
                .any(|prefix| name.starts_with(prefix))
        })
        .cloned()
        .collect()
}

fn host<'a>(report: &'a Value, name: &str) -> &'a Value {
    report["hosts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|h| h["host"] == name)
        .unwrap()
}

#[test]
fn a_working_install_reports_ok_and_does_not_block() {
    let report = report(&facts());
    assert_eq!(report["readOnly"], true);
    assert_eq!(report["blocking"], false);
    assert_eq!(host(&report, "claude")["status"], "ok");
    assert_eq!(host(&report, "codex")["status"], "ok");
    assert_eq!(host(&report, "cursor")["status"], "not-installed");
    assert!(report["next"].as_array().unwrap().is_empty());
}

#[test]
fn a_missing_or_altered_runtime_in_an_enabled_package_blocks() {
    for (field, value) in [
        ("executable", json!("missing")),
        ("sha256", json!("mismatch")),
        ("launcher", json!(false)),
        ("executable", json!("unsupported-platform")),
    ] {
        let mut facts = facts();
        facts["claude"]["packages"][0]["bundle"][field] = value.clone();
        let report = report(&facts);
        assert_eq!(report["blocking"], true, "{field} {value}");
        assert_eq!(host(&report, "claude")["status"], "problem");
    }
    // A disabled package's runtime does not matter.
    let mut facts = facts();
    facts["claude"]["packages"][0]["bundle"]["executable"] = json!("missing");
    facts["claude"]["settings"][1]["enabledPlugins"]["craft-delivery@craft-capabilities"] =
        json!(false);
    let report = report(&facts);
    assert_eq!(report["blocking"], false);
    assert_eq!(host(&report, "claude")["packages"][0]["status"], "off");
}

#[test]
fn an_earlier_releases_launcher_runs_the_bundle_and_is_named_not_blocking() {
    let mut facts = facts();
    facts["claude"]["packages"][0]["bundle"]["launcherPath"] = json!("bin/craft");
    facts["claude"]["statusLine"] = json!({"configured": false, "source": null});
    let report = report(&facts);
    assert_eq!(report["blocking"], false);
    let runtime = &host(&report, "claude")["packages"][0]["checks"][1];
    assert_eq!(runtime["check"], "runtime");
    assert_eq!(runtime["status"], "ok");
    let detail = runtime["detail"].as_str().unwrap();
    assert!(
        detail.contains("launcher bin/craft from a release before 0.0.10"),
        "{detail}"
    );
    assert!(
        detail.contains("installing the current release moves it to support/craft"),
        "{detail}"
    );
    // The setup command doctor offers runs the launcher the bundle has.
    let offer = report["next"][0].as_str().unwrap();
    assert!(offer.contains("'/p/bin/craft' host-setup"), "{offer}");
}

fn hooks_check<'a>(report: &'a Value, name: &str) -> &'a Value {
    host(report, name)["packages"][0]["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["check"] == "hooks")
        .unwrap()
}

#[test]
fn a_hook_of_an_older_version_after_the_install_is_a_session_to_restart_not_a_block() {
    let mut facts = facts();
    // Installed 2026-11-08; the session kept running 0.0.4 on 2026-11-09.
    facts["telemetry"]["lastSeen"][0]["packVersion"] = json!("0.0.4");
    let report = report(&facts);
    assert_eq!(report["blocking"], false);
    let hooks = hooks_check(&report, "claude");
    assert_eq!(hooks["status"], "problem");
    let detail = hooks["detail"].as_str().unwrap();
    assert!(
        detail.contains("installed 0.0.5 at 2026-11-08T00:00:00Z"),
        "{detail}"
    );
    assert!(detail.contains("ran 0.0.4, after the install"), "{detail}");
    assert!(
        report["next"][0]
            .as_str()
            .unwrap()
            .contains("/reload-plugins")
    );
}

#[test]
fn only_hooks_from_before_the_install_leave_activation_unknown_with_a_new_session_to_start() {
    let mut facts = facts();
    facts["telemetry"]["lastSeen"][0]["packVersion"] = json!("0.0.4");
    facts["telemetry"]["lastSeen"][0]["at"] = json!("2026-11-07T00:00:00Z");
    let report = report(&facts);
    assert_eq!(report["blocking"], false);
    let hooks = hooks_check(&report, "claude");
    assert_eq!(hooks["status"], "unknown");
    let detail = hooks["detail"].as_str().unwrap();
    assert!(detail.contains("ran 0.0.4, before the install"), "{detail}");
    assert!(
        detail.contains("activation is not observed yet"),
        "{detail}"
    );
    let next = report["next"][0].as_str().unwrap();
    assert!(
        next.contains("Start a new session (run /reload-plugins"),
        "{next}"
    );
}

#[test]
fn a_hook_of_the_installed_version_names_both_and_is_ok() {
    let report = report(&facts());
    let hooks = hooks_check(&report, "claude");
    assert_eq!(hooks["status"], "ok");
    assert_eq!(
        hooks["detail"],
        "installed 0.0.5 at 2026-11-08T00:00:00Z; last hook before-tool at 2026-11-09T10:00:00Z ran 0.0.5"
    );
}

#[test]
fn codex_uses_its_cache_time_and_a_pending_approval_holds_activation() {
    let mut facts = facts();
    facts["codex"]["packages"][0]["version"] = json!("0.0.6");
    facts["codex"]["packages"][0]["bundle"]["packVersion"] = json!("0.0.6");
    // Cached 2026-11-10, after the last hook of 0.0.5.
    facts["codex"]["packages"][0]["installedMs"] = json!(1_794_268_800_000_i64);
    let report = super::report(&facts);
    let hooks = hooks_check(&report, "codex");
    assert_eq!(hooks["status"], "unknown");
    let detail = hooks["detail"].as_str().unwrap();
    assert!(
        detail.contains("installed 0.0.6 at 2026-11-10T00:00:00.000Z"),
        "{detail}"
    );
    assert!(detail.contains("before the install"), "{detail}");
    // Codex skips hooks it has no approval for: activation waits for it.
    facts["codex"]["packages"][0]["unapproved"] = json!(3);
    let report = super::report(&facts);
    let hooks = hooks_check(&report, "codex");
    assert_eq!(hooks["status"], "unknown");
    let detail = hooks["detail"].as_str().unwrap();
    assert!(
        detail.contains("not active until its hooks are approved"),
        "{detail}"
    );
}

#[test]
fn no_telemetry_is_unknown_never_a_failure() {
    let mut facts = facts();
    facts["telemetry"]["lastSeen"] = json!([]);
    let report = report(&facts);
    assert_eq!(host(&report, "claude")["status"], "unknown");
    facts["telemetry"]["local"] = json!(false);
    let report = super::report(&facts);
    let hooks = &host(&report, "codex")["packages"][0]["checks"];
    assert!(hooks.to_string().contains("telemetry is off"));
}

#[test]
fn codex_trust_approvals_and_duplicates_are_reported() {
    let mut facts = facts();
    facts["codex"]["trust"] = json!("untrusted");
    facts["codex"]["packages"][0]["unapproved"] = json!(3);
    facts["codex"]["commands"] = json!([{"path": "/repo/.codex/hooks.json", "command": "/x/support/craft hook codex before-tool --package craft-delivery"}]);
    let report = report(&facts);
    let codex = host(&report, "codex").to_string();
    assert!(codex.contains("project untrusted"), "{codex}");
    assert!(
        codex.contains("3 of 8 hooks have no recorded approval"),
        "{codex}"
    );
    assert!(codex.contains("Codex runs every matching hook"), "{codex}");
    assert_eq!(report["blocking"], false);
}

#[test]
fn claude_settings_hooks_and_two_marketplaces_are_duplicates() {
    let mut facts = facts();
    facts["claude"]["settings"][0]["commands"] =
        json!(["/x/support/craft hook claude before-tool --package craft-delivery"]);
    let mut second = facts["claude"]["packages"][0].clone();
    second["id"] = json!("craft-delivery@other");
    facts["claude"]["packages"]
        .as_array_mut()
        .unwrap()
        .push(second);
    facts["claude"]["settings"][1]["enabledPlugins"]["craft-delivery@other"] = json!(true);
    let claude = host(&report(&facts), "claude").to_string();
    assert!(
        claude.contains("also registered in user settings"),
        "{claude}"
    );
    assert!(claude.contains("enabled from two marketplaces"), "{claude}");
}

#[test]
fn an_overlay_whose_package_has_no_runtime_blocks() {
    let mut facts = facts();
    let mut missing = bundle();
    missing["executable"] = json!("missing");
    facts["overlays"] = json!([{"host": "cursor", "present": true, "path": "/repo/.cursor/hooks.json", "commands": ["r=\"./packages/craft-delivery\"; …"], "bundles": [missing]}]);
    let report = report(&facts);
    assert_eq!(report["blocking"], true);
    assert_eq!(host(&report, "cursor")["status"], "problem");
}

#[test]
fn claude_refusals_are_named_as_policy_not_a_failed_hook_while_a_package_is_enabled() {
    let refusals = |report: &Value| {
        host(report, "claude")["checks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["check"] == "refusals")
            .cloned()
    };
    let mut facts = facts();
    let found = refusals(&report(&facts)).expect("refusals check");
    assert_eq!(found["status"], "ok");
    let detail = found["detail"].as_str().unwrap();
    assert!(detail.contains("hook error"), "{detail}");
    assert!(detail.contains("not a failed hook"), "{detail}");
    facts["claude"]["settings"][1]["enabledPlugins"]["craft-delivery@craft-capabilities"] =
        json!(false);
    assert!(refusals(&report(&facts)).is_none());
}

#[test]
fn one_claude_package_at_two_scopes_is_not_two_marketplaces() {
    let mut facts = facts();
    let mut user = facts["claude"]["packages"][0].clone();
    user["scope"] = json!("user");
    facts["claude"]["packages"]
        .as_array_mut()
        .unwrap()
        .push(user);
    facts["claude"]["settings"][0]["enabledPlugins"]["craft-delivery@craft-capabilities"] =
        json!(true);
    let claude = host(&report(&facts), "claude").to_string();
    assert!(!claude.contains("two marketplaces"), "{claude}");
}

#[test]
fn codex_judges_the_newest_cached_version_and_names_older_ones() {
    let mut facts = facts();
    let mut old = facts["codex"]["packages"][0].clone();
    old["version"] = json!("0.0.10");
    old["bundle"]["executable"] = json!("unsupported-platform");
    let mut older = old.clone();
    older["version"] = json!("0.0.9");
    let packages = facts["codex"]["packages"].as_array_mut().unwrap();
    packages.insert(0, older);
    packages.push(old);
    // 0.0.10 is newest and cannot run: it blocks.
    let report = report(&facts);
    assert_eq!(report["blocking"], true);
    let codex = host(&report, "codex");
    assert_eq!(codex["packages"].as_array().unwrap().len(), 1);
    assert_eq!(codex["packages"][0]["version"], "0.0.10");
    // An older version that cannot run does not block the newest that can.
    let mut facts = super::tests::facts();
    let mut stale = facts["codex"]["packages"][0].clone();
    stale["version"] = json!("0.0.4");
    stale["bundle"]["executable"] = json!("unsupported-platform");
    facts["codex"]["packages"]
        .as_array_mut()
        .unwrap()
        .push(stale);
    let report = super::report(&facts);
    assert_eq!(report["blocking"], false);
    let codex = host(&report, "codex");
    assert_eq!(codex["packages"][0]["version"], "0.0.5");
    assert_eq!(
        codex["packages"][0]["olderCachedVersions"],
        json!(["0.0.4"])
    );
}

#[test]
fn codex_plugins_enabled_but_not_in_the_cache_are_a_problem_with_the_install_command() {
    let mut facts = facts();
    facts["codex"]["packages"] = json!([]);
    facts["codex"]["configured"] = json!([
        {"id": "craft-delivery@engineering-pack", "enabled": "true"},
        {"id": "craft-review@engineering-pack", "enabled": "false"}
    ]);
    let report = report(&facts);
    let codex = host(&report, "codex");
    assert_eq!(codex["status"], "problem");
    let installed = &codex["checks"][0];
    assert_eq!(installed["check"], "installed");
    assert!(installed["detail"].as_str().unwrap().starts_with(
        "craft-delivery@engineering-pack enabled in config.toml but not in the plugin cache"
    ));
    assert!(report["next"].as_array().unwrap().iter().any(|next| {
        next.as_str()
            .unwrap()
            .contains("`codex plugin add craft-delivery@engineering-pack`")
    }));
    // Nothing fails in the host: Craft is absent, not broken.
    assert_eq!(report["blocking"], false);
    // One enabled plugin missing beside a cached one is named the same way.
    let mut partly = self::facts();
    partly["codex"]["configured"] = json!([
        {"id": "craft-delivery@engineering-pack", "enabled": "true"},
        {"id": "craft-stories@engineering-pack", "enabled": "true"}
    ]);
    let report = self::report(&partly);
    let detail = host(&report, "codex")["checks"][0]["detail"]
        .as_str()
        .unwrap();
    assert!(
        detail.starts_with("craft-stories@engineering-pack enabled"),
        "{detail}"
    );
    // Nothing configured and nothing cached stays not installed.
    let mut none = self::facts();
    none["codex"]["packages"] = json!([]);
    none["telemetry"]["lastSeen"] = json!([]);
    assert_eq!(
        host(&self::report(&none), "codex")["status"],
        "not-installed"
    );
}

#[test]
fn a_host_without_an_install_still_names_the_hook_events_recorded_for_it() {
    let mut facts = facts();
    facts["claude"]["packages"] = json!([]);
    let report = report(&facts);
    let claude = host(&report, "claude");
    assert_eq!(claude["status"], "install-not-visible");
    assert_eq!(claude["configurationVariable"], "CLAUDE_CONFIG_DIR");
    let detail = claude["checks"][0]["detail"].as_str().unwrap();
    assert!(detail.starts_with("last hook before-tool at 2026-11-09T10:00:00Z ran craft-delivery 0.0.5, but no install was found"), "{detail}");
    // A host that never ran a hook here has nothing to add.
    assert!(
        host(&report, "cursor")["checks"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

/// Codex ties a hook approval to the plugin's files: after an update it skips every hook
/// without a message, so the report has to say it.
#[test]
fn codex_approvals_given_to_other_plugin_content_are_a_problem() {
    let mut facts = facts();
    facts["codex"]["packages"][0]["staleApprovals"] = json!(8);
    facts["codex"]["packages"][0]["approvedContent"] = json!("changed");
    let report = report(&facts);
    let codex = host(&report, "codex");
    assert_eq!(codex["status"], "problem");
    let text = codex.to_string();
    assert!(
        text.contains("8 of 8 hook approvals were given to other plugin content"),
        "{text}"
    );
    assert_eq!(report["blocking"], false);
    let next = report["next"].to_string();
    assert!(
        next.contains("Trust craft-delivery@engineering-pack hooks again in Codex with `/hooks` in the terminal or Settings → Hooks in the Codex app and IDE extension"),
        "{next}"
    );

    let approval = |content: Value| {
        let mut facts = self::facts();
        facts["codex"]["packages"][0]["approvedContent"] = content;
        let report = self::report(&facts);
        let checks = host(&report, "codex")["packages"][0]["checks"].clone();
        let found = checks
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["check"] == "approval")
            .unwrap()
            .clone();
        (
            found["status"].as_str().unwrap().to_owned(),
            found["detail"].as_str().unwrap().to_owned(),
        )
    };
    let (status, detail) = approval(json!("match"));
    assert_eq!(status, "ok");
    assert!(detail.contains("given to the installed plugin content"));
    let (status, detail) = approval(json!({"error": "bin/link is neither a file nor a folder"}));
    assert_eq!(status, "unknown");
    assert!(detail.contains("neither a file nor a folder"), "{detail}");
    assert_eq!(approval(json!("not-recorded")).0, "ok");
}

#[test]
fn a_hook_event_of_another_version_does_not_show_the_installed_one_runs() {
    let mut facts = facts();
    facts["codex"]["packages"][0]["version"] = json!("0.0.6");
    facts["codex"]["packages"][0]["bundle"]["packVersion"] = json!("0.0.6");
    let report = report(&facts);
    let codex = host(&report, "codex");
    let hooks = codex["packages"][0]["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["check"] == "hooks")
        .unwrap();
    assert_eq!(hooks["status"], "unknown");
    assert!(
        hooks["detail"]
            .as_str()
            .unwrap()
            .contains("ran 0.0.5, not the installed 0.0.6"),
        "{hooks}"
    );
}

#[test]
fn configuration_names_ignored_fields_an_unusable_file_and_an_unapplied_safety_policy() {
    let mut facts = facts();
    facts["configuration"] = json!({"safety": true, "layers": [
        {"name": "bundled", "values": 30},
        {"name": "user", "file": "/home/u/.config/craft/preferences.json", "state": "loaded",
         "values": 1, "ignored": ["routing.futureSwitch", "futureSection"]}]});
    let report = self::report(&facts);
    let found = without_host_rules(&report);
    assert_eq!(found.len(), 2, "hooks ran on both hosts: {found:?}");
    assert_eq!(found[0]["status"], "ok");
    assert!(
        found[0]["detail"]
            .as_str()
            .unwrap()
            .starts_with("settings read from: user (")
    );
    assert_eq!(found[1]["status"], "unknown");
    let detail = found[1]["detail"].as_str().unwrap();
    assert!(
        detail.starts_with("user layer /home/u/.config/craft/preferences.json: routing.futureSwitch, futureSection not known to craft"),
        "{detail}"
    );

    // No hook of an installed host has run here: the policy has refused nothing for it.
    facts["telemetry"]["lastSeen"] = json!([]);
    let report = self::report(&facts);
    let safety: Vec<&str> = report["configuration"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["check"] == "safety")
        .filter_map(|c| c["detail"].as_str())
        .collect();
    assert_eq!(safety.len(), 2, "{safety:?}");
    assert!(safety[1].contains("codex commands are not checked against it"));
    facts["configuration"]["safety"] = json!(false);
    assert!(
        !self::report(&facts)["configuration"]
            .to_string()
            .contains("safety")
    );

    facts["configuration"] =
        json!({"error": "user layer /p.json: routing.debtMarkers must be boolean"});
    let report = self::report(&facts);
    assert_eq!(report["configuration"][0]["status"], "problem");
    assert!(
        report["next"]
            .to_string()
            .contains("Fix the configuration file")
    );
    assert_eq!(report["blocking"], false);
}

#[test]
fn a_pinned_organization_copy_is_named_and_one_that_differs_is_a_problem() {
    let mut facts = facts();
    facts["configuration"] = json!({"safety": false, "layers": [
        {"name": "bundled", "values": 30},
        {"name": "organization", "file": "/repo/.craft/organization.json", "state": "pinned", "values": 2},
        {"name": "user", "file": "/home/u/.config/craft/preferences.json", "state": "absent", "values": 0},
        {"name": "project", "file": "/repo/.craft/project.json", "state": "loaded", "values": 3}]});
    let report = self::report(&facts);
    let found = report["configuration"].as_array().unwrap();
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(
        found[0]["detail"],
        "settings read from: organization (the project's pinned copy), project (`craft config` explains each value)"
    );

    facts["configuration"]["layers"][1] = json!({"name": "organization",
        "file": "/etc/craft/organization.json", "state": "loaded", "values": 2,
        "pin": {"file": "/repo/.craft/organization.json", "state": "differs"}});
    let report = self::report(&facts);
    let drift = &report["configuration"][1];
    assert_eq!(drift["status"], "problem");
    assert!(
        drift["detail"].as_str().unwrap().starts_with(
            "/repo/.craft/organization.json differs from /etc/craft/organization.json"
        ),
        "{drift}"
    );
    assert!(
        report["next"]
            .to_string()
            .contains("craft config --sync --apply")
    );
    assert_eq!(report["blocking"], false);
    facts["configuration"]["layers"][1]["pin"]["state"] = json!("matches");
    assert_eq!(
        self::report(&facts)["configuration"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn nothing_recorded_is_not_held_against_a_safety_policy_or_a_version() {
    // Telemetry off: no event is recorded, so a policy is not reported as unapplied.
    let mut facts = facts();
    facts["configuration"] = json!({"safety": true, "layers": []});
    facts["telemetry"] = json!({"local": false, "lastSeen": []});
    assert!(without_host_rules(&report(&facts)).is_empty());
    // An event that names no version, and a cache folder named unlike the pack version.
    let mut facts = self::facts();
    facts["telemetry"]["lastSeen"][1]
        .as_object_mut()
        .unwrap()
        .remove("packVersion");
    facts["codex"]["packages"][0]["version"] = json!("0.0.5-77c10e110b37");
    let report = report(&facts);
    assert_eq!(host(&report, "codex")["status"], "ok", "{report}");
}

#[test]
fn secret_files_name_claudes_own_deny_rules_or_offer_them_without_writing() {
    let secret = |report: &Value| {
        report["configuration"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["check"] == "secret-files")
            .cloned()
    };
    let mut facts = facts();
    facts["configuration"] = json!({"safety": true, "secretFiles": true, "layers": []});
    let without = report(&facts);
    let check = secret(&without).unwrap();
    assert_eq!(check["status"], "off");
    let offer = without["next"].as_array().unwrap().iter().find_map(|n| {
        n.as_str().filter(|n| {
            n.contains("Read(**/.env)")
                && n.contains("craft doctor --deny-secret-files")
                && n.contains("does not write")
        })
    });
    assert!(offer.is_some(), "{without}");
    assert_eq!(without["blocking"], false);

    facts["claude"]["settings"][0]["deny"] = json!(["Bash(rm:*)", "Read(./.env)"]);
    let with = report(&facts);
    let check = secret(&with).unwrap();
    assert_eq!(check["status"], "ok");
    assert!(check["detail"].as_str().unwrap().contains("user settings"));
    let about_claude = |n: &&Value| n.as_str().is_some_and(|n| n.contains("in Claude"));
    assert!(
        !with["next"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| about_claude(&n)),
        "{with}"
    );

    // Rule left out, or no Claude package here: nothing to say.
    facts["configuration"]["secretFiles"] = json!(false);
    assert!(secret(&report(&facts)).is_none());
    let mut facts = self::facts();
    facts["configuration"] = json!({"safety": true, "secretFiles": true, "layers": []});
    facts["claude"] = json!({"installed": false});
    assert!(secret(&report(&facts)).is_none());
}

#[test]
fn secret_files_name_what_codex_and_cursor_keep_from_the_model_themselves() {
    let named = |report: &Value, name: &str| {
        report["configuration"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["check"] == name)
            .cloned()
    };
    let offered = |report: &Value, host: &str| {
        report["next"].as_array().unwrap().iter().any(|n| {
            n.as_str()
                .is_some_and(|n| n.contains(host) && n.contains("does not write"))
        })
    };
    let mut facts = facts();
    facts["configuration"] = json!({"safety": true, "secretFiles": true, "layers": []});

    // Codex: no profile, a profile that denies something else, then one that denies .env.
    let without = report(&facts);
    assert_eq!(
        named(&without, "secret-files-codex").unwrap()["status"],
        "off"
    );
    assert!(offered(&without, "in Codex"), "{without}");
    assert_eq!(without["blocking"], false);
    facts["codex"]["defaultPermissions"] = json!("edit");
    facts["codex"]["denied"] = json!([
        "permissions.edit.filesystem.~/Documents",
        "permissions.other.filesystem.:workspace_roots.**/*.env"
    ]);
    let other = report(&facts);
    assert_eq!(
        named(&other, "secret-files-codex").unwrap()["status"],
        "off"
    );
    facts["codex"]["denied"] = json!(["permissions.edit.filesystem.:workspace_roots.**/*.env"]);
    let with = report(&facts);
    let check = named(&with, "secret-files-codex").unwrap();
    assert_eq!(check["status"], "ok", "{check}");
    let detail = check["detail"].as_str().unwrap();
    assert!(detail.contains("`edit` denies **/*.env"), "{detail}");
    assert!(!offered(&with, "in Codex"), "{with}");

    // Cursor: nothing said without its overlay; ok by default; off when .cursorignore
    // takes .env files back out.
    assert!(named(&with, "secret-files-cursor").is_none());
    facts["overlays"] = json!([{"host": "cursor", "present": true, "path": ".cursor/hooks.json",
        "commands": [], "bundles": [], "reincluded": []}]);
    let default = report(&facts);
    assert_eq!(
        named(&default, "secret-files-cursor").unwrap()["status"],
        "ok"
    );
    assert!(!offered(&default, "in Cursor"));
    facts["overlays"][0]["reincluded"] = json!(["!.env.local"]);
    let reincluded = report(&facts);
    let check = named(&reincluded, "secret-files-cursor").unwrap();
    assert_eq!(check["status"], "off");
    assert!(check["detail"].as_str().unwrap().contains("!.env.local"));
    assert!(offered(&reincluded, "in Cursor"), "{reincluded}");

    // Rule left out: nothing to say for any host.
    facts["configuration"]["secretFiles"] = json!(false);
    let out = report(&facts);
    assert!(named(&out, "secret-files-codex").is_none());
    assert!(named(&out, "secret-files-cursor").is_none());
}

fn status_line(report: &Value) -> &Value {
    host(report, "claude")["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["check"] == "status-line")
        .unwrap()
}

#[test]
fn without_a_status_line_doctor_offers_the_setup_command_and_writes_nothing() {
    let mut facts = facts();
    facts["claude"]["statusLine"] = json!({"configured": false, "source": null});
    let report = super::report(&facts);
    assert_eq!(status_line(&report)["status"], "off");
    assert_eq!(host(&report, "claude")["status"], "ok");
    assert_eq!(report["readOnly"], true);
    let next = report["next"].as_array().unwrap();
    assert_eq!(next.len(), 1);
    let offer = next[0].as_str().unwrap();
    assert!(
        offer.contains("'/p/support/craft' host-setup --host claude --package craft-delivery --root '/repo' --apply"),
        "{offer}"
    );
    // Windows has no automatic setup: the offer is the preview with its manual guidance.
    facts["claude"]["windows"] = json!(true);
    let report = super::report(&facts);
    let offer = report["next"][0].as_str().unwrap();
    assert!(
        offer.contains("'/p/support/craft.cmd' host-setup"),
        "{offer}"
    );
    assert!(!offer.contains("--apply"), "{offer}");
}

#[test]
fn a_status_line_is_ok_when_it_runs_an_installed_craft_and_off_when_custom() {
    let mut facts = facts();
    facts["claude"]["statusLine"] = json!({"configured": true, "source": "/repo/.claude/settings.local.json",
        "launcher": "/p/support/craft", "present": true, "packVersion": "0.0.5"});
    let report = super::report(&facts);
    assert_eq!(status_line(&report)["status"], "ok");
    assert!(report["next"].as_array().unwrap().is_empty());

    facts["claude"]["statusLine"] =
        json!({"configured": true, "source": "/home/u/.claude/settings.json"});
    let report = super::report(&facts);
    assert_eq!(status_line(&report)["status"], "off");
    assert!(
        report["next"].as_array().unwrap().is_empty(),
        "a custom display is the user's choice"
    );
}

#[test]
fn a_status_line_left_on_an_old_or_removed_install_is_a_problem_with_the_replacement() {
    for present in [true, false] {
        let mut facts = facts();
        facts["claude"]["statusLine"] = json!({"configured": true, "source": "/repo/.claude/settings.local.json",
            "launcher": "/old/support/craft", "present": present, "packVersion": if present { json!("0.0.4") } else { Value::Null }});
        let report = super::report(&facts);
        assert_eq!(status_line(&report)["status"], "problem");
        assert_eq!(report["blocking"], false);
        let next = report["next"][0].as_str().unwrap();
        assert!(
            next.contains(
                "'/p/support/craft' statusline claude --package 'craft-delivery' --native-stdin"
            ),
            "{next}"
        );
    }
}

#[test]
fn no_status_line_check_without_an_enabled_claude_package_or_a_settings_fact() {
    let mut facts = facts();
    assert!(
        host(&report(&facts), "claude")["checks"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["check"] != "status-line")
    );
    facts["claude"]["statusLine"] = json!({"configured": false});
    facts["claude"]["settings"][1]["enabledPlugins"]["craft-delivery@craft-capabilities"] =
        json!(false);
    let report = super::report(&facts);
    assert!(report["next"].as_array().unwrap().is_empty());
}

#[test]
fn hook_runs_that_gave_no_answer_are_a_problem_of_their_host_and_not_a_block() {
    let mut facts = facts();
    facts["telemetry"]["unanswered"] = json!([
        {"host": "claude", "package": "craft-delivery", "unread": 2, "failed": 1,
         "lifecycle": "after-tool", "at": "2026-11-09T10:00:00Z"},
        {"host": "codex", "package": "craft-delivery", "unread": 0, "failed": 0},
        {"host": "cursor", "package": "craft-delivery", "unread": 1, "failed": 0}
    ]);
    let report = report(&facts);
    assert_eq!(report["blocking"], false);
    let claude = host(&report, "claude");
    assert_eq!(claude["status"], "problem");
    let found = claude["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["check"] == "answers")
        .unwrap();
    assert_eq!(
        found["detail"],
        "3 hook runs gave no answer since 2026-11-01T00:00:00Z: 2 with input not read (too large, unreadable or not JSON), 1 failed; last after-tool at 2026-11-09T10:00:00Z"
    );
    assert_eq!(host(&report, "codex")["status"], "ok");
    // A host that is not installed here keeps its own status.
    assert_eq!(host(&report, "cursor")["status"], "not-installed");
}

#[test]
fn unseen_installs_do_not_imply_that_the_visible_settings_control_them() {
    for (current, hidden, setting) in [
        ("codex", "claude", "CLAUDE_CONFIG_DIR"),
        ("claude", "codex", "CODEX_HOME"),
    ] {
        let mut facts = facts();
        facts["currentHost"] = json!(current);
        facts[hidden]["packages"] = json!([]);
        facts["configuration"] = json!({"safety": true, "secretFiles": true});
        facts["telemetry"]["unanswered"] = json!([{"host": hidden, "failed": 1}]);
        let report = report(&facts);
        assert_eq!(report["hosts"][0]["host"], current);
        assert_eq!(host(&report, hidden)["status"], "install-not-visible");
        assert_eq!(host(&report, hidden)["configurationVariable"], setting);
        assert_eq!(report["blocking"], false);
        assert!(
            !report["configuration"]
                .as_array()
                .unwrap()
                .iter()
                .any(|check| {
                    check["check"] == "safety" && check["detail"].as_str().unwrap().contains(hidden)
                })
        );
        let secret_check = if hidden == "claude" {
            "secret-files"
        } else {
            "secret-files-codex"
        };
        assert!(
            !report["configuration"]
                .as_array()
                .unwrap()
                .iter()
                .any(|check| check["check"] == secret_check)
        );
    }
}

#[test]
fn host_command_rules_are_listed_beside_crafts_outcome_while_the_policy_is_on() {
    let mut facts = facts();
    facts["configuration"] = json!({"safety": true, "layers": []});
    facts["hostRules"] = json!({
        "claude": {"rules": [
            {"pattern": "git push --force:*", "outcome": "forbid", "probe": "git push --force", "source": "project",
             "craft": {"decision": "deny", "outcome": "ask", "rule": "force-push"}},
            {"pattern": "npm test", "outcome": "allow", "probe": "npm test", "source": "local",
             "craft": {"decision": "allow"}},
            {"pattern": "every command", "outcome": "ask", "probe": null, "source": "user", "craft": null}
        ], "notLoaded": [], "unread": []},
        "codex": {"rules": [
            {"pattern": "gh pr create", "outcome": "allow", "probe": "gh pr create", "source": "user default.rules",
             "craft": {"decision": "deny", "outcome": "ask", "rule": "post-to-code-host"}}
        ], "notLoaded": ["/repo/.codex/rules/default.rules"], "unread": []},
    });
    facts["overlays"] =
        json!([{"host": "copilot", "present": true, "commands": [], "bundles": []}]);
    let report = report(&facts);
    let checks = report["configuration"].as_array().unwrap();
    let named = |name: &str| checks.iter().find(|c| c["check"] == name).cloned();
    let claude = named("host-rules").unwrap();
    assert_eq!(claude["status"], "ok");
    let detail = claude["detail"].as_str().unwrap();
    assert!(
        detail.contains("forbid `git push --force:*` (project): Craft: ask (force-push)"),
        "{detail}"
    );
    assert!(
        !detail.contains("npm test"),
        "an allow Craft also allows is counted, not listed: {detail}"
    );
    assert!(detail.contains("1 allow rules, 0 of them"), "{detail}");
    assert!(detail.contains("Craft: not compared"), "{detail}");
    assert_eq!(claude["rules"].as_array().unwrap().len(), 3);
    let codex = named("host-rules-codex").unwrap();
    assert_eq!(codex["status"], "off");
    let detail = codex["detail"].as_str().unwrap();
    assert!(
        detail.contains("default.rules not loaded by the host"),
        "{detail}"
    );
    assert!(
        detail
            .contains("allow `gh pr create` (user default.rules): Craft: ask (post-to-code-host)"),
        "an allow Craft still stops is listed: {detail}"
    );
    // An overlay host whose deny rules live on its command line is unknown, not off.
    assert_eq!(named("host-rules-copilot").unwrap()["status"], "unknown");
    // With the policy off there is nothing of Craft's to set them beside.
    facts["configuration"]["safety"] = json!(false);
    assert!(
        self::report(&facts)["configuration"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| !c["check"].as_str().unwrap().starts_with("host-rules"))
    );
}

#[test]
fn a_package_older_than_the_running_craft_is_named_with_its_update_command() {
    let mut facts = facts();
    facts["craftVersion"] = json!("0.0.10");
    let report = super::report(&facts);
    let next: Vec<&str> = report["next"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(next.contains(&"craft-delivery@craft-capabilities is installed at 0.0.5, older than this craft 0.0.10: the host runs 0.0.5. To update it: `claude plugin marketplace update craft-capabilities`, then `claude plugin update craft-delivery@craft-capabilities`"), "{next:?}");
    assert!(
        next.iter()
            .any(|n| n.contains("`codex plugin marketplace upgrade engineering-pack`")),
        "{next:?}"
    );
    // A development build or a disabled package says nothing about updates.
    facts["craftVersion"] = json!("dev");
    assert!(super::report(&facts)["next"].as_array().unwrap().is_empty());
    facts["craftVersion"] = json!("0.0.10");
    facts["claude"]["settings"][1]["enabledPlugins"]["craft-delivery@craft-capabilities"] =
        json!(false);
    facts["codex"]["packages"][0]["enabled"] = json!("false");
    assert!(super::report(&facts)["next"].as_array().unwrap().is_empty());
}

/// `facts()` with the safety policy on and `hookFailure` as given.
fn safety_facts(closed: bool) -> Value {
    let mut facts = facts();
    facts["configuration"] = json!({"layers": [], "safety": true, "failClosed": closed});
    facts
}

fn named<'a>(report: &'a Value, name: &str) -> &'a Value {
    report["configuration"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["check"] == name)
        .unwrap_or_else(|| panic!("no {name} in {report}"))
}

#[test]
fn each_host_says_how_a_failed_safety_hook_ends_and_how_hooks_are_switched_off() {
    let report = report(&safety_facts(false));
    let claude = named(&report, "hook-failure-claude");
    assert_eq!(claude["status"], "ok");
    assert!(claude["detail"].as_str().unwrap().starts_with("open:"));
    let off = named(&report, "hooks-off-claude")["detail"]
        .as_str()
        .unwrap();
    assert!(
        off.contains("disableAllHooks") && off.contains("To tell:"),
        "{off}"
    );
    assert!(
        named(&report, "hooks-off-codex")["detail"]
            .as_str()
            .unwrap()
            .contains("/hooks")
    );
    // The policy off: nothing to say about how its hook fails.
    let mut facts = safety_facts(true);
    facts["configuration"]["safety"] = json!(false);
    assert!(!report_text(&super::report(&facts)).contains("hook-failure"));
}

fn report_text(report: &Value) -> String {
    report["configuration"].to_string()
}

#[test]
fn a_closed_request_without_a_closed_hook_names_the_fix_per_host() {
    let report = report(&safety_facts(true));
    assert_eq!(named(&report, "hook-failure-claude")["status"], "problem");
    assert_eq!(named(&report, "hook-failure-codex")["status"], "problem");
    let next = report["next"].to_string();
    assert!(next.contains("Run `craft doctor --fail-closed`"), "{next}");
    assert!(next.contains("approve it with /hooks"), "{next}");
}

#[test]
fn a_closed_hook_is_ok_until_the_install_it_runs_is_gone() {
    let mut facts = safety_facts(true);
    facts["failClosed"] = json!({"claude": [{"command": "c", "file": "/repo/.claude/settings.local.json", "present": true, "marked": true}],
        "codex": [], "cursor": []});
    // Set up before Craft judged a loading skill's commands: those still run on a failure.
    let partly = report(&facts);
    let claude = named(&partly, "hook-failure-claude");
    assert_eq!(claude["status"], "problem", "{claude}");
    assert!(partly["next"].to_string().contains("while it loads"));
    let mut skill = facts["failClosed"]["claude"][0].clone();
    skill["skillCommand"] = json!(true);
    facts["failClosed"]["claude"]
        .as_array_mut()
        .unwrap()
        .push(skill);
    let found = report(&facts);
    let claude = named(&found, "hook-failure-claude");
    assert_eq!(claude["status"], "ok", "{claude}");
    assert!(claude["detail"].as_str().unwrap().starts_with("closed:"));
    facts["failClosed"]["claude"][0]["present"] = json!(false);
    let gone = report(&facts);
    assert_eq!(named(&gone, "hook-failure-claude")["status"], "problem");
    assert!(gone["next"].to_string().contains("from a terminal"));
}

#[test]
fn disable_all_hooks_in_claude_settings_is_a_problem() {
    let mut facts = safety_facts(false);
    facts["claude"]["settings"][1]["disableAllHooks"] = json!(true);
    facts["claude"]["settings"][1]["path"] = json!("/repo/.claude/settings.local.json");
    let found = report(&facts);
    let off = named(&found, "hooks-off-claude");
    assert_eq!(off["status"], "problem");
    assert!(
        off["detail"]
            .as_str()
            .unwrap()
            .contains("settings.local.json")
    );
}

#[test]
fn a_host_without_a_switch_says_so_when_closed_is_asked() {
    let mut facts = safety_facts(true);
    facts["overlays"] = json!([{"host": "copilot", "present": true, "commands": [], "bundles": [], "path": "/repo/.github/hooks/craft-capabilities.json"}]);
    let found = report(&facts);
    let copilot = named(&found, "hook-failure-copilot");
    assert_eq!(copilot["status"], "off");
    assert!(
        copilot["detail"].as_str().unwrap().contains("timeout"),
        "{copilot}"
    );
}

#[test]
fn each_service_check_is_one_row_and_a_failure_names_its_fix_without_blocking() {
    let mut facts = facts();
    facts["configuration"] = json!({"layers": [], "services": [
        {"service": "codehost", "code": "ok", "detail": "gh reads org/repo"},
        {"service": "tasks", "code": "not-logged-in", "detail": "gh is not signed in to read Project org/3",
         "fix": "Run `gh auth login`, or set GH_TOKEN for this shell", "said": "HTTP 401: Bad credentials"},
    ]});
    let report = self::report(&facts);
    let rows: Vec<&Value> = report["configuration"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["check"] == "services")
        .collect();
    assert_eq!(rows.len(), 2, "{report}");
    assert_eq!(rows[0]["status"], "ok");
    assert_eq!(rows[1]["status"], "problem");
    assert_eq!(rows[1]["code"], "not-logged-in");
    assert_eq!(
        rows[1]["detail"],
        "tasks: not-logged-in: gh is not signed in to read Project org/3 (it said: HTTP 401: Bad credentials)"
    );
    assert!(
        report["next"]
            .to_string()
            .contains("tasks: Run `gh auth login`")
    );
    assert_eq!(report["blocking"], false);

    facts["configuration"]["services"] =
        json!([{"service": "tasks", "code": "not-checked", "reason": "--offline: no live read"}]);
    let report = self::report(&facts);
    let row = report["configuration"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["check"] == "services")
        .unwrap();
    assert_eq!(row["status"], "unknown");
    assert_eq!(row["detail"], "tasks: not checked: --offline: no live read");
}

#[test]
fn a_runtime_override_is_named_without_blocking() {
    let unset = report(&facts());
    let named = |report: &Value| {
        report["configuration"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["check"] == "runtime-override")
            .cloned()
    };
    assert!(named(&unset).is_none());
    for (file, status, says) in [
        ("runnable", "unknown", "instead of the bundled runtime"),
        ("not-executable", "problem", "is not executable"),
        ("relative", "problem", "not an absolute path"),
        ("missing", "problem", "do not fall back"),
    ] {
        let mut facts = facts();
        facts["runtimeOverride"] = json!({"executable": "/dev/craft", "file": file});
        let report = report(&facts);
        let row = named(&report).unwrap();
        assert_eq!(row["status"], status, "{file}");
        assert_eq!(row["executable"], "/dev/craft");
        let detail = row["detail"].as_str().unwrap();
        assert!(
            detail.contains("/dev/craft") && detail.contains(says),
            "{detail}"
        );
        assert_eq!(report["blocking"], false, "{file}");
        assert_eq!(
            report["next"].as_array().unwrap().is_empty(),
            status == "unknown",
            "{file}"
        );
    }
}

/// Files that differ from the build are named with what to do and never stop work: only a
/// runtime that cannot run blocks.
#[test]
fn package_files_that_differ_are_named_and_do_not_block() {
    let compared = |changed: Value, missing: Value, extra: Value| json!({"status": "compared", "changed": changed, "missing": missing, "extra": extra, "unreadable": []});
    let files = |found: Value| {
        let mut facts = facts();
        facts["claude"]["packages"][0]["bundle"]["files"] = found;
        let report = report(&facts);
        assert_eq!(report["blocking"], false);
        let checks = host(&report, "claude")["packages"][0]["checks"].clone();
        let row = checks
            .as_array()
            .unwrap()
            .iter()
            .find(|check| check["check"] == "files")
            .unwrap()
            .clone();
        (row, report["next"].as_array().unwrap().clone())
    };
    let (row, next) = files(compared(json!([]), json!([]), json!([])));
    assert_eq!((row["status"].as_str(), next.len()), (Some("ok"), 0));
    let (row, next) = files(json!({"status": "not-recorded"}));
    assert_eq!((row["status"].as_str(), next.len()), (Some("unknown"), 0));
    let (row, next) = files(compared(
        json!(["skills/a/SKILL.md"]),
        json!(["platform-hooks/hooks.json"]),
        json!(["skills/a/new.md"]),
    ));
    assert_eq!(row["status"], "problem");
    assert_eq!(
        row["detail"],
        "not as built: changed skills/a/SKILL.md, missing platform-hooks/hooks.json, extra skills/a/new.md"
    );
    assert!(
        next[0]
            .as_str()
            .unwrap()
            .starts_with("Reinstall craft-delivery@craft-capabilities to restore its files"),
        "{next:?}"
    );
    // A long list is cut in the text and whole in the report.
    let many: Vec<String> = (0..12).map(|n| format!("skills/{n}.md")).collect();
    let (row, _) = files(compared(json!(many), json!([]), json!([])));
    assert!(
        row["detail"]
            .as_str()
            .unwrap()
            .ends_with("and 2 more in --json")
    );
    assert_eq!(row["changed"], json!(many));
}
