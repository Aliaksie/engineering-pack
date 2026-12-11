//! Replays `tests/fixtures/runtime/lookup-contracts.json`, captured from the JS use case.
use super::*;
use crate::{contracts::effective_settings, values::normalize_numbers};

const CORPUS: &str = include_str!("../../../tests/fixtures/runtime/lookup-contracts.json");

/// Intentional corrections over the captured JavaScript, by case ID; each now fails.
const CORRECTIONS: &[&str] = &[
    // An empty module name listed every module.
    "module-empty",
    // A module selector silently ignored the file, unless the file was private.
    "module-and-file",
    "module-and-private-file",
];

fn settings(project: &Value) -> Result<Value> {
    Ok(effective_settings(project, &json!({}), &json!({}))?["settings"].take())
}

fn run(request: &Value) -> Result<Value> {
    let options = &request["options"];
    let files: Vec<Value> = options.get("file").into_iter().cloned().collect();
    lookup(
        &settings(&request["project"])?,
        &files,
        options["module"].as_str(),
    )
}

#[test]
fn frozen_lookup_cases_replay_with_recorded_corrections() {
    let corpus: Value = serde_json::from_str(CORPUS).unwrap();
    let cases = corpus["cases"].as_array().unwrap();
    for case in cases {
        let id = case["id"].as_str().unwrap();
        let mut request = case["request"].clone();
        normalize_numbers(&mut request);
        let response = &case["response"];
        let expected_ok = response["ok"].as_bool().unwrap() && !CORRECTIONS.contains(&id);
        match (run(&request), expected_ok) {
            (Ok(result), true) => assert_eq!(
                serde_json::to_string(&result).unwrap(),
                serde_json::to_string(&response["result"]).unwrap(),
                "{id}"
            ),
            (Err(_), false) => {}
            (actual, _) => panic!("{id}: expected {response}, got {actual:?}"),
        }
    }
    assert_eq!(cases.len(), 42);
}

#[test]
fn every_file_selects_its_modules_and_private_files_are_skipped() {
    let settings = settings(&json!({"formatVersion": 1, "modules": [
        {"name": "root", "path": "."},
        {"name": "api", "path": "src/api"},
        {"name": "client", "path": "client"}
    ]}))
    .unwrap();
    let names = |files: &[&str]| {
        let files: Vec<Value> = files.iter().map(|file| json!(file)).collect();
        let result = lookup(&settings, &files, None).unwrap();
        let modules = result["modules"].as_array().unwrap().iter();
        (
            modules
                .map(|module| module["name"].as_str().unwrap().to_string())
                .collect::<Vec<_>>(),
            result["availability"].as_str().unwrap().to_string(),
        )
    };
    assert_eq!(
        names(&["client/a", "src/api/b", "client/c"]).0,
        ["client", "api"]
    );
    assert_eq!(
        names(&[".git/x", "src/api/b"]),
        (vec!["api".to_string()], DECLARED.to_string())
    );
    assert_eq!(
        names(&[".git/x", ".craft/state/y"]),
        (vec![], PRIVATE.to_string())
    );
    assert!(lookup(&settings, &[json!("ok"), json!("../no")], None).is_err());
}

#[test]
fn private_paths_match_whole_components() {
    for path in [
        ".git",
        "a/.git/b",
        ".craft/state",
        "x/.capabilities/state/y",
    ] {
        assert!(private_path(path), "{path}");
    }
    for path in [
        ".gitignore",
        "x.git/y",
        ".craft/project.json",
        ".craft/states",
        "state/.craft",
    ] {
        assert!(!private_path(path), "{path}");
    }
}

const ROUTES: &str = include_str!("../../../tests/fixtures/runtime/route-contracts.json");

fn run_route(request: &Value) -> Result<Value> {
    let options = &request["options"];
    let strings = |name: &str| -> Vec<String> {
        options[name]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|item| item.as_str().map(str::to_string))
            .collect()
    };
    let files: Vec<Value> = options["file"].as_array().cloned().unwrap_or_default();
    route(
        &settings(&request["project"])?,
        &Request {
            intent: options["intent"].as_str(),
            files: &files,
            risks: &strings("risk"),
            host: options["host"].as_str().unwrap_or("agents"),
            delegate: options["delegate"] == true,
            task: options["task"].as_str(),
            verification_mode: options["verificationMode"].as_str(),
            artifact: options["artifact"].as_str(),
            packages: None,
        },
    )
}

#[test]
fn frozen_route_cases_replay() {
    let corpus: Value = serde_json::from_str(ROUTES).unwrap();
    let cases = corpus["cases"].as_array().unwrap();
    let mut failures = Vec::new();
    for case in cases {
        let id = case["id"].as_str().unwrap();
        let mut request = case["request"].clone();
        normalize_numbers(&mut request);
        let response = &case["response"];
        match (run_route(&request), response["ok"].as_bool().unwrap()) {
            (Ok(result), true) if result == response["result"] => {
                assert_eq!(
                    serde_json::to_string(&result).unwrap(),
                    serde_json::to_string(&response["result"]).unwrap(),
                    "{id}: key order"
                );
            }
            (Err(_), false) => {}
            (actual, _) => failures.push(format!("{id}: got {actual:?}")),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert_eq!(cases.len(), 120);
}

#[test]
fn embedded_catalog_is_valid() {
    let catalog = catalog::catalog().unwrap();
    assert!(catalog::skills(catalog).contains(&"craft-engineering:foundations"));
}

#[test]
fn catalog_rejects_invalid_selectors_and_load_targets() {
    let original = catalog::catalog().unwrap();
    for (pointer, value) in [
        ("/formatVersion", json!(2)),
        ("/entries/0/id", json!("vendor:implement")),
        ("/entries/0/when", json!({})),
        ("/entries/0/when", json!({"framework": ["spring"]})),
        ("/entries/0/when/intents", json!(["invent"])),
        ("/entries/0/when/intents", json!(["implement", "implement"])),
        ("/entries/0/when", json!({"languages": ["java"]})),
        ("/entries/0/value/evidence", json!(" ")),
        (
            "/entries/0/references",
            json!(["craft-engineering:foundations/../../secret.md"]),
        ),
        ("/entries/0/skills", json!(["invalid"])),
        ("/layerExtensions/.tsx", json!("react")),
        ("/runtimeImplications/python", json!("missing")),
        ("/runtimeImplications/java", json!("missing")),
        ("/extensions/java", json!("java")),
        ("/entries/0/value/permission", json!("publish")),
        ("/entries/0/references", json!(["other:missing"])),
        (
            "/entries/0/fallbackSkills",
            json!({"unknown:primary": "craft-delivery:review-code"}),
        ),
    ] {
        let mut changed = original.clone();
        // Mappings need not already contain the test key.
        let (parent, key) = pointer.rsplit_once('/').unwrap();
        changed.pointer_mut(parent).unwrap()[key] = value;
        assert!(catalog::validate(&changed).is_err(), "{pointer}");
    }
    fn entry<'a>(catalog: &'a mut Value, id: &str) -> &'a mut Value {
        catalog["entries"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|entry| entry["id"] == id)
            .unwrap()
    }
    let mut duplicate = original.clone();
    let first = duplicate["entries"][0].clone();
    duplicate["entries"].as_array_mut().unwrap().push(first);
    let mut no_inputs = original.clone();
    no_inputs["entries"][0]["value"]
        .as_object_mut()
        .unwrap()
        .shift_remove("inputs");
    let mut story_runtime = original.clone();
    entry(&mut story_runtime, "runtime:jvm")["when"]["intents"] = json!(["story", "implement"]);
    let mut loads_nothing = original.clone();
    entry(&mut loads_nothing, "runtime:node")
        .as_object_mut()
        .unwrap()
        .shift_remove("contextOnly");
    for (name, changed) in [
        ("duplicate entry", duplicate),
        ("missing value field", no_inputs),
        ("runtime entry for a non-stack intent", story_runtime),
        ("entry without load targets", loads_nothing),
    ] {
        assert!(catalog::validate(&changed).is_err(), "{name}");
    }
    for scope in [".", "a", ".github/workflows", "automation/release.yml"] {
        let mut changed = original.clone();
        let entry = changed["entries"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|entry| entry["id"] == "practice:github-actions-path")
            .unwrap();
        entry["when"] = json!({"paths": [scope]});
        assert!(catalog::validate(&changed).is_ok(), "{scope}");
    }
    for scope in [
        "",
        "..",
        "./ci",
        "ci/../release",
        "ci/./release",
        "ci//release",
        "ci\\release",
        "ci/**",
        "ci\0file",
        "ci/",
        "/ci",
        "C:/ci",
        "ci/*.yml",
        "ci/[ab]",
        "ci/{a,b}",
        "ci?",
    ] {
        let mut changed = original.clone();
        let entry = changed["entries"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|entry| entry["id"] == "practice:github-actions-path")
            .unwrap();
        entry["when"] = json!({"paths": [scope]});
        assert!(catalog::validate(&changed).is_err(), "{scope}");
    }
}

#[test]
fn path_selectors_cannot_borrow_provider_evidence_from_another_module() {
    let settings = settings(&json!({"formatVersion": 1, "modules": [
        {"name": "ci", "path": ".github", "providers": []},
        {"name": "agent", "path": "agent", "providers": ["bedrock"]}]}))
    .unwrap();
    let files = vec![
        ".github/workflows/ci.yml".to_string(),
        "agent/main.py".to_string(),
    ];
    let modules = matching_modules(&settings, &files);
    let practices = |catalog: &Value| {
        let request = loading::Request {
            intent: "review",
            files: &files,
            modules: &modules,
            settings: &settings,
            risks: &[],
            verification_mode: None,
            artifact: None,
        };
        loading::plan(&request, catalog)["practices"].clone()
    };
    let id = json!("practice:github-actions-path");
    let mut catalog = catalog::catalog().unwrap().clone();
    assert!(practices(&catalog).as_array().unwrap().contains(&id));
    let entry = catalog["entries"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|entry| entry["id"] == id)
        .unwrap();
    entry["when"]["providers"] = json!(["bedrock"]);
    assert!(!practices(&catalog).as_array().unwrap().contains(&id));
}

#[test]
fn an_artifact_selects_its_workflow_in_place_of_the_intent_default() {
    let route = |intent: &str, artifact: Option<&str>| {
        run_route(
            &json!({"project": {"formatVersion": 1}, "options": {"intent": intent, "artifact": artifact}}),
        )
    };
    let lead = |result: Result<Value>| {
        let result = result.unwrap();
        (
            result["loading"]["workflow"].clone(),
            result["skills"].clone(),
        )
    };
    assert_eq!(
        lead(route("story", None)),
        (
            json!("workflow:story"),
            json!([
                "craft-stories:workflow-prepare-stories",
                "craft-stories:ground-spec"
            ])
        )
    );
    assert_eq!(
        lead(route("story", Some("spec-audit"))),
        (
            json!("workflow:story-audit"),
            json!(["craft-stories:audit-specs", "craft-stories:ground-spec"])
        )
    );
    assert_eq!(
        lead(route("plan", Some("adr"))),
        (
            json!("workflow:adr"),
            json!([
                "craft-delivery:write-adr",
                "craft-delivery:inspect-architecture"
            ])
        )
    );
    assert_eq!(route("plan", Some("adr")).unwrap()["artifact"], "adr");
    assert!(route("story", None).unwrap().get("artifact").is_none());
    assert_eq!(
        route("implement", Some("adr")).unwrap_err(),
        "artifact adr does not apply to intent implement"
    );
    assert_eq!(
        route("story", Some("essay")).unwrap_err(),
        "unknown artifact: essay"
    );
}

#[test]
fn a_workflow_may_select_only_by_intent_and_artifact() {
    let original = catalog::catalog().unwrap();
    let index = catalog::entries(original)
        .position(|entry| entry["id"] == "workflow:adr")
        .unwrap();
    for when in [
        json!({"intents": ["plan"], "artifacts": ["adr"], "risks": ["auth"]}),
        json!({"intents": ["plan"], "artifacts": ["essay"]}),
        json!({"artifacts": ["adr"]}),
    ] {
        let mut catalog = original.clone();
        catalog["entries"][index]["when"] = when.clone();
        assert!(catalog::validate(&catalog).is_err(), "{when}");
    }
}

#[test]
fn a_catalog_without_artifact_workflows_may_omit_artifacts() {
    let mut catalog = catalog::catalog().unwrap().clone();
    let entries = catalog["entries"].as_array_mut().unwrap();
    entries.retain(|entry| entry["when"].get("artifacts").is_none());
    catalog.as_object_mut().unwrap().remove("artifacts");
    assert_eq!(catalog::validate(&catalog), Ok(()));
}

#[test]
fn routes_and_their_hints_carry_the_standards_their_work_falls_under() {
    let project = json!({
        "formatVersion": 1,
        "modules": [{"name": "api", "path": "src/api", "layers": ["backend"]}],
        "standards": [
            {"id": "api-style", "file": "docs/api.md", "summary": "Error envelope", "scope": {"layers": ["backend"]}},
            {"id": "stories", "anchor": "connextra", "scope": {"paths": ["docs/stories"]}}
        ]
    });
    let route = |intent: &str, file: Option<&str>| {
        let mut options = json!({"intent": intent});
        if let Some(file) = file {
            options["file"] = json!([file]);
        }
        run_route(&json!({"project": project, "options": options})).unwrap()
    };
    let edit = route("implement", Some("src/api/handler.rs"));
    assert_eq!(edit["standards"][0]["id"], "api-style");
    assert_eq!(edit["standards"][0]["summary"], "Error envelope");
    let hint = crate::delivery::shown(&json!({"kind": "routing", "data": edit}));
    assert_eq!(
        hint["data"]["standards"], edit["standards"],
        "the model sees them"
    );

    let story = route("story", None);
    assert_eq!(story["standards"][0]["id"], "stories");
    assert_eq!(story["standards"][0]["level"], "check");

    let plain = run_route(&json!({"project": {"formatVersion": 1}, "options": {"intent": "implement", "file": ["src/a.rs"]}})).unwrap();
    assert!(
        plain.get("standards").is_none(),
        "no declarations, no field"
    );
}

#[test]
fn a_step_travels_with_the_guidance_it_comes_from() {
    let project = settings(&json!({"formatVersion": 1})).unwrap();
    let request = |packages: Option<&[String]>| {
        route(
            &project,
            &Request {
                intent: Some("investigate"),
                files: &[],
                risks: &["debugging".to_string()],
                host: "claude",
                delegate: false,
                task: None,
                verification_mode: None,
                artifact: None,
                packages,
            },
        )
        .unwrap()
    };
    let debugging = "craft-engineering:testing-engineering/references/systematic-debugging.md";
    let installed = request(None);
    assert_eq!(installed["steps"][0]["id"], "practice:debugging");
    assert_eq!(installed["steps"][0]["reference"], debugging);
    // Without the package that holds its reference, the step is not offered.
    let delivery = ["craft-delivery".to_string()];
    let missing = request(Some(&delivery));
    assert!(missing.get("steps").is_none(), "{missing}");
    // An intent with no risk named carries no practice step.
    let plain =
        run_route(&json!({"project": {"formatVersion": 1}, "options": {"intent": "investigate"}}))
            .unwrap();
    assert!(plain.get("steps").is_none());
}

#[test]
fn a_catalog_step_is_one_bounded_line_from_guidance_it_names() {
    let original = catalog::catalog().unwrap();
    let index = catalog::entries(original)
        .position(|entry| entry["id"] == "practice:debugging")
        .unwrap();
    for step in [
        json!(""),
        json!(7),
        json!("two\nlines"),
        json!("x".repeat(catalog::STEP_BYTES + 1)),
    ] {
        let mut catalog = original.clone();
        catalog["entries"][index]["step"] = step.clone();
        assert!(catalog::validate(&catalog).is_err(), "{step}");
    }
    let mut catalog = original.clone();
    let entry = &mut catalog["entries"][index];
    entry["references"] = json!([]);
    entry["contextOnly"] = json!(true);
    assert!(
        catalog::validate(&catalog).is_err(),
        "a step needs the guidance it comes from"
    );
}
