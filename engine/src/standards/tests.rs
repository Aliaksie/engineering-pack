use super::*;

const INTENTS: &[&str] = &["implement", "plan", "review", "story", "verify", "explore"];

fn settings(standards: Value) -> Value {
    json!({
        "modules": [
            {"name": "orders", "path": "services/orders", "layers": ["backend"]},
            {"name": "console", "path": "ui", "layers": ["ui"]}
        ],
        "standards": standards,
    })
}

fn work<'a>(intent: &'a str, files: &'a [String], modules: &'a [Value]) -> Work<'a> {
    Work {
        intent,
        files,
        modules,
        languages: &[],
        layers: &[],
    }
}

fn ids(selected: &[Value]) -> Vec<&str> {
    selected.iter().filter_map(|s| s["id"].as_str()).collect()
}

#[test]
fn declarations_are_validated_before_anything_routes_them() {
    let modules = ["orders", "console"];
    let ok = json!([
        {"id": "commits", "anchor": "conventional-commits"},
        {"id": "api", "file": "docs/api.md", "summary": "REST naming", "scope": {"layers": ["backend"]}},
        {"id": "ui-docs", "folder": "docs/ui", "scope": {"modules": ["console"]}},
        {"id": "lint", "run": {"command": "pnpm", "args": ["lint"], "cwd": "ui"}},
        {"id": "migrations", "checklist": ["Backward compatible"], "scope": {"paths": ["db/"]}},
        {"id": "stories", "anchor": "connextra", "scope": {"paths": ["docs/stories"], "intents": ["story"]}}
    ]);
    assert_eq!(validate(&ok, &modules, INTENTS), Ok(()));
    for (bad, why) in [
        (
            json!([{"id": "x", "anchor": "Arc 42"}]),
            "kebab anchor names",
        ),
        (
            json!([{"id": "x", "file": "a.md", "anchor": "semver"}]),
            "one source",
        ),
        (json!([{"id": "x"}]), "a source or content"),
        (json!([{"id": "x", "file": "../a.md"}]), "project-relative"),
        (
            json!([{"id": "x", "file": "a.md"}, {"id": "x", "file": "b.md"}]),
            "unique ids",
        ),
        (
            json!([{"id": "x", "file": "a.md", "scope": {"modules": ["billing"]}}]),
            "declared modules",
        ),
        (
            json!([{"id": "x", "file": "a.md", "scope": {"intents": ["deploy"]}}]),
            "known intents",
        ),
        (
            json!([{"id": "x", "file": "a.md", "level": "check"}]),
            "check needs something to check",
        ),
        (
            json!([{"id": "x", "file": "a.md", "level": "error"}]),
            "known levels",
        ),
        (
            json!([{"id": "x", "file": "a.md", "scope": {"languages": []}}]),
            "non-empty scope lists",
        ),
        (json!([{"id": "X", "file": "a.md"}]), "kebab ids"),
        (
            json!([{"id": "x", "checklist": ["a"], "when": ["visible"]}]),
            "known when facts",
        ),
        (
            json!([{"id": "x", "checklist": ["a"], "when": ["prose", "prose"]}]),
            "distinct when facts",
        ),
        (
            json!([{"id": "x", "checklist": ["a"], "when": []}]),
            "a non-empty when",
        ),
    ] {
        assert!(validate(&bad, &modules, INTENTS).is_err(), "{why}");
    }
}

#[test]
fn anchors_resolve_against_the_project_catalogs_when_settings_load() {
    let with = |standards: Value, loaded: Value| {
        let mut settings = settings(standards);
        settings["anchors"]["loaded"] = loaded;
        validate_anchors(&settings)
    };
    let standard = |anchor: &str| json!([{"id": "x", "anchor": anchor}]);
    let refused = with(standard("clean-code"), json!([])).unwrap_err();
    assert!(
        refused.starts_with("standard x: anchor clean-code is not offered: "),
        "a refused name says why: {refused}"
    );
    assert_eq!(
        with(standard("no-such-anchor"), json!([])).unwrap_err(),
        "standard x: unknown anchor no-such-anchor",
        "an unknown name is refused, not guessed"
    );
    for name in ["arc42", "adr-according-to-nygard", "nygard-adr", "semver"] {
        assert_eq!(with(standard(name), json!([])), Ok(()), "{name}");
    }
    assert!(
        with(
            json!([{"id": "x", "anchor": "arc42", "level": "check"}]),
            json!([])
        )
        .unwrap_err()
        .contains("has no check"),
        "a catalog name has nothing to check"
    );
    let own = json!([{"id": "clean-code", "summary": "Ours", "source": "a.json"}]);
    assert_eq!(
        with(standard("clean-code"), own),
        Ok(()),
        "a project may define a name Craft refuses"
    );
    let mut disabled = settings(json!([]));
    disabled["anchors"]["disables"] = json!(["testing-pyramid", "nope"]);
    assert_eq!(
        validate_anchors(&disabled).unwrap_err(),
        "anchors.disables: unknown anchor nope"
    );
}

#[test]
fn levels_follow_the_form_of_the_declaration() {
    let mut project = settings(json!([]));
    project["anchors"]["loaded"] = json!([
        {"id": "our-adr", "summary": "Owner named", "checklist": ["Owner"], "source": "a.json"}
    ]);
    let level = |standard: Value| level(&project, &standard).to_owned();
    assert_eq!(level(json!({"anchor": "semver"})), "check");
    assert_eq!(level(json!({"anchor": "arc42"})), "advise");
    assert_eq!(level(json!({"anchor": "our-adr"})), "review");
    assert_eq!(level(json!({"file": "a.md"})), "advise");
    assert_eq!(level(json!({"run": {"command": "x"}})), "check");
    assert_eq!(level(json!({"checklist": ["a"]})), "review");
    assert_eq!(
        level(json!({"anchor": "semver", "level": "advise"})),
        "advise"
    );
}

#[test]
fn a_project_entry_replaces_the_built_in_one_with_its_id() {
    let mut project = settings(json!([
        {"id": "changelog", "anchor": "keep-a-changelog"},
        {"id": "versions", "anchor": "semver"},
        {"id": "ddd", "anchor": "domain-driven-design"}
    ]));
    project["anchors"]["loaded"] = json!([
        {"id": "keep-a-changelog", "summary": "Our variant", "check": "keep-a-changelog", "source": "a.json"},
        {"id": "semantic-versioning", "summary": "Calendar versions", "source": "a.json"}
    ]);
    let shown = select(&project, &work("implement", &[], &[]));
    assert_eq!(shown[0]["summary"], "Our variant");
    assert_eq!(
        shown[1]["summary"], "Calendar versions",
        "an alias resolves to the project entry"
    );
    assert_eq!(
        shown[1]["level"], "advise",
        "the whole entry is replaced, check included"
    );
    assert_eq!(
        shown[2]["summary"],
        "Domain-Driven Design according to Evans"
    );
    let checks = file_checks(&project, "CHANGELOG.md");
    assert_eq!(
        checks
            .iter()
            .map(|c| (c.standard, c.check.as_str()))
            .collect::<Vec<_>>(),
        [("changelog", "keep-a-changelog")],
        "a reused check brings its files; the replaced semver no longer checks"
    );
}

#[test]
fn a_route_shows_only_the_standards_its_work_falls_under() {
    let settings = settings(json!([
        {"id": "everywhere", "file": "docs/standards.md"},
        {"id": "ui-only", "file": "docs/ui.md", "scope": {"modules": ["console"]}},
        {"id": "migrations", "checklist": ["Backward compatible"], "scope": {"paths": ["services/orders/db"]}},
        {"id": "stories", "anchor": "connextra", "scope": {"paths": ["docs/stories"]}},
        {"id": "adr", "anchor": "nygard-adr", "scope": {"paths": ["docs/adr"]}}
    ]));
    let console = [json!({"name": "console"})];
    let files = ["ui/app.ts".to_string()];
    let selected = select(&settings, &work("implement", &files, &console));
    assert_eq!(ids(&selected), ["everywhere", "ui-only"]);

    let files = ["services/orders/db/001.sql".to_string()];
    let selected = select(&settings, &work("implement", &files, &[]));
    assert_eq!(ids(&selected), ["everywhere", "migrations"]);
    assert_eq!(selected[1]["checklist"], json!(["Backward compatible"]));
    assert_eq!(selected[1]["level"], "review");
}

#[test]
fn craft_defaults_are_opt_in_advised_and_yield_to_the_project() {
    let mut project = settings(json!([]));
    assert!(
        select(&project, &work("story", &[], &[])).is_empty(),
        "no defaults unless the project turns them on"
    );
    project["anchors"]["defaults"] = json!(true);
    let story = select(&project, &work("story", &[], &[]));
    assert_eq!(ids(&story), ["invest", "moscow"]);
    assert!(
        story
            .iter()
            .all(|s| s["level"] == "advise" && s["default"] == true)
    );
    assert!(
        story
            .iter()
            .all(|s| s["summary"].as_str().is_some_and(|s| !s.is_empty()))
    );
    assert_eq!(
        ids(&select(&project, &work("plan", &[], &[]))),
        ["adr-according-to-nygard"]
    );
    assert_eq!(
        ids(&select(&project, &work("review", &[], &[]))),
        ["testing-pyramid", "kiss-principle"]
    );
    assert!(select(&project, &work("explore", &[], &[])).is_empty());

    project["anchors"]["disables"] = json!(["moscow", "nygard-adr"]);
    assert_eq!(ids(&select(&project, &work("story", &[], &[]))), ["invest"]);
    assert!(
        select(&project, &work("plan", &[], &[])).is_empty(),
        "an alias disables its canonical id"
    );

    project["standards"] =
        json!([{"id": "decisions", "anchor": "madr", "scope": {"paths": ["docs/decisions"]}}]);
    project["anchors"]["disables"] = json!([]);
    assert_eq!(
        ids(&select(&project, &work("plan", &[], &[]))),
        ["decisions"],
        "a declared standard for the kind of work replaces the defaults: no Nygard in a MADR repo"
    );
    project["standards"] =
        json!([{"id": "pyramid", "anchor": "testing-pyramid", "scope": {"intents": ["verify"]}}]);
    assert_eq!(
        ids(&select(&project, &work("review", &[], &[]))),
        ["kiss-principle"],
        "an anchor the project already names is not added again"
    );
    project["standards"] = json!([]);
    project["anchors"]["loaded"] =
        json!([{"id": "invest", "summary": "Our story rules", "source": "a.json"}]);
    assert_eq!(
        select(&project, &work("story", &[], &[]))[0]["summary"],
        "Our story rules"
    );

    project["anchors"]["loaded"] = json!([]);
    project["routing"]["standardChecks"] = json!(true);
    assert!(
        commit_checks(&project).is_empty()
            && file_checks(&project, "docs/adr/0001-x.md").is_empty(),
        "a default is never checked"
    );
}

#[test]
fn product_and_architecture_work_reach_their_standards_without_files() {
    let settings = settings(json!([
        {"id": "ui-only", "file": "docs/ui.md", "scope": {"modules": ["console"]}},
        {"id": "stories", "anchor": "connextra", "scope": {"paths": ["docs/stories"]}},
        {"id": "adr", "anchor": "nygard-adr", "scope": {"paths": ["docs/adr"]}},
        {"id": "qa", "file": "docs/testing.md", "scope": {"intents": ["verify", "explore"]}}
    ]));
    let story = select(&settings, &work("story", &[], &[]));
    assert_eq!(ids(&story), ["stories"]);
    assert!(
        story[0]["summary"].as_str().is_some_and(|s| !s.is_empty()),
        "an anchor summarizes itself"
    );
    assert_eq!(ids(&select(&settings, &work("plan", &[], &[]))), ["adr"]);
    assert_eq!(ids(&select(&settings, &work("explore", &[], &[]))), ["qa"]);
    assert!(
        select(&settings, &work("implement", &[], &[])).is_empty(),
        "a place-scoped rule is not every request's"
    );
}

#[test]
fn a_request_that_writes_no_code_hears_its_gates_at_the_edit() {
    let settings = settings(json!([
        {"id": "commits", "anchor": "conventional-commits"},
        {"id": "public-text", "file": "docs/text.md", "level": "review"},
        {"id": "fast-gate", "run": {"command": "npm", "args": ["run", "check:fast"], "stage": "pr"}},
        {"id": "story-lint", "run": {"command": "npm", "args": ["run", "lint:stories"]},
         "scope": {"intents": ["story"]}}
    ]));
    for intent in WRITES_NO_CODE {
        let expected: &[&str] = if intent == "story" {
            &["public-text", "story-lint"]
        } else {
            &["public-text"]
        };
        assert_eq!(
            ids(&select(&settings, &work(intent, &[], &[]))),
            expected,
            "{intent}"
        );
    }
    let files = vec!["docs/stories/checkout.md".to_string()];
    assert_eq!(
        ids(&select(&settings, &work("story", &files, &[]))),
        ["commits", "public-text", "fast-gate", "story-lint"],
        "the edit of a document hears every gate covering it"
    );
    for intent in ["implement", "verify", "review"] {
        assert_eq!(
            ids(&select(&settings, &work(intent, &[], &[]))),
            ["commits", "public-text", "fast-gate"],
            "{intent}"
        );
    }
}

#[test]
fn a_file_that_commonly_holds_secrets_is_never_read_for_a_check() {
    let settings = settings(json!([
        {"id": "env", "anchor": "keep-a-changelog", "scope": {"paths": [".env", "config"]}},
        {"id": "rings", "anchor": "hexagonal-architecture"}
    ]));
    assert!(!file_checks(&settings, "config/CHANGELOG.md").is_empty());
    for file in [
        ".env",
        "config/secrets.yaml",
        "services/orders/credentials.json",
    ] {
        assert!(file_checks(&settings, file).is_empty(), "{file}");
        assert!(import_checks(&settings, file).is_empty(), "{file}");
    }
}

#[test]
fn anchor_checks_read_the_files_their_standard_names() {
    let settings = settings(json!([
        {"id": "changelog", "anchor": "keep-a-changelog"},
        {"id": "adr", "anchor": "nygard-adr", "scope": {"paths": ["docs/adr/"]}},
        {"id": "requirements", "anchor": "ears"},
        {"id": "commits", "anchor": "conventional-commits"},
        {"id": "advice-only", "anchor": "gherkin", "level": "advise"}
    ]));
    let pairs = |checks: Vec<Check>| {
        checks
            .into_iter()
            .map(|check| (check.standard.to_owned(), check.check))
            .collect::<Vec<_>>()
    };
    let pair = |standard: &str, check: &str| vec![(standard.to_owned(), check.to_owned())];
    assert_eq!(
        pairs(file_checks(&settings, "CHANGELOG.md")),
        pair("changelog", "keep-a-changelog")
    );
    assert_eq!(
        pairs(file_checks(&settings, "packages/x/CHANGELOG.md")),
        pair("changelog", "keep-a-changelog")
    );
    assert_eq!(
        pairs(file_checks(&settings, "docs/adr/0001-store.md")),
        pair("adr", "nygard-adr")
    );
    assert!(
        file_checks(&settings, "docs/adr-notes.md").is_empty(),
        "whole path components"
    );
    // A folder narrows an anchor's own files; a path that names a file selects it.
    let scoped = self::settings(json!([
        {"id": "api-changelog", "anchor": "keep-a-changelog", "scope": {"paths": ["api"]}},
        {"id": "history", "anchor": "keep-a-changelog", "scope": {"paths": ["docs/HISTORY.md"]}}
    ]));
    assert_eq!(
        pairs(file_checks(&scoped, "api/CHANGELOG.md")),
        pair("api-changelog", "keep-a-changelog")
    );
    assert!(file_checks(&scoped, "api/README.md").is_empty());
    assert!(file_checks(&scoped, "web/CHANGELOG.md").is_empty());
    assert_eq!(
        pairs(file_checks(&scoped, "docs/HISTORY.md")),
        pair("history", "keep-a-changelog")
    );
    assert!(
        file_checks(&settings, "docs/requirements.md").is_empty(),
        "no layout is assumed for EARS"
    );
    assert!(
        file_checks(&settings, "features/login.feature").is_empty(),
        "advise is not checked"
    );
    assert_eq!(
        pairs(commit_checks(&settings)),
        pair("commits", "conventional-commits")
    );

    let off = json!({"routing": {"standardChecks": false}, "standards": settings["standards"]});
    assert!(file_checks(&off, "CHANGELOG.md").is_empty());
    assert!(commit_checks(&off).is_empty());
}

#[test]
fn only_failing_standards_are_reported() {
    let checks = [Check {
        standard: "commits",
        anchor: "conventional-commits",
        check: "conventional-commits".into(),
    }];
    assert!(verdicts(&checks, "fix(parser): keep quoted keys", None).is_empty());
    let found = verdicts(&checks, "Fixed the parser", None);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0]["standard"], "commits");
    assert!(
        found[0]["findings"]
            .as_array()
            .is_some_and(|f| !f.is_empty())
    );
}

#[test]
fn shell_commands_that_commit_are_recognized() {
    for command in [
        "git commit -m 'fix: x'",
        "git add . && git commit -F msg.txt",
        "cd repo; /usr/bin/git -C sub -c user.name=x commit --amend",
        "git --no-pager commit",
        "(cd repo && git commit -m x)",
        "git commit -m \"it's done; really\"",
        "cat > m.txt <<'EOF'\nfix: x\nEOF\ngit commit -F m.txt",
        "git commit -F - <<-EOF\n\tfix: a | b\n\tEOF",
        // Quotes in a comment, arithmetic shifts and ANSI-C quoting hide no later command.
        "# commit the user's changes\ngit add -A\ngit commit -m x",
        "mask=$((1<<3))\ngit commit -m x",
        "x=$((a << b))\ngit commit -m x",
        "echo $'it\\'s'; git commit -m x",
        "cat <<EOF\r\nnotes\r\nEOF\r\ngit commit -m x",
        // A here-document that never ends is read as commands.
        "cat <<EOF\ngit commit -m x",
    ] {
        assert!(commits(command), "{command}");
    }
    for command in [
        "git log --grep commit",
        "echo git commit",
        "gitk",
        "git status | grep commit",
        // Quoted text naming the command, split at a separator inside the quotes.
        "awk '/stage commit|git commit|msg/{print}' log.txt",
        "grep -n \"git add -A && git commit\" notes.md",
        // A here-document body is data handed to a program.
        "python3 - <<'EOF'\ncombined = 'x' and \"git add -A && git commit -F m\"\nEOF",
        "cat <<EOF > notes.md\nrun: git add . && git commit\nEOF\necho done",
    ] {
        assert!(!commits(command), "{command}");
    }
}

#[test]
fn a_commit_names_the_directory_it_runs_in() {
    use CommitDirectory::{Changes, Unknown};
    let env = |name: &str| match name {
        "SCRATCH" => Some("/scratch/job".to_string()),
        "HOME" => Some("/home/me".to_string()),
        _ => None,
    };
    let changes = |parts: &[&str]| Changes(parts.iter().map(|p| p.to_string()).collect());
    for (command, expected) in [
        ("git commit -m x", vec![changes(&[])]),
        (
            "cd /tmp/clone && git commit -m x",
            vec![changes(&["/tmp/clone"])],
        ),
        (
            "cd sub && cd ../other && git commit -m x",
            vec![changes(&["sub", "../other"])],
        ),
        (
            "git -C /tmp/clone commit -m x",
            vec![changes(&["/tmp/clone"])],
        ),
        ("cd /a && git -C b commit -m x", vec![changes(&["/a", "b"])]),
        (
            "pushd \"/tmp/my clone\" && git commit",
            vec![changes(&["/tmp/my clone"])],
        ),
        (
            "git -C '/tmp/my clone' commit -m 'a b'",
            vec![changes(&["/tmp/my clone"])],
        ),
        (
            "W=\"/tmp/my clone\"; cd \"$W\" && git -c user.name=\"A B\" commit",
            vec![changes(&["/tmp/my clone"])],
        ),
        ("cd /tmp/my\\ clone && git commit", vec![Unknown]),
        (
            "cd \"/tmp/clone\" && git commit",
            vec![changes(&["/tmp/clone"])],
        ),
        (
            "cd \"C:\\Users\\me\\clone\" && git commit",
            vec![changes(&["C:\\Users\\me\\clone"])],
        ),
        (
            "cd C:/Users/me/clone && git commit",
            vec![changes(&["C:/Users/me/clone"])],
        ),
        // Unquoted, Bash reads `C:\Users` as `C:Users`.
        ("cd C:\\Users\\me && git commit", vec![Unknown]),
        // A variable the host names or the command sets once to plain text resolves.
        (
            "cd $SCRATCH/tmp/repo && git commit -m x",
            vec![changes(&["/scratch/job/tmp/repo"])],
        ),
        (
            "cd \"${SCRATCH}/repo\" && git commit -m x",
            vec![changes(&["/scratch/job/repo"])],
        ),
        (
            "cd ~/repo && git commit -m x",
            vec![changes(&["/home/me/repo"])],
        ),
        (
            "SCRATCH=/elsewhere; cd $SCRATCH && git commit -m x",
            vec![changes(&["/elsewhere"])],
        ),
        (
            "rm -rf /tmp/r; S=\"/tmp/r\" && mkdir $S && cd $S/a && git init && git commit -m x",
            vec![changes(&["/tmp/r/a"])],
        ),
        (
            "export S=$SCRATCH/r\ngit -C ${S} commit -m x",
            vec![changes(&["/scratch/job/r"])],
        ),
        // One set twice, by a command, for one command or in a branch does not.
        ("S=/a; S=/b; cd $S && git commit", vec![Unknown]),
        ("S=/a; S+=/b; cd $S && git commit", vec![Unknown]),
        ("S=$(mktemp -d); cd $S && git commit", vec![Unknown]),
        ("S=/a mkdir x; cd $S && git commit", vec![Unknown]),
        ("if a; then S=/a; fi; cd $S && git commit", vec![Unknown]),
        ("cd $S && git commit; S=/a", vec![Unknown]),
        ("(S=/a); cd $S && git commit", vec![Unknown]),
        ("cd $UNSET && git commit -m x", vec![Unknown]),
        ("cd '$SCRATCH' && git commit -m x", vec![Unknown]),
        ("cd - && git commit -m x", vec![Unknown]),
        ("cd /tmp/x && popd && git commit -m x", vec![Unknown]),
        ("cd $(mktemp -d) && git commit -m x", vec![Unknown]),
        // A subshell ends its directory change; one that does not pair up cannot be read.
        ("(cd /tmp/x) && git commit -m x", vec![changes(&[])]),
        (
            "S=/tmp/x; cp -R a $S && (cd $S && git init && git commit -m x) && git commit",
            vec![changes(&["/tmp/x"]), changes(&[])],
        ),
        (
            "cd /tmp/x && P=$(cat m.txt) && git commit -m x",
            vec![changes(&["/tmp/x"])],
        ),
        (
            "cd /tmp/x && printf 'ping() {}' > a && git commit -m x",
            vec![changes(&["/tmp/x"])],
        ),
        ("((cd /tmp/x && ls); git commit)", vec![changes(&[])]),
        ("((cd /tmp/x)); git commit", vec![changes(&[])]),
        ("ls) ; git commit", vec![Unknown]),
        ("git status", vec![]),
    ] {
        let directories: Vec<CommitDirectory> = commit_directories(command, &env)
            .into_iter()
            .map(|commit| commit.directory)
            .collect();
        assert_eq!(directories, expected, "{command}");
    }
}

#[test]
fn a_commit_after_a_passing_craft_check_is_checked() {
    let checked = |command: &str| -> Vec<bool> {
        commit_directories(command, &|_| None)
            .into_iter()
            .map(|commit| commit.checked)
            .collect()
    };
    for command in [
        "craft check && git commit -m x",
        "/opt/craft/support/craft check --stage commit --session S1 && git commit -m x",
        "craft check --stage pr --json && git add -A && git commit -m x",
        "craft check --session S1 --base main && git commit -m x",
    ] {
        assert_eq!(checked(command), [true], "{command}");
    }
    for command in [
        // A failed check would not stop it, or the check left out what the commit takes.
        "craft check; git commit -m x",
        "craft check || git commit -m x",
        "craft check | tee log && git commit -m x",
        "craft check\ngit commit -m x",
        "craft check --stage step && git commit -m x",
        "craft check --file a.rs && git commit -m x",
        "craft check --root other && git commit -m x",
        "craft check --install-hook && git commit -m x",
        "craft route && git commit -m x",
        // Another directory than the one checked.
        "craft check && cd sub && git commit -m x",
        "craft check && git -C ../other commit -m x",
        "craft check && (git commit -m x)",
        "git commit -m x",
    ] {
        assert_eq!(checked(command), [false], "{command}");
    }
    assert_eq!(
        checked("git commit -m a && craft check && git commit -m b"),
        [false, true]
    );
}

fn rings(standards: Value) -> Value {
    json!({
        "modules": [
            {"name": "domain", "path": "src/domain", "dependsOn": []},
            {"name": "app", "path": "src/app", "dependsOn": ["domain"]},
            {"name": "web", "path": "src/web", "dependsOn": ["app", "domain"]},
            {"name": "tools", "path": "tools"}
        ],
        "standards": standards,
    })
}

fn import(line: usize, target: &str, resolved: Option<&str>) -> Import {
    Import {
        line,
        target: target.into(),
        resolved: resolved.map(str::to_owned),
    }
}

#[test]
fn module_dependency_checks_report_only_undeclared_edges() {
    let project = rings(json!([{"id": "rings", "anchor": "hexagonal-architecture"}]));
    assert_eq!(
        anchors::resolve(&project, "ports-and-adapters").map(|a| a.tier),
        Some(Tier::Facts)
    );
    assert_eq!(level(&project, &project["standards"][0]), "check");
    let checks = import_checks(&project, "src/domain/order.ts");
    assert_eq!(
        checks
            .iter()
            .map(|c| (c.standard, c.check.as_str()))
            .collect::<Vec<_>>(),
        [("rings", "module-dependencies")]
    );
    assert!(file_checks(&project, "src/domain/order.ts").is_empty());
    let imports = [
        import(1, "./money", Some("src/domain/money")),
        import(2, "../web/http", Some("src/web/http")),
        import(3, "lodash", None),
        import(4, "../../tools/gen", Some("tools/gen")),
    ];
    let found = dependency_verdicts(&project, &checks, "src/domain/order.ts", &imports);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0]["standard"], "rings");
    let findings = found[0]["findings"].as_array().unwrap();
    assert_eq!(
        findings
            .iter()
            .map(|f| (f["line"].as_u64().unwrap(), f["rule"].as_str().unwrap()))
            .collect::<Vec<_>>(),
        [(2, "undeclared-dependency"), (4, "undeclared-dependency")]
    );
    assert!(
        findings[0]["message"]
            .as_str()
            .unwrap()
            .contains("module web")
    );
    // Inward edges are declared; a module without dependsOn is not checked at all.
    let inward = [import(1, "../domain/order", Some("src/domain/order"))];
    assert!(dependency_verdicts(&project, &checks, "src/web/routes.ts", &inward).is_empty());
    let outward = [import(1, "../src/web/http", Some("src/web/http"))];
    assert!(!guards_dependencies(&project, "tools/gen.ts"));
    assert!(dependency_verdicts(&project, &checks, "tools/gen.ts", &outward).is_empty());
    assert!(!guards_dependencies(&project, "README.md"));
}

#[test]
fn module_dependency_checks_follow_scope_and_project_anchors() {
    let scoped = rings(json!([
        {"id": "rings", "anchor": "clean-architecture", "scope": {"paths": ["src/domain/"]}}
    ]));
    assert_eq!(import_checks(&scoped, "src/domain/a.rs").len(), 1);
    assert!(import_checks(&scoped, "src/web/a.rs").is_empty());
    let advised = rings(json!([
        {"id": "rings", "anchor": "hexagonal-architecture", "level": "advise"}
    ]));
    assert!(import_checks(&advised, "src/domain/a.rs").is_empty());
    // A project anchor reuses the check by naming it: the boundary rule without an
    // architecture name.
    let mut project = rings(json!([{"id": "boundaries", "anchor": "module-boundaries"}]));
    project["anchors"]["loaded"] = json!([
        {"id": "module-boundaries", "summary": "Modules import only what dependsOn lists.", "check": "module-dependencies", "source": "a.json"}
    ]);
    assert_eq!(
        anchors::resolve(&project, "module-boundaries").map(|a| a.tier),
        Some(Tier::Facts)
    );
    assert_eq!(import_checks(&project, "src/app/a.rs").len(), 1);
}

#[test]
fn a_task_brief_carries_the_standards_of_its_owned_scope() {
    let project = settings(json!([
        {"id": "orders-api", "checklist": ["Errors map to status codes"], "scope": {"modules": ["orders"]}},
        {"id": "ui-copy", "file": "docs/copy.md", "scope": {"paths": ["ui"]}},
        {"id": "stories", "file": "docs/stories.md", "scope": {"intents": ["story"]}},
        {"id": "everywhere", "file": "docs/style.md"}
    ]));
    let task = |scope: Value| json!({"id": "t", "files": [], "scope": scope});
    let owned = for_task(
        &project,
        &task(json!({"paths": ["services/orders/**/*.rs"]})),
    );
    assert_eq!(ids(&owned), vec!["orders-api", "everywhere"]);
    assert_eq!(owned[0]["checklist"], json!(["Errors map to status codes"]));
    let files = for_task(&project, &json!({"files": ["ui/app.tsx"]}));
    assert_eq!(ids(&files), vec!["ui-copy", "everywhere"]);
    // No owned scope: nothing to narrow by, so the brief stays as it was.
    assert!(for_task(&project, &task(json!({}))).is_empty());
    assert!(for_task(&project, &task(json!({"paths": ["**"]}))).is_empty());
}

#[test]
fn a_spawned_worker_hears_the_standards_of_the_delegating_scope() {
    let project = settings(json!([
        {"id": "orders-api", "scope": {"modules": ["orders"]}},
        {"id": "ui-copy", "file": "docs/copy.md", "scope": {"paths": ["ui"]}},
        {"id": "stories", "file": "docs/stories.md", "scope": {"intents": ["story"]}},
        {"id": "everywhere", "file": "docs/style.md"}
    ]));
    let routed = [json!("services/orders/src/api.rs")];
    let work = delegated(&project, Some("implement"), &routed, None);
    assert_eq!(ids(&work), vec!["orders-api", "everywhere"]);
    // Story work without files hears what story work names, as a route there shows.
    assert_eq!(
        ids(&delegated(&project, Some("story"), &[], None)),
        vec!["stories", "everywhere"]
    );
    // The bound task's owned scope adds its own standards, each id once.
    let task = json!({"id": "t", "files": ["ui/app.tsx"], "scope": {}});
    assert_eq!(
        ids(&delegated(
            &project,
            Some("implement"),
            &routed,
            Some(&task)
        )),
        vec!["orders-api", "everywhere", "ui-copy"]
    );
    // Nothing established and no task: nothing to carry, no guess.
    assert!(delegated(&project, None, &[], None).is_empty());
}

#[test]
fn a_resumed_task_keeps_only_the_checked_and_reviewed_standards_of_its_scope() {
    let project = settings(json!([
        {"id": "orders-api", "scope": {"modules": ["orders"]}},
        {"id": "commits", "anchor": "conventional-commits"},
        {"id": "review-orders", "file": "docs/review.md", "level": "review", "scope": {"modules": ["orders"]}},
        {"id": "ui-check", "run": {"command": "npm"}, "scope": {"paths": ["ui"]}}
    ]));
    let routed = [json!("services/orders/src/api.rs")];
    assert_eq!(
        ids(&pinned(&project, Some("implement"), &routed, None)),
        vec!["commits", "review-orders"]
    );
    // The bound task's scope pins its own checks, without the session having routed there.
    let task = json!({"id": "t", "files": ["ui/app.tsx"], "scope": {}});
    assert_eq!(
        ids(&pinned(&project, None, &[], Some(&task))),
        vec!["commits", "ui-check"]
    );
    assert!(pinned(&project, None, &[], None).is_empty());
}

#[test]
fn when_belongs_to_a_review_standard() {
    let declared = |standard: Value| {
        validate(&json!([standard.clone()]), &[], INTENTS)?;
        validate_anchors(&settings(json!([standard])))
    };
    assert_eq!(
        declared(json!({"id": "x", "checklist": ["a"], "when": ["behavior", "prose"]})),
        Ok(())
    );
    for advised in [
        json!({"id": "x", "file": "a.md", "when": ["prose"]}),
        json!({"id": "x", "run": {"command": "lint"}, "when": ["prose"]}),
        json!({"id": "x", "checklist": ["a"], "level": "advise", "when": ["prose"]}),
    ] {
        assert!(declared(advised.clone()).is_err(), "{advised}");
    }
}

/// A conditional item is listed only when a changed file in its own scope holds one of its
/// facts: the fact in a file outside the scope does not count.
#[test]
fn a_conditional_review_item_needs_its_fact_in_its_scope() {
    let project = settings(json!([
        {"id": "always", "checklist": ["a"]},
        {"id": "changelog", "checklist": ["b"], "scope": {"paths": ["services"]}, "when": ["behavior"]},
        {"id": "text", "checklist": ["c"], "when": ["prose", "structure"]}
    ]));
    let reviewed = |facts: &[(&str, &[&str])]| -> Vec<String> {
        let files: Vec<Value> = facts.iter().map(|(file, _)| json!(file)).collect();
        let scope = crate::routing::scope(&project, &files).unwrap();
        let facts: Vec<(String, Vec<&str>)> = facts
            .iter()
            .map(|(file, held)| ((*file).to_owned(), held.to_vec()))
            .collect();
        reviewed(&project, "implement", &scope, &facts)
            .iter()
            .map(|standard| standard["id"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(reviewed(&[("services/orders/a.rs", &[])]), vec!["always"]);
    assert_eq!(
        reviewed(&[
            ("services/orders/a_test.rs", &[]),
            ("docs/guide.md", &["behavior", "prose"])
        ]),
        vec!["always", "text"],
        "behavior outside the changelog scope"
    );
    assert_eq!(
        reviewed(&[("services/orders/a.rs", &["behavior", "structure"])]),
        vec!["always", "changelog", "text"]
    );
}

#[test]
fn a_review_checks_every_standard_whose_place_covers_the_change() {
    let project = settings(json!([
        {"id": "commits", "anchor": "conventional-commits"},
        {"id": "api", "file": "docs/api.md", "summary": "REST naming", "level": "advise", "scope": {"modules": ["orders"]}},
        {"id": "ui-docs", "folder": "docs/ui", "scope": {"modules": ["console"]}},
        {"id": "changelog", "checklist": ["Users read a line"], "when": ["behavior"]},
        {"id": "stories", "anchor": "connextra", "scope": {"paths": ["services"], "intents": ["story"]}},
        {"id": "reviewed", "checklist": ["Named"], "scope": {"intents": ["review"]}}
    ]));
    let files = [json!("services/orders/total.rs")];
    let scope = crate::routing::scope(&project, &files).unwrap();
    let selected = for_review(&project, &scope);
    assert_eq!(ids(&selected), ["commits", "api", "changelog", "reviewed"]);
    assert_eq!(selected[1]["level"], "advise");
    assert_eq!(selected[2]["when"], json!(["behavior"]));
    let nothing = crate::routing::scope(&project, &[]).unwrap();
    assert!(for_review(&project, &nothing).is_empty());
}

#[test]
fn a_review_default_yields_to_a_declared_standard_of_the_same_id() {
    let mut project = settings(json!([
        {"id": "kiss-principle", "file": "docs/simple.md"}
    ]));
    project["anchors"]["defaults"] = json!(true);
    let files = [json!("services/orders/total.rs")];
    let scope = crate::routing::scope(&project, &files).unwrap();
    let selected = for_review(&project, &scope);
    assert_eq!(ids(&selected), ["kiss-principle", "testing-pyramid"]);
    assert_eq!(selected[0]["file"], "docs/simple.md");
}
