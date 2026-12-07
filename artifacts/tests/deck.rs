use craft_artifacts::run;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

/// A project directory for one test, removed when the test ends.
struct Repo {
    root: PathBuf,
}

impl Drop for Repo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

impl Repo {
    fn bare(prefix: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "craft-artifacts-{prefix}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self { root: dir }
    }

    fn path(&self) -> &str {
        self.root.to_str().unwrap()
    }

    fn write(&self, file: &str, text: &str) {
        let path = self.root.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
}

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
    let build =
        || run(&["deck", "build", "runtime-ownership", "--root", repo.path()].map(String::from));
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
    let build = || run(&["deck", "build", "demo", "--root", repo.path()].map(String::from));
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

#[test]
fn the_command_line_reports_its_version_and_refuses_unknown_shapes() {
    let call = |args: &[&str]| run(&args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>());
    let version = call(&["version", "--json"]);
    assert_eq!(version.exit_code, 0);
    let value: serde_json::Value = serde_json::from_str(&version.stdout).unwrap();
    assert_eq!(value["version"], env!("CARGO_PKG_VERSION"));
    for refused in [
        &["deck"][..],
        &["deck", "render", "demo"],
        &["deck", "build", "--root", "x"],
        &["deck", "build", "demo", "--root"],
        &["deck", "build", "demo", "--unknown"],
        &["hook"],
    ] {
        let outcome = call(refused);
        assert_eq!(outcome.exit_code, 2, "{refused:?}");
        assert!(outcome.stderr.starts_with("usage:"), "{refused:?}");
    }
    let repo = Repo::bare("missing-deck");
    let missing = call(&["deck", "build", "absent", "--root", repo.path()]);
    assert_eq!(missing.exit_code, 1);
    assert!(missing.stderr.contains(".craft"), "{}", missing.stderr);
}
