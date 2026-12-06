mod support;

use craft_application::cli;
use std::fs;
use support::Repo;

#[test]
fn contributor_deck_rebuilds_after_a_source_revision() {
    let repo = Repo::bare("presentation-review");
    let folder = ".craft/decks/runtime-ownership";
    repo.write(
        &format!("{folder}/deck.json"),
        include_str!("../../.craft/decks/runtime-ownership/deck.json"),
    );
    repo.write(
        &format!("{folder}/assets/toolchains.csv"),
        include_str!("../../.craft/decks/runtime-ownership/assets/toolchains.csv"),
    );
    repo.write(
        &format!("{folder}/diagrams/runtime.json"),
        include_str!("../../.craft/decks/runtime-ownership/diagrams/runtime.json"),
    );
    let data = format!("{folder}/assets/targets.csv");
    repo.write(
        &data,
        include_str!("../../.craft/decks/runtime-ownership/assets/targets.csv"),
    );
    let build = || {
        cli::run(&["deck", "build", "runtime-ownership", "--root", repo.path()].map(String::from))
    };
    let first = build();
    assert_eq!(first.exit_code, 0, "{}", first.stderr);
    let pptx = repo.root.join(folder).join("build/runtime-ownership.pptx");
    let before = fs::read(&pptx).unwrap();
    assert!(before.starts_with(b"PK"));
    repo.write(
        &data,
        "Platform,Release targets\nLinux,1\nmacOS,1\nWindows,1\n",
    );
    let revised = build();
    assert_eq!(revised.exit_code, 0, "{}", revised.stderr);
    assert!(
        revised.stdout.contains(
            "Data changed on slides distribution. Slides that declare a dependency on them: review."
        ),
        "{}",
        revised.stdout
    );
    assert!(!revised.stdout.contains("Warning"), "{}", revised.stdout);
    assert_ne!(before, fs::read(&pptx).unwrap());
    assert!(repo.root.join(folder).join("build/preview.html").is_file());
}

#[test]
fn shared_theme_applies_to_decks_without_an_override() {
    let repo = Repo::bare("presentation-theme");
    let build = || cli::run(&["deck", "build", "demo", "--root", repo.path()].map(String::from));
    let path = ".craft/decks/demo/deck.json";
    let mut deck = serde_json::json!({"version":1,"title":"Review","audience":"Team","purpose":"Decide","slides":[{"id":"one","layout":"title","title":"Review"}]});
    repo.write(path, &deck.to_string());
    repo.write(".craft/decks/theme.json", r##"{"accent":"#deadbe"}"##);
    let first = build();
    assert_eq!(first.exit_code, 0, "{}", first.stderr);
    let html = fs::read_to_string(repo.root.join(".craft/decks/demo/build/preview.html")).unwrap();
    assert!(html.to_lowercase().contains("deadbe"));
    repo.write(".craft/decks/theme.json", "{}");
    assert_ne!(build().exit_code, 0);
    deck["theme"] = serde_json::json!("125377");
    repo.write(path, &deck.to_string());
    assert_eq!(build().exit_code, 0);
}
