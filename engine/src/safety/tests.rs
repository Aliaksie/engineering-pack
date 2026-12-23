use super::*;

const ROOT: &str = "/work/shop";

fn at<'a>(roots: &'a [String], cwd: &'a str, temp: &'a [String]) -> Place<'a> {
    Place { roots, cwd, temp }
}

fn judged(settings: &Value, place: &Place, command: &str) -> Option<String> {
    let decision = decision(settings, place, command);
    match decision["decision"].as_str() {
        Some("allow") => None,
        Some("deny") => Some(decision["rule"].as_str().expect("rule").to_string()),
        other => panic!("decision {other:?}"),
    }
}

fn on() -> Value {
    json!({"safety": {"enabled": true}})
}

fn rule(settings: &Value, cwd: &str, command: &str) -> Option<String> {
    judged(settings, &at(&[ROOT.into()], cwd, &[]), command)
}

fn refused(command: &str) -> Option<String> {
    rule(&on(), ROOT, command)
}

#[test]
fn the_policy_is_off_until_the_project_turns_it_on() {
    for settings in [
        json!({}),
        json!({"safety": {"enabled": false}}),
        json!({"safety": {}}),
    ] {
        assert_eq!(rule(&settings, ROOT, "sudo rm -rf /"), None);
    }
}

#[test]
fn a_recursive_delete_is_judged_by_where_its_target_lies() {
    for command in [
        "rm -rf /",
        "rm -rf ~",
        "rm -rf ~/projects",
        "rm -r /etc/nginx",
        "rm -rf ..",
        "rm -rf ../other",
        "rm -rf src/../../x",
        "rm -rf \"$BUILD_DIR\"",
        "rm -rf $HOME/cache",
        "rm --recursive /var/tmp/x",
        "/bin/rm -Rf /opt/app",
        "rm -rf build /tmp/elsewhere",
        "rm -rf -- /srv",
    ] {
        assert_eq!(
            refused(command).as_deref(),
            Some("delete-outside-project"),
            "{command}"
        );
    }
    for command in [
        "rm -rf .",
        "rm -rf ./",
        "rm -rf *",
        "rm -rf .git",
        "rm -rf /work/shop",
        "rm -fr ./*",
    ] {
        assert_eq!(
            refused(command).as_deref(),
            Some("delete-project-root"),
            "{command}"
        );
    }
    for command in [
        "rm -rf build",
        "rm -rf ./target/debug",
        "rm -rf /work/shop/dist",
        "rm -rf node_modules dist",
        "rm /etc/hosts",
        "rm -f notes.txt",
        "rm -rf src/*",
        "rm -rf packages/a/.git",
    ] {
        assert_eq!(refused(command), None, "{command}");
    }
}

#[test]
fn the_working_directory_decides_what_a_relative_target_means() {
    let settings = on();
    assert_eq!(
        rule(&settings, "/work/shop/api", "rm -rf ..").as_deref(),
        Some("delete-project-root")
    );
    assert_eq!(rule(&settings, "/work/shop/api", "rm -rf *"), None);
    assert_eq!(
        rule(&settings, "/work/shop/api", "rm -rf ../.."),
        Some("delete-outside-project".into())
    );
    assert_eq!(rule(&settings, "/work", "rm -rf shop/build"), None);
}

#[test]
fn a_forced_push_is_refused_and_a_leased_one_is_not() {
    for command in [
        "git push --force",
        "git push -f origin main",
        "git push origin +main",
        "git -C sub push --force origin main",
        "git push --mirror",
        "git push -uf origin x",
    ] {
        assert_eq!(refused(command).as_deref(), Some("force-push"), "{command}");
    }
    for command in [
        "git push",
        "git push origin main",
        "git push --force-with-lease",
        "git push -u origin feat",
    ] {
        assert_eq!(refused(command), None, "{command}");
    }
}

#[test]
fn git_commands_that_discard_work_are_refused() {
    for command in [
        "git reset --hard",
        "git reset --hard HEAD~1",
        "git checkout -- .",
        "git checkout .",
        "git checkout -f main",
        "git restore .",
        "git restore --staged --worktree .",
        "git clean -fd",
        "git clean -xfd",
        "git clean --force",
        "git stash drop",
        "git stash clear",
    ] {
        assert_eq!(
            refused(command).as_deref(),
            Some("discard-changes"),
            "{command}"
        );
    }
    for command in [
        "git reset --soft HEAD~1",
        "git reset HEAD file.rs",
        "git checkout main",
        "git checkout -b feat",
        "git checkout -- src/a.rs",
        "git restore --staged .",
        "git restore src/a.rs",
        "git clean -n",
        "git clean -nfd",
        "git stash",
        "git stash pop",
        "git status",
    ] {
        assert_eq!(refused(command), None, "{command}");
    }
}

#[test]
fn privileged_and_system_commands_are_refused() {
    for command in [
        "sudo apt install jq",
        "reboot",
        "shutdown -h now",
        "systemctl stop nginx",
        "systemctl --user disable foo.service",
        "service nginx stop",
        "mount /dev/sdb1 /mnt",
        "umount /mnt",
        "mkfs.ext4 /dev/sdb1",
        "dd if=image.iso of=/dev/sda bs=4M",
        "launchctl bootout system/com.x",
    ] {
        assert_eq!(
            refused(command).as_deref(),
            Some("system-administration"),
            "{command}"
        );
    }
    for command in [
        "systemctl status nginx",
        "mount",
        "dd if=a of=b",
        "echo sudo",
        "cargo test",
        "npm run mount",
    ] {
        assert_eq!(refused(command), None, "{command}");
    }
}

#[test]
fn compound_wrapped_and_nested_commands_are_read() {
    for (command, expected) in [
        ("cd /tmp && rm -rf /var/x", "delete-outside-project"),
        ("npm test; git push --force", "force-push"),
        ("FOO=1 BAR=2 git reset --hard", "discard-changes"),
        ("env -i git clean -fd", "discard-changes"),
        ("nohup sudo reboot", "system-administration"),
        ("bash -c 'git push -f'", "force-push"),
        ("sh -lc \"rm -rf ~\"", "delete-outside-project"),
        ("echo $(git stash clear)", "discard-changes"),
        ("echo `rm -rf /x`", "delete-outside-project"),
        (
            "true | xargs echo; time git reset --hard",
            "discard-changes",
        ),
    ] {
        assert_eq!(refused(command).as_deref(), Some(expected), "{command}");
    }
    for command in [
        "echo 'git push --force'",
        "git commit -m 'rm -rf / is bad'",
        "grep -r \"reset --hard\" docs",
    ] {
        assert_eq!(refused(command), None, "{command}");
    }
    let nested = (0..20).fold("true".to_string(), |inner, _| format!("echo $({inner})"));
    assert!(refused(&nested).is_some(), "too deep to read is refused");
}

#[test]
fn commands_inside_compound_commands_are_read() {
    for (command, expected) in [
        ("if true; then rm -rf ~/x; fi", "delete-outside-project"),
        ("if git push --force; then :; fi", "force-push"),
        (
            "if false; then :; elif true; then git reset --hard; fi",
            "discard-changes",
        ),
        (
            "if false; then :; else git clean -fd; fi",
            "discard-changes",
        ),
        ("while true; do git push -f; break; done", "force-push"),
        (
            "until false; do rm -rf /var/x; done",
            "delete-outside-project",
        ),
        (
            "for f in a b; do git push --force origin main; done",
            "force-push",
        ),
        ("{ rm -rf ~; }", "delete-outside-project"),
        ("(rm -rf ~)", "delete-outside-project"),
        ("(cd /tmp && git reset --hard)", "discard-changes"),
        ("! git push --force", "force-push"),
        ("case x in x) git push -f;; esac", "force-push"),
        ("if \\rm -rf ~/x; then :; fi", "delete-outside-project"),
        (
            "if cat .env >/dev/null 2>&1; then printf ok; fi",
            "read-secret-file",
        ),
    ] {
        assert_eq!(refused(command).as_deref(), Some(expected), "{command}");
    }
    for command in [
        "if true; then echo 'rm -rf ~'; fi",
        "(echo 'git push --force')",
        "git commit -m 'fix(review): read (nested) words'",
    ] {
        assert_eq!(refused(command), None, "{command}");
    }
}

#[test]
fn a_disabled_rule_no_longer_refuses() {
    let settings = json!({"safety": {"enabled": true, "disables": ["discard-changes"]}});
    assert_eq!(rule(&settings, ROOT, "git reset --hard"), None);
    assert_eq!(
        rule(&settings, ROOT, "git push -f").as_deref(),
        Some("force-push")
    );
}

#[test]
fn a_project_rule_refuses_commands_by_their_leading_words() {
    let settings = json!({"safety": {"enabled": true, "deny": [
        {"id": "infra-destroy", "command": ["terraform", "destroy"], "reason": "tearing down shared infrastructure"},
        {"id": "no-publish", "command": ["npm", "publish"]}
    ]}});
    assert_eq!(
        rule(&settings, ROOT, "terraform destroy -auto-approve").as_deref(),
        Some("infra-destroy")
    );
    assert_eq!(
        rule(&settings, ROOT, "cd infra && /usr/bin/terraform destroy").as_deref(),
        Some("infra-destroy")
    );
    assert_eq!(rule(&settings, ROOT, "terraform plan -destroy"), None);
    assert_eq!(
        rule(&settings, ROOT, "npm publish").as_deref(),
        Some("no-publish")
    );
    assert_eq!(rule(&settings, ROOT, "npm"), None);
    let denied = decision(
        &settings,
        &at(&[ROOT.into()], ROOT, &[]),
        "terraform destroy",
    );
    let reason = denied["reason"].as_str().expect("reason");
    assert!(
        reason.contains("rule `infra-destroy`: tearing down shared infrastructure"),
        "{reason}"
    );
}

#[test]
fn the_reason_names_the_rule_and_never_how_to_turn_it_off() {
    let denied = decision(&on(), &at(&[ROOT.into()], ROOT, &[]), "git push --force");
    let reason = denied["reason"].as_str().expect("reason");
    assert!(reason.contains("rule `force-push`"), "{reason}");
    for word in ["disables", "enabled", "project.json", "safety."] {
        assert!(!reason.contains(word), "{reason}");
    }
}

#[test]
fn configuration_is_validated() {
    for valid in [
        json!({}),
        json!({"enabled": true, "disables": ["force-push"]}),
        json!({"deny": [{"id": "x", "command": ["a", "b"], "reason": "why"}]}),
    ] {
        validate(&valid).unwrap_or_else(|error| panic!("{valid}: {error}"));
    }
    for invalid in [
        json!({"enabled": "yes"}),
        json!({"on": true}),
        json!({"disables": ["no-such-rule"]}),
        json!({"deny": [{"id": "force-push", "command": ["a"]}]}),
        json!({"deny": [{"id": "x", "command": []}]}),
        json!({"deny": [{"id": "x", "command": ["a b"]}]}),
        json!({"deny": [{"id": "x", "command": ["a"]}, {"id": "x", "command": ["b"]}]}),
        json!({"deny": [{"id": "X", "command": ["a"]}]}),
        json!({"deny": [{"id": "x", "command": ["a"], "allow": true}]}),
    ] {
        assert!(validate(&invalid).is_err(), "{invalid}");
    }
}

#[test]
fn the_listing_shows_rules_in_force_with_their_source() {
    let settings = json!({"safety": {"enabled": true, "disables": ["system-administration"],
        "deny": [{"id": "no-publish", "command": ["npm", "publish"]}]}});
    let listing = listing(&settings);
    assert_eq!(listing["enabled"], true);
    assert_eq!(listing["disabled"], json!(["system-administration"]));
    let ids: Vec<(&str, &str)> = listing["rules"]
        .as_array()
        .expect("rules")
        .iter()
        .map(|rule| {
            (
                rule["id"].as_str().unwrap(),
                rule["source"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        ids,
        [
            ("delete-outside-project", "craft"),
            ("delete-project-root", "craft"),
            ("force-push", "craft"),
            ("delete-remote-branch", "craft"),
            ("discard-changes", "craft"),
            ("publish-release", "craft"),
            ("deploy-environment", "craft"),
            ("post-to-code-host", "craft"),
            ("read-secret-file", "craft"),
            ("no-publish", "project"),
        ]
    );
    let off = super::listing(&json!({}));
    assert_eq!(
        (off["enabled"].clone(), off["origin"].clone()),
        (json!(false), json!("bundled"))
    );
}

#[test]
fn the_text_of_a_here_document_is_data_unless_a_shell_runs_it() {
    for command in [
        "cat > notes.md <<'EOF'\nThe session ran rm -rf \"$SCRATCH\" and sudo reboot.\nEOF",
        "cat <<EOF > notes.md\ngit push --force is refused; don't run it\nEOF\necho done",
        "cat <<-EOF\n\trm -rf ~\n\tEOF",
        "cat <<\\EOF\nrm -rf ~\nEOF",
        "cat <<A <<'B'\nrm -rf ~\nA\nsudo reboot\nB",
        "git commit -m \"$(cat <<'EOF'\nfix: rm -rf / is refused\nEOF\n)\"",
        "tee a.txt <<< 'sudo reboot'",
    ] {
        assert_eq!(refused(command), None, "{command}");
    }
    for (command, rule) in [
        // What follows the document is a command again.
        ("cat <<EOF\ntext\nEOF\nrm -rf ~", "delete-outside-project"),
        (
            "cat <<'EOF' && sudo reboot\ntext\nEOF",
            "system-administration",
        ),
        // A shell reads its document as a script.
        ("bash <<'EOF'\nrm -rf ~\nEOF", "delete-outside-project"),
        ("cat <<EOF | /bin/sh\ngit push -f\nEOF", "force-push"),
        (
            "env X=1 zsh -s <<EOF\nsudo reboot\nEOF",
            "system-administration",
        ),
        // An unquoted delimiter leaves substitutions in the text active.
        ("cat <<EOF\nit's $(rm -rf ~)\nEOF", "delete-outside-project"),
        ("cat <<EOF\n`git reset --hard`\nEOF", "discard-changes"),
        // Without a closing line `<<` hides nothing that follows.
        ("echo $((1<<2))\nrm -rf ~", "delete-outside-project"),
        ("cat <<EOF\nrm -rf ~", "delete-outside-project"),
    ] {
        assert_eq!(refused(command).as_deref(), Some(rule), "{command}");
    }
    // A quoted delimiter makes the text literal.
    assert_eq!(refused("cat <<'EOF'\n$(rm -rf ~)\nEOF"), None);
}

#[test]
fn a_recursive_delete_strictly_below_a_temporary_directory_is_allowed() {
    let roots = [ROOT.to_string()];
    let temp = ["/tmp".to_string(), "/private/var/folders/x1/T".to_string()];
    let place = at(&roots, ROOT, &temp);
    for command in [
        "rm -rf /tmp/claude-501/session/scratchpad/out",
        "rm -rf /tmp/build-cache",
        "rm -rf /private/var/folders/x1/T/craft-probe",
    ] {
        assert_eq!(judged(&on(), &place, command), None, "{command}");
    }
    for command in [
        "rm -rf /tmp",
        "rm -rf /tmp/",
        "rm -rf /tmp/*",
        "rm -rf /tmp/../etc",
        "rm -rf \"$TMPDIR/x\"",
        "rm -rf /var/tmp/x",
        "rm -rf /private/var/folders/x1",
    ] {
        assert_eq!(
            judged(&on(), &place, command).as_deref(),
            Some("delete-outside-project"),
            "{command}"
        );
    }
}

#[test]
fn a_delete_of_a_variable_target_is_refused_with_the_literal_paths_that_pass() {
    let roots = [ROOT.to_string()];
    let temp = ["/private/tmp".to_string()];
    let place = at(&roots, ROOT, &temp);
    let scratch = "/private/tmp/claude-501/session/scratchpad";
    // The host's scratch directory written out passes.
    assert_eq!(
        judged(&on(), &place, &format!("rm -rf {scratch}/clone")),
        None
    );
    for (command, target) in [
        ("rm -rf \"$SCRATCH/clone\"", "$SCRATCH/clone"),
        ("rm -rf ${SCRATCH}/clone build", "${SCRATCH}/clone"),
        ("rm -rf \"$(mktemp -d)\"", "$(mktemp -d)"),
        ("find \"$SCRATCH\" -name '*.o' -delete", "$SCRATCH"),
        (
            &format!("SCRATCH={scratch}; rm -rf \"$SCRATCH/clone\""),
            "$SCRATCH/clone",
        ),
    ] {
        let decision = decision(&on(), &place, command);
        assert_eq!(decision["rule"], "delete-outside-project", "{command}");
        let reason = decision["reason"].as_str().expect("reason");
        assert!(
            reason.contains(&format!("`{target}`")),
            "{command}: {reason}"
        );
        assert!(reason.contains("does not expand"), "{reason}");
        assert!(reason.contains("temporary directory"), "{reason}");
    }
    // A target outside the project keeps the rule's own wording, before any variable.
    let outside = decision(&on(), &place, "rm -rf \"$SCRATCH/clone\" /srv");
    assert_eq!(outside["rule"], "delete-outside-project");
    assert!(
        !outside["reason"]
            .as_str()
            .unwrap()
            .contains("does not expand")
    );
    let home = decision(&on(), &place, "rm -rf ~/cache");
    assert!(!home["reason"].as_str().unwrap().contains("does not expand"));
    // Turning the rule off covers its variable case too.
    let off = json!({"safety": {"enabled": true, "disables": ["delete-outside-project"]}});
    assert_eq!(judged(&off, &place, "rm -rf \"$SCRATCH/clone\""), None);
}

#[test]
fn the_project_root_is_recognized_under_each_of_its_spellings() {
    let roots = ["/tmp/shop".to_string(), "/private/tmp/shop".to_string()];
    let place = at(&roots, "/private/tmp/shop", &[]);
    assert_eq!(judged(&on(), &place, "rm -rf /tmp/shop/build"), None);
    assert_eq!(judged(&on(), &place, "rm -rf build"), None);
    assert_eq!(
        judged(&on(), &place, "rm -rf /tmp/shop").as_deref(),
        Some("delete-project-root")
    );
}

#[test]
fn windows_drive_and_network_paths_are_judged_as_absolute() {
    let roots = ["C:/work/shop".to_string()];
    let temp = ["C:/Users/me/AppData/Local/Temp".to_string()];
    let place = at(&roots, "C:/work/shop", &temp);
    for command in [
        "rm -rf D:/data",
        "rm -rf D:\\data",
        "rm -rf C:\\Users\\me",
        "rm -rf \\\\server\\share\\x",
        "rm -rf D:",
        "rm -rf D:data",
    ] {
        assert_eq!(
            judged(&on(), &place, command).as_deref(),
            Some("delete-outside-project"),
            "{command}"
        );
    }
    for command in [
        "rm -rf C:/work/shop/build",
        "rm -rf c:\\work\\shop\\dist",
        "rm -rf build",
        "rm -rf C:\\Users\\me\\AppData\\Local\\Temp\\craft",
    ] {
        assert_eq!(judged(&on(), &place, command), None, "{command}");
    }
    assert_eq!(
        judged(&on(), &place, "rm -rf C:\\work\\shop").as_deref(),
        Some("delete-project-root")
    );
}

#[test]
fn deletes_through_xargs_and_find_are_read() {
    for (command, expected) in [
        (
            "find build -name '*.o' | xargs rm -rf",
            Some("delete-outside-project"),
        ),
        (
            "git ls-files -z | xargs -0 -n 1 rm -r",
            Some("delete-outside-project"),
        ),
        (
            "xargs -I {} rm -rf {} < list.txt",
            Some("delete-outside-project"),
        ),
        ("ls | xargs rm -f", None),
        ("ls | xargs git push --force", Some("force-push")),
        (
            "find / -name '*.log' -delete",
            Some("delete-outside-project"),
        ),
        ("find ~/cache -delete", Some("delete-outside-project")),
        ("find . -delete", Some("delete-project-root")),
        ("find -mindepth 1 -delete", Some("delete-project-root")),
        (
            "find . -type d -exec rm -rf {} +",
            Some("delete-project-root"),
        ),
        (
            "find /srv -name x -exec rm -rf {} \\;",
            Some("delete-outside-project"),
        ),
        ("find . -name '*.pyc' -delete", None),
        ("find build -delete", None),
        ("find . -name node_modules -type d -exec rm -rf {} +", None),
        ("find / -name x -exec rm {} \\;", None),
        ("find / -name '*.log'", None),
    ] {
        assert_eq!(refused(command).as_deref(), expected, "{command}");
    }
}

#[test]
fn a_push_that_deletes_a_remote_branch_is_refused() {
    for command in [
        "git push origin --delete feature",
        "git push -d origin feature",
        "git push origin :feature",
        "git push --prune origin",
        "git push origin :refs/tags/v1",
    ] {
        assert_eq!(
            refused(command).as_deref(),
            Some("delete-remote-branch"),
            "{command}"
        );
    }
    for command in [
        "git push origin feature",
        "git push origin HEAD:feature",
        "git push -u origin x",
    ] {
        assert_eq!(refused(command), None, "{command}");
    }
    let settings = json!({"safety": {"enabled": true, "disables": ["delete-remote-branch"]}});
    assert_eq!(rule(&settings, ROOT, "git push origin :feature"), None);
}

#[test]
fn a_shell_read_of_a_secret_file_is_refused_and_may_go_to_the_user() {
    let decision = decision(
        &on(),
        &at(&[ROOT.into()], ROOT, &[]),
        "cd app && cat .env | head",
    );
    assert_eq!(decision["decision"], "deny");
    assert_eq!(decision["rule"], "read-secret-file");
    assert_eq!(decision["file"], ".env");
    assert!(
        decision["ask"]
            .as_str()
            .is_some_and(|ask| ask.contains("`.env`"))
    );
    // The strictest outcome of the script wins: approving the read must not run the delete.
    let destructive = decision_for("cat .env; rm -rf /");
    assert_eq!(destructive["rule"], "delete-outside-project");
    assert!(destructive["ask"].is_null());
    assert_eq!(
        refused("rm -rf / ; cat .env").as_deref(),
        Some("delete-outside-project")
    );
    assert!(decision_for("rm -rf /")["ask"].is_null());
    assert_eq!(
        refused("bash -c 'cat ~/.aws/credentials'").as_deref(),
        Some("read-secret-file")
    );
    assert_eq!(
        refused("echo $(cat .env)").as_deref(),
        Some("read-secret-file")
    );
    assert_eq!(refused("cat .env.example"), None);
}

fn decision_for(command: &str) -> Value {
    decision(&on(), &at(&[ROOT.into()], ROOT, &[]), command)
}

#[test]
fn the_secret_file_rule_can_be_disabled_like_any_built_in_rule() {
    let off = json!({"safety": {"enabled": true, "disables": ["read-secret-file"]}});
    assert_eq!(rule(&off, ROOT, "cat .env"), None);
    assert_eq!(read_decision(&off, ".env")["decision"], "allow");
    assert_eq!(read_decision(&json!({}), ".env")["decision"], "allow");
    let on = read_decision(&on(), "config/.env");
    assert_eq!(
        (on["decision"].as_str(), on["rule"].as_str()),
        (Some("deny"), Some("read-secret-file"))
    );
    assert!(validate(&json!({"disables": ["read-secret-file"]})).is_ok());
}

#[test]
fn a_tool_call_names_a_secret_by_a_file_or_a_search_filter() {
    assert_eq!(
        named_secret(&["src/main.rs", "app/.env"], &[]),
        Some("app/.env")
    );
    assert_eq!(named_secret(&["src"], &["*.pem"]), Some("*.pem"));
    assert_eq!(named_secret(&["src", ".env.example"], &["*.rs", "*"]), None);
}

fn vault() -> Value {
    json!({"safety": {"enabled": true,
        "secretFiles": [{"id": "vault-files", "pattern": "*.vault"}]}})
}

#[test]
fn a_declared_secret_file_is_refused_like_a_built_in_one() {
    let settings = vault();
    let roots = [ROOT.to_string()];
    let place = at(&roots, ROOT, &[]);
    assert_eq!(
        judged(&settings, &place, "cat conf/prod.vault").as_deref(),
        Some("read-secret-file")
    );
    assert_eq!(judged(&on(), &place, "cat conf/prod.vault"), None);
    assert_eq!(
        declared_secret(&settings, &["src/main.rs", "conf/prod.vault"], &[]),
        Some("conf/prod.vault")
    );
    assert_eq!(
        declared_secret(&settings, &["src"], &["*.vault"]),
        Some("*.vault")
    );
    assert_eq!(
        declared_secret(&settings, &["app/.env"], &[]),
        Some("app/.env")
    );
    assert_eq!(named_secret(&["conf/prod.vault"], &[]), None);
    let off = json!({"safety": {"enabled": true, "disables": ["read-secret-file"],
        "secretFiles": [{"id": "vault-files", "pattern": "*.vault"}]}});
    assert_eq!(judged(&off, &place, "cat conf/prod.vault"), None);
    assert_eq!(read_decision(&off, "conf/prod.vault")["decision"], "allow");
}

#[test]
fn declared_secret_files_are_validated() {
    for valid in [
        json!({"secretFiles": []}),
        json!({"secretFiles": [{"id": "vault", "pattern": "*.vault"}, {"id": "old", "disabled": true}]}),
    ] {
        validate(&valid).unwrap_or_else(|error| panic!("{valid}: {error}"));
    }
    let many: Vec<Value> = (0..33)
        .map(|n| json!({"id": format!("p{n}"), "pattern": format!("{n}.vault")}))
        .collect();
    for invalid in [
        json!({"secretFiles": {"id": "x"}}),
        json!({"secretFiles": many}),
        json!({"secretFiles": [{"id": "X", "pattern": "*.vault"}]}),
        json!({"secretFiles": [{"id": "x"}]}),
        json!({"secretFiles": [{"id": "x", "pattern": 1}]}),
        json!({"secretFiles": [{"id": "x", "pattern": "*"}]}),
        json!({"secretFiles": [{"id": "x", "pattern": "a.vault"}, {"id": "x", "pattern": "b.vault"}]}),
        json!({"secretFiles": [{"id": "x", "pattern": "a.vault", "disabled": true}]}),
        json!({"secretFiles": [{"id": "x", "pattern": "a.vault", "reason": "why"}]}),
    ] {
        assert!(validate(&invalid).is_err(), "{invalid}");
    }
}

#[test]
fn the_listing_names_the_layer_of_each_declared_secret_file() {
    let resolved = json!({
        "settings": {"safety": {"enabled": true, "secretFiles": [
            {"id": "vault-files", "pattern": "*.vault"},
            {"id": "acme-token", "pattern": ".acme/token"}]}},
        "origins": {},
        "entries": {"safety.secretFiles": {"vault-files": "organization", "acme-token": "user"}},
    });
    assert_eq!(
        layered_listing(&resolved)["secretFiles"],
        json!([
            {"id": "vault-files", "pattern": "*.vault", "source": "organization"},
            {"id": "acme-token", "pattern": ".acme/token", "source": "user"},
        ])
    );
    assert_eq!(listing(&on())["secretFiles"], json!([]));
}

fn outcome_of(settings: &Value, command: &str) -> (String, Option<String>) {
    let decision = decision(settings, &at(&[ROOT.into()], ROOT, &[]), command);
    (
        decision["outcome"].as_str().unwrap_or("allow").to_string(),
        decision["rule"].as_str().map(str::to_string),
    )
}

#[test]
fn the_user_is_told_to_run_no_command_that_reads_a_secret_or_deletes_an_unexpanded_target() {
    let settings = json!({"safety": {"enabled": true,
        "outcomes": {"delete-outside-project": "ask"}}});
    let decide = |settings: &Value, command: &str| {
        decision(settings, &at(&[ROOT.into()], ROOT, &[]), command)
    };
    let kept = [
        (r#"rm -rf "$CACHE_DIR/"*"#, "$CACHE_DIR"),
        (r#"git push --force; rm -rf "$CACHE_DIR/"*"#, "$CACHE_DIR"),
        ("cat .env", ".env"),
        ("git push --force; cat .env", ".env"),
        ("cat .env; git push --force", ".env"),
        (r#"gh pr create --title x --body "$(cat .env)""#, ".env"),
        ("gh pr create --title x --body-file - < .env", ".env"),
    ];
    for (command, named) in kept {
        for repeated in [false, true] {
            let refused = unasked(decide(&settings, command), Some("!"), repeated);
            assert_eq!(refused["decision"], "deny", "{command}");
            let reason = refused["reason"].as_str().expect("reason");
            assert!(reason.contains(named), "{command}: {reason}");
            assert!(!reason.contains("themselves"), "{command}: {reason}");
            assert!(!user_may_run(&refused), "{command}");
        }
    }
    // Whichever rule speaks, and wherever the variable stands.
    let removal = |outcomes: Value| {
        json!({"safety": {"enabled": true, "outcomes": outcomes,
            "rules": [{"id": "any-rm", "command": ["rm"], "outcome": "ask"}]}})
    };
    let asks = json!({"safety": {"enabled": true, "outcomes": {"delete-outside-project": "ask",
        "delete-project-root": "ask", "system-administration": "ask"}}});
    for (settings, command) in [
        (&asks, r#"rm -rf "$V/"* /var/outside-x"#),
        (&asks, r#"rm -rf ~/"$V"/*"#),
        (&asks, "rm -rf ~$V"),
        (&asks, r#"find "$V" /etc -delete"#),
        (&asks, r#"sudo rm -rf "$V/"*"#),
        (&asks, r#"git push --force; timeout 5 rm -rf "$V/"*"#),
        (&asks, r#"cd "$V" && rm -rf *"#),
        (
            &removal(json!({"delete-outside-project": "ask"})),
            r#"rm -rf "$V/"*"#,
        ),
        (
            &removal(json!({"delete-outside-project": "allow"})),
            r#"rm -rf "$V/"*"#,
        ),
    ] {
        let first = decide(settings, command);
        assert_eq!(first["outcome"], "ask", "{command}: {first}");
        for repeated in [false, true] {
            let refused = unasked(first.clone(), Some("!"), repeated);
            let reason = refused["reason"].as_str().expect("reason");
            assert!(reason.contains("$V"), "{command}: {reason}");
            assert!(!reason.contains("themselves"), "{command}: {reason}");
        }
    }
    // A delete written out is the user's to run, also beside a variable that deletes nothing.
    for command in ["rm -rf /var/x", r#"git push --force "$REMOTE" main"#] {
        let refused = unasked(decide(&asks, command), Some("!"), false);
        assert!(
            refused["reason"].as_str().unwrap().contains("after `!`"),
            "{command}: {refused}"
        );
    }
    // The host that can ask still names the first rule the command breaks.
    assert_eq!(
        decide(&settings, "git push --force; cat .env")["rule"],
        "force-push"
    );
    // Reading the file is no reason to hold the advice back where the project allows it.
    let allowed = json!({"safety": {"enabled": true, "outcomes": {"read-secret-file": "allow"}}});
    for command in ["git push --force", "git push --force; cat .env"] {
        let refused = unasked(decide(&allowed, command), Some("!"), false);
        assert!(
            refused["reason"].as_str().unwrap().contains("after `!`"),
            "{command}: {refused}"
        );
    }
}

#[test]
fn pushes_that_rewrite_or_delete_the_remote_ask_first_by_default() {
    for command in ["git push --force", "git push origin --delete topic"] {
        let decision = decision_for(command);
        assert_eq!(decision["decision"], "deny", "{command}");
        assert_eq!(decision["outcome"], "ask", "{command}");
        let ask = decision["ask"].as_str().expect("question for the user");
        assert!(ask.contains(decision["rule"].as_str().unwrap()));
        // Where the host cannot ask, the model reads that the rule asks first.
        assert!(
            decision["reason"]
                .as_str()
                .unwrap()
                .contains("asks the user")
        );
    }
    let forbidden = decision_for("git reset --hard");
    assert_eq!(forbidden["outcome"], "forbid");
    assert!(forbidden["ask"].is_null());
    // Only a command a rule asks about gets a way to run it.
    for kept in [forbidden, read_decision(&on(), ".env")] {
        assert_eq!(unasked(kept.clone(), Some("!"), true), kept);
    }
}

#[test]
fn a_built_in_outcome_can_be_changed_and_allow_judges_nothing() {
    let settings = json!({"safety": {"enabled": true, "outcomes": {
        "force-push": "forbid", "discard-changes": "ask", "read-secret-file": "allow"}}});
    assert_eq!(
        outcome_of(&settings, "git push -f"),
        ("forbid".into(), Some("force-push".into()))
    );
    assert_eq!(outcome_of(&settings, "git reset --hard").0, "ask");
    assert_eq!(outcome_of(&settings, "cat .env").0, "allow");
    assert_eq!(read_decision(&settings, ".env")["decision"], "allow");
    assert!(!guards_secret_files(&settings));
    let forbid = json!({"safety": {"enabled": true, "outcomes": {"read-secret-file": "forbid"}}});
    let read = read_decision(&forbid, ".env");
    assert_eq!(
        (read["decision"].as_str(), read["outcome"].as_str()),
        (Some("deny"), Some("forbid"))
    );
    assert!(read["ask"].is_null());
}

#[test]
fn the_most_specific_project_rule_wins_before_built_in_ones() {
    let settings = json!({"safety": {"enabled": true,
        "rules": [
            {"id": "infra-apply", "command": ["terraform", "apply"], "outcome": "ask"},
            {"id": "dev-apply", "command": ["terraform", "apply", "-target=module.dev"], "outcome": "allow"},
            {"id": "scratch-push", "command": ["git", "push", "--force", "origin", "scratch"], "outcome": "allow"},
            {"id": "infra-plan", "command": ["terraform", "plan"]}
        ],
        "deny": [{"id": "no-apply", "command": ["terraform", "apply"]}]}});
    // Same words: the stricter of the two wins.
    assert_eq!(
        outcome_of(&settings, "terraform apply"),
        ("forbid".into(), Some("no-apply".into()))
    );
    assert_eq!(
        outcome_of(&settings, "terraform apply -target=module.dev").0,
        "allow"
    );
    assert_eq!(
        outcome_of(&settings, "git push --force origin scratch").0,
        "allow"
    );
    assert_eq!(
        outcome_of(&settings, "git push --force origin main").0,
        "ask"
    );
    // A rule without an outcome forbids.
    assert_eq!(outcome_of(&settings, "terraform plan").0, "forbid");
    // Every command of the script is judged: an allowed one does not pass the next.
    assert_eq!(
        outcome_of(
            &settings,
            "git push --force origin scratch && git push -f origin main"
        )
        .0,
        "ask"
    );
}

#[test]
fn outcomes_and_rules_are_validated() {
    for valid in [
        json!({"outcomes": {"force-push": "forbid", "read-secret-file": "allow"}}),
        json!({"rules": [{"id": "x", "command": ["a"], "outcome": "ask", "reason": "why"}]}),
        json!({"rules": [{"id": "x", "command": ["a"]}], "deny": [{"id": "y", "command": ["b"]}]}),
        json!({"rules": [{"id": "x", "disabled": true}]}),
    ] {
        assert!(validate(&valid).is_ok(), "{valid}");
    }
    for invalid in [
        json!({"outcomes": {"no-such-rule": "ask"}}),
        json!({"outcomes": {"force-push": "prompt"}}),
        json!({"outcomes": ["force-push"]}),
        json!({"rules": [{"id": "x", "command": ["a"], "outcome": "maybe"}]}),
        json!({"rules": [{"id": "force-push", "command": ["a"]}]}),
        json!({"rules": [{"id": "x", "command": ["a"]}], "deny": [{"id": "x", "command": ["b"]}]}),
        json!({"deny": [{"id": "x", "command": ["a"], "outcome": "ask"}]}),
    ] {
        assert!(validate(&invalid).is_err(), "{invalid}");
    }
}

#[test]
fn the_listing_shows_each_rule_with_its_outcome() {
    let settings = json!({"safety": {"enabled": true, "outcomes": {"discard-changes": "ask"},
        "rules": [{"id": "infra-apply", "command": ["terraform", "apply"], "outcome": "ask"}]}});
    let listing = listing(&settings);
    let outcome = |id: &str| {
        listing["rules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|rule| rule["id"] == id)
            .map(|rule| rule["outcome"].clone())
    };
    assert_eq!(outcome("force-push"), Some(json!("ask")));
    assert_eq!(outcome("system-administration"), Some(json!("forbid")));
    assert_eq!(outcome("discard-changes"), Some(json!("ask")));
    assert_eq!(outcome("infra-apply"), Some(json!("ask")));
}

#[test]
fn a_project_rule_never_relaxes_a_built_in_rule_that_forbids() {
    let settings = json!({"safety": {"enabled": true, "rules": [
        {"id": "any-rm", "command": ["rm"], "outcome": "allow"},
        {"id": "any-sudo", "command": ["sudo"], "outcome": "ask"},
        {"id": "any-git", "command": ["git"], "outcome": "allow"}]}});
    for (command, rule) in [
        ("rm -rf ~", "delete-outside-project"),
        ("rm -rf \"$TARGET\"", "delete-outside-project"),
        ("sudo reboot", "system-administration"),
        ("git reset --hard", "discard-changes"),
    ] {
        assert_eq!(
            outcome_of(&settings, command),
            ("forbid".into(), Some(rule.into())),
            "{command}"
        );
    }
    // A built-in rule that asks gives way to the project's rule.
    assert_eq!(outcome_of(&settings, "git push --force").0, "allow");
    assert_eq!(outcome_of(&settings, "rm -r build").0, "allow");
    // Naming the rule relaxes it.
    let named = json!({"safety": {"enabled": true,
        "outcomes": {"system-administration": "ask"},
        "rules": [{"id": "any-sudo", "command": ["sudo"], "outcome": "allow"}]}});
    assert_eq!(outcome_of(&named, "sudo reboot").0, "allow");
}

#[test]
fn an_unexpanded_delete_target_is_named_in_the_question() {
    let settings = json!({"safety": {"enabled": true,
        "outcomes": {"delete-outside-project": "ask"}}});
    let decision = decision(
        &settings,
        &at(&[ROOT.into()], ROOT, &[]),
        "rm -rf \"$SCRATCH/x\"",
    );
    assert_eq!(decision["outcome"], "ask");
    assert!(
        decision["ask"].as_str().unwrap().contains("$SCRATCH/x"),
        "{decision}"
    );
}

#[test]
fn commands_that_publish_deploy_or_post_ask_first_by_default() {
    let on = on();
    for (command, rule) in [
        ("npm publish", "publish-release"),
        ("pnpm -r publish --access public", "publish-release"),
        ("yarn npm publish", "publish-release"),
        ("cargo publish -p craft-engine", "publish-release"),
        ("twine upload dist/*", "publish-release"),
        ("uv publish", "publish-release"),
        ("docker push ghcr.io/acme/app:1.2", "publish-release"),
        (
            "docker buildx build --push -t acme/app .",
            "publish-release",
        ),
        (
            "./gradlew :lib:publishAllPublicationsToCentralRepository",
            "publish-release",
        ),
        ("mvn clean deploy", "publish-release"),
        ("gh release create v1.0.0 --notes x", "publish-release"),
        ("npx @changesets/cli publish", "publish-release"),
        ("goreleaser release --clean", "publish-release"),
        ("terraform apply -auto-approve", "deploy-environment"),
        ("terragrunt run-all destroy", "deploy-environment"),
        ("kubectl -n prod apply -f deploy.yaml", "deploy-environment"),
        (
            "kubectl rollout restart deployment/api",
            "deploy-environment",
        ),
        ("helm upgrade --install api ./chart", "deploy-environment"),
        ("npx wrangler@3 deploy", "deploy-environment"),
        ("pnpm dlx vercel --prod", "deploy-environment"),
        ("vercel", "deploy-environment"),
        ("npx netlify-cli deploy --prod", "deploy-environment"),
        ("firebase deploy --only hosting", "deploy-environment"),
        (
            "gcloud --project shop run deploy api --image x",
            "deploy-environment",
        ),
        (
            "aws --region eu-west-1 cloudformation deploy --stack-name s",
            "deploy-environment",
        ),
        ("fly deploy", "deploy-environment"),
        ("gh pr create --fill", "post-to-code-host"),
        ("gh pr merge 12 --squash", "post-to-code-host"),
        ("gh issue comment 7 --body done", "post-to-code-host"),
        ("gh -R acme/shop pr comment 3 -b x", "post-to-code-host"),
        ("gh workflow run release.yml", "post-to-code-host"),
        (
            "gh api repos/acme/shop/issues -f title=x",
            "post-to-code-host",
        ),
        (
            "gh api -X PATCH repos/acme/shop/pulls/1",
            "post-to-code-host",
        ),
        (
            "gh api --method=DELETE repos/acme/shop/git/refs/tags/v1",
            "post-to-code-host",
        ),
        (
            "gh api graphql -f query='mutation { addStar }'",
            "post-to-code-host",
        ),
        ("glab mr create --fill", "post-to-code-host"),
        ("npm test && gh pr create --fill", "post-to-code-host"),
        ("ls | xargs -n1 gh issue close", "post-to-code-host"),
    ] {
        assert_eq!(
            outcome_of(&on, command),
            ("ask".into(), Some(rule.into())),
            "{command}"
        );
    }
}

#[test]
fn reads_dry_runs_and_local_builds_send_nothing_out() {
    for command in [
        "npm publish --dry-run",
        "cargo publish --dry-run",
        "npm install",
        "npm run build",
        "npm pack",
        "cargo build --release",
        "docker build -t app .",
        "docker pull node:22",
        "./gradlew publishToMavenLocal",
        "./gradlew build",
        "mvn verify",
        "goreleaser release --snapshot --clean",
        "terraform plan",
        "terraform init",
        "kubectl get deploy -n prod",
        "kubectl -n prod describe pod api",
        "kubectl apply --dry-run=client -f x.yaml",
        "helm template ./chart",
        "helm upgrade api ./chart --dry-run",
        "vercel --version",
        "vercel env pull",
        "npx wrangler dev",
        "netlify status",
        "gcloud run services list",
        "aws cloudformation describe-stacks",
        "gh pr view 12",
        "gh pr list --state open",
        "gh pr checkout 12",
        "gh issue view 7 --json body",
        "gh release view v1",
        "gh run view 99 --log-failed",
        "gh api repos/acme/shop/pulls",
        "gh api -X GET search/issues -f q=x",
        "gh api graphql -f query='query { viewer { login } }'",
        "glab mr view 3",
        "git push origin topic",
    ] {
        assert_eq!(refused(command), None, "{command}");
    }
}

#[test]
fn a_project_can_allow_or_forbid_what_is_published_deployed_or_posted() {
    let settings = json!({"safety": {"enabled": true,
        "outcomes": {"post-to-code-host": "allow", "deploy-environment": "forbid"},
        "rules": [{"id": "release-dry", "command": ["npm", "publish"], "outcome": "allow"}]}});
    assert_eq!(outcome_of(&settings, "gh pr create --fill").0, "allow");
    assert_eq!(
        outcome_of(&settings, "terraform apply"),
        ("forbid".into(), Some("deploy-environment".into()))
    );
    assert_eq!(outcome_of(&settings, "npm publish").0, "allow");
    assert_eq!(
        outcome_of(&settings, "cargo publish"),
        ("ask".into(), Some("publish-release".into()))
    );
    let left_out = json!({"safety": {"enabled": true, "disables": ["publish-release"]}});
    assert_eq!(outcome_of(&left_out, "npm publish").0, "allow");
}

#[test]
fn hook_failure_is_open_or_closed_and_only_closed_asks_to_stop_the_call() {
    for value in ["open", "closed"] {
        assert!(validate(&json!({"hookFailure": value})).is_ok(), "{value}");
    }
    for value in [json!("block"), json!(true), json!(null)] {
        let error = validate(&json!({"hookFailure": value})).unwrap_err();
        assert!(error.contains("safety.hookFailure"), "{error}");
    }
    assert!(fails_closed(&json!({"safety": {"hookFailure": "closed"}})));
    assert!(!fails_closed(&json!({"safety": {"hookFailure": "open"}})));
    assert!(!fails_closed(&json!({"safety": {}})));
}
