use super::*;

fn history(rows: &[(&str, Value)]) -> Map<String, Value> {
    rows.iter()
        .map(|(field, steps)| (field.to_string(), steps.clone()))
        .collect()
}

fn copy(path: &str, scope: &'static str, name: &str, digest: &str) -> Copy {
    Copy {
        path: path.into(),
        scope,
        name: Some(name.into()),
        digest: Some(digest.into()),
    }
}

fn skill<'a>(explanation: &'a Value, id: &str) -> &'a Value {
    explanation["skills"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["skill"] == id)
        .unwrap_or_else(|| panic!("no row for {id} in {explanation:#}"))
}

#[test]
fn a_standard_names_its_layer_what_it_hid_and_its_scope() {
    let settings = json!({"standards": [
        {"id": "api", "level": "review", "scope": {"paths": ["billing/"]}},
        {"id": "commits", "level": "check"}
    ]});
    let route = json!({"intent": "implement", "standards": [
        {"id": "api", "level": "review"},
        {"id": "commits", "level": "check"},
        {"id": "kiss-principle", "level": "advice"}
    ]});
    let history = history(&[
        (
            "standards[api]",
            json!([{"origin": "organization", "value": {}}, {"origin": "project", "value": {}}]),
        ),
        (
            "standards[commits]",
            json!([{"origin": "user", "value": {}}]),
        ),
        (
            "standards[legacy]",
            json!([{"origin": "organization", "value": {}}, {"origin": "project", "disabled": true}]),
        ),
    ]);
    let facts = Facts {
        host: "claude",
        history: &history,
        copies: &[],
        packaged: &Map::new(),
    };
    let explanation = explain(&settings, &route, &facts);
    let rows = explanation["standards"].as_array().unwrap();
    assert_eq!(rows[0]["layer"], "project");
    assert_eq!(rows[0]["overrides"], json!([{"origin": "organization"}]));
    assert_eq!(
        rows[0]["selectedBy"],
        json!({"scope": {"paths": ["billing/"]}})
    );
    assert_eq!(rows[1]["layer"], "user");
    assert_eq!(rows[1]["selectedBy"], json!({"scope": "every change"}));
    assert_eq!(rows[2]["layer"], "craft-default");
    assert_eq!(
        rows[3],
        json!({"id": "legacy", "status": "disabled", "layer": "project", "overrides": [{"origin": "organization"}]})
    );
}

#[test]
fn safety_entries_name_the_layer_that_set_or_disabled_them() {
    let history = history(&[
        (
            "safety.rules[no-prod]",
            json!([{"origin": "organization", "value": {}}]),
        ),
        (
            "safety.disables",
            json!([{"origin": "user", "value": []}, {"origin": "project", "value": ["force-push"]}]),
        ),
        (
            "routing.editHints",
            json!([{"origin": "project", "value": true}]),
        ),
    ]);
    let facts = Facts {
        host: "codex",
        history: &history,
        copies: &[],
        packaged: &Map::new(),
    };
    let explanation = explain(&json!({}), &json!({"intent": "implement"}), &facts);
    assert_eq!(
        explanation["safety"],
        json!([
            {"field": "safety.rules[no-prod]", "layer": "organization"},
            {"field": "safety.disables", "layer": "project", "overrides": [{"origin": "user"}]}
        ])
    );
}

#[test]
fn a_replaced_package_skill_names_its_replacement_and_how_to_restore_it() {
    let route = json!({
        "intent": "review",
        "skills": ["project:team-review"],
        "skillSources": [{"skill": "project:team-review", "source": "project", "path": ".claude/skills/team-review", "replaces": ["craft-review:review-change"]}]
    });
    let copies = [copy(
        ".claude/skills/team-review",
        "project",
        "team-review",
        "a",
    )];
    let facts = Facts {
        host: "claude",
        history: &Map::new(),
        copies: &copies,
        packaged: &Map::new(),
    };
    let explanation = explain(&json!({}), &route, &facts);
    let own = skill(&explanation, "project:team-review");
    assert_eq!(own["status"], "routed");
    assert_eq!(
        own["selectedBy"]["replaces"],
        json!(["craft-review:review-change"])
    );
    assert_eq!(
        own["copies"],
        json!([{"path": ".claude/skills/team-review", "scope": "project", "name": "team-review"}])
    );
    assert!(own["upgrade"].as_str().unwrap().contains("project owns it"));
    let displaced = skill(&explanation, "craft-review:review-change");
    assert_eq!(displaced["status"], "replaced");
    assert_eq!(displaced["replacedBy"], "project:team-review");
    assert!(
        displaced["change"]
            .as_str()
            .unwrap()
            .contains("remove the declaration")
    );
}

#[test]
fn an_unavailable_replacement_keeps_the_package_skill_and_says_why() {
    let route = json!({
        "intent": "review",
        "skills": ["craft-review:review-change"],
        "skillSources": [{"skill": "project:team-review", "source": "project", "path": ".agents/skills/team-review", "status": "unavailable", "reason": "claude does not read .agents/skills"}],
        "loading": {"selections": [{"id": "review", "skills": ["craft-review:review-change"], "reason": {"intents": ["review"]}}]}
    });
    let facts = Facts {
        host: "claude",
        history: &Map::new(),
        copies: &[],
        packaged: &Map::new(),
    };
    let explanation = explain(&json!({}), &route, &facts);
    let kept = skill(&explanation, "craft-review:review-change");
    assert_eq!(kept["status"], "routed");
    assert_eq!(
        kept["selectedBy"],
        json!({"catalog": "review", "when": {"intents": ["review"]}})
    );
    let own = skill(&explanation, "project:team-review");
    assert_eq!(own["status"], "unavailable");
    assert_eq!(own["reason"], "claude does not read .agents/skills");
}

#[test]
fn a_disabled_skill_names_the_layer_that_disabled_it() {
    let route = json!({
        "intent": "implement",
        "skills": [],
        "skillSources": [{"skill": "craft-engineering:react-engineering", "source": "package", "status": "disabled", "host": "listed"}]
    });
    let history = history(&[(
        "skills.disables",
        json!([{"origin": "organization", "value": ["craft-engineering:react-engineering"]}]),
    )]);
    let facts = Facts {
        host: "claude",
        history: &history,
        copies: &[],
        packaged: &Map::new(),
    };
    let row = explain(&json!({}), &route, &facts);
    let row = skill(&row, "craft-engineering:react-engineering");
    assert_eq!(row["status"], "disabled");
    assert_eq!(row["layer"], "organization");
    assert_eq!(
        row["change"],
        "remove it from skills.disables in the organization layer"
    );
}

#[test]
fn a_user_copy_of_a_project_skill_wins_on_claude_and_both_are_listed_on_codex() {
    let route = json!({"intent": "review", "skills": ["project:team-review"],
        "skillSources": [{"skill": "project:team-review", "source": "project", "path": ".claude/skills/team-review"}]});
    let copies = [
        copy(".claude/skills/team-review", "project", "team-review", "a"),
        copy("~/.claude/skills/team-review", "user", "team-review", "b"),
    ];
    let facts = Facts {
        host: "claude",
        history: &Map::new(),
        copies: &copies,
        packaged: &Map::new(),
    };
    let row = explain(&json!({}), &route, &facts);
    let same = &skill(&row, "project:team-review")["host"]["sameName"];
    assert_eq!(same["rule"], "user-wins");
    assert!(
        same["resolution"]
            .as_str()
            .unwrap()
            .contains("~/.claude/skills/team-review")
    );
    let facts = Facts {
        host: "codex",
        ..facts
    };
    let row = explain(&json!({}), &route, &facts);
    assert_eq!(
        skill(&row, "project:team-review")["host"]["sameName"]["rule"],
        "both-listed"
    );
    let facts = Facts {
        host: "cursor",
        ..facts
    };
    let row = explain(&json!({}), &route, &facts);
    assert_eq!(
        skill(&row, "project:team-review")["host"]["sameName"]["rule"],
        "unknown"
    );
    assert!(
        row["hostRules"]["evidence"]
            .as_str()
            .unwrap()
            .contains("unknown")
    );
}

#[test]
fn a_skill_named_like_a_built_in_says_what_the_host_documents() {
    let route = json!({"intent": "review", "skills": ["project:review"],
        "skillSources": [{"skill": "project:review", "source": "project", "path": ".claude/skills/review"}]});
    let facts = Facts {
        host: "claude",
        history: &Map::new(),
        copies: &[],
        packaged: &Map::new(),
    };
    let row = explain(&json!({}), &route, &facts);
    let built = &skill(&row, "project:review")["host"]["builtIn"];
    assert_eq!(built["rule"], "skill-wins");
    let route = json!({"intent": "review", "skills": ["project:skill-creator"],
        "skillSources": [{"skill": "project:skill-creator", "source": "project", "path": ".agents/skills/skill-creator"}]});
    let facts = Facts {
        host: "codex",
        ..facts
    };
    let row = explain(&json!({}), &route, &facts);
    assert_eq!(
        skill(&row, "project:skill-creator")["host"]["builtIn"]["rule"],
        "unknown"
    );
}

#[test]
fn an_edited_copy_of_a_package_skill_is_compared_with_the_installed_package() {
    let route = json!({"intent": "implement", "skills": ["craft-delivery:review-code"]});
    let packaged = Map::from_iter([("craft-delivery:review-code".to_string(), json!("installed"))]);
    // A flat-name host: the overlay merged the package skill into the project folder.
    let copies = [copy(
        ".agents/skills/craft-delivery-review-code",
        "project",
        "craft-delivery-review-code",
        "edited",
    )];
    let facts = Facts {
        host: "cursor",
        history: &Map::new(),
        copies: &copies,
        packaged: &packaged,
    };
    let row = explain(&json!({}), &route, &facts);
    let row = skill(&row, "craft-delivery:review-code");
    assert_eq!(
        row["copies"][0]["content"],
        "differs-from-installed-package"
    );
    assert!(row["upgrade"].as_str().unwrap().contains("local edits"));
    // A plugin host: a project copy under the bare name is a second skill beside the plugin's.
    let copies = [copy(
        ".claude/skills/review-code",
        "project",
        "review-code",
        "installed",
    )];
    let facts = Facts {
        host: "claude",
        history: &Map::new(),
        copies: &copies,
        packaged: &packaged,
    };
    let row = explain(&json!({}), &route, &facts);
    let row = skill(&row, "craft-delivery:review-code");
    assert_eq!(row["copies"][0]["content"], "same-as-installed-package");
    assert!(
        row["upgrade"]
            .as_str()
            .unwrap()
            .contains("listed beside it")
    );
}

#[test]
fn without_installed_packages_copies_are_not_compared() {
    let route = json!({"intent": "implement", "skills": ["craft-delivery:review-code"]});
    let copies = [copy(
        ".agents/skills/craft-delivery-review-code",
        "project",
        "craft-delivery-review-code",
        "x",
    )];
    let facts = Facts {
        host: "agents",
        history: &Map::new(),
        copies: &copies,
        packaged: &Map::new(),
    };
    let explanation = explain(&json!({}), &route, &facts);
    assert_eq!(
        skill(&explanation, "craft-delivery:review-code")["copies"][0]["content"],
        "not-compared"
    );
    assert_eq!(explanation["packagesCompared"], 0);
    assert_eq!(explanation["packageSkills"], 1);
}

#[test]
fn the_text_names_each_item_with_its_origin() {
    let route = json!({
        "intent": "review",
        "prompt": "review the billing change",
        "standards": [{"id": "api", "level": "review"}],
        "skills": ["project:team-review"],
        "skillSources": [{"skill": "project:team-review", "source": "project", "path": ".claude/skills/team-review", "replaces": ["craft-review:review-change"]}]
    });
    let history = history(&[(
        "standards[api]",
        json!([{"origin": "organization", "value": {}}]),
    )]);
    let facts = Facts {
        host: "claude",
        history: &history,
        copies: &[],
        packaged: &Map::new(),
    };
    let mut route_with = route.clone();
    route_with["explanation"] = explain(&json!({"standards": [{"id": "api"}]}), &route, &facts);
    let text = text(&route_with);
    assert!(
        text.starts_with("intent review (from the prompt)\n"),
        "{text}"
    );
    assert!(
        text.contains("  api (review) from the organization layer; every change"),
        "{text}"
    );
    assert!(
        text.contains("  craft-review:review-change: replaced by project:team-review"),
        "{text}"
    );
    assert!(
        text.contains("host rules for claude: documented (https://code.claude.com/docs/en/skills)"),
        "{text}"
    );
    assert!(text.contains("installed packages: not found"), "{text}");
}
