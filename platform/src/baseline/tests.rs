use super::*;
use std::process::Command;

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn dir(name: &str) -> Dir {
    let path =
        std::env::temp_dir().join(format!("craft-baseline-test-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    Dir(path.canonicalize().unwrap())
}

fn write(root: &Path, files: &[(&str, &str)]) {
    for (path, text) in files {
        let file = root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
}

fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

/// A `file://` URL Git accepts on every platform: `file:///C:/…` on Windows.
fn url(path: &Path) -> String {
    let path = path.display().to_string().replace('\\', "/");
    match path.starts_with('/') {
        true => format!("file://{path}"),
        false => format!("file:///{path}"),
    }
}

const SOURCE: &[(&str, &str)] = &[
    ("layer.json", "{}"),
    ("skills/review/SKILL.md", "---\nname: review\n---\n"),
    ("skills/review/scripts/run.sh", "echo hi\n"),
    ("README.md", "not adopted"),
    ("docs/guide.md", "not adopted"),
];

fn paths(content: &Content) -> Vec<&str> {
    content.iter().map(|(path, _)| path.as_str()).collect()
}

#[test]
fn a_source_folder_offers_its_settings_and_skills_only() {
    let source = dir("folder");
    write(&source.0, SOURCE);
    let content = folder(&source.0).unwrap();
    assert_eq!(
        paths(&content),
        [
            "layer.json",
            "skills/review/SKILL.md",
            "skills/review/scripts/run.sh"
        ]
    );
    assert!(folder(&source.0.join("missing")).is_err());
}

#[cfg(unix)]
#[test]
fn a_link_in_a_source_folder_is_refused() {
    let source = dir("link");
    write(&source.0, SOURCE);
    std::os::unix::fs::symlink("/etc/hosts", source.0.join("skills/review/hosts")).unwrap();
    let error = folder(&source.0).unwrap_err();
    assert!(
        error.contains("skills/review/hosts may not be a symlink"),
        "{error}"
    );
}

#[test]
fn a_git_source_is_read_at_one_commit_without_a_checkout() {
    let source = dir("git");
    git(&source.0, &["init", "-q"]);
    write(&source.0, SOURCE);
    git(&source.0, &["add", "."]);
    git(&source.0, &["commit", "-qm", "first"]);
    let first = git(&source.0, &["rev-parse", "HEAD"]);
    write(&source.0, &[("layer.json", r#"{"routing": {}}"#)]);
    git(&source.0, &["commit", "-qam", "second"]);
    let second = git(&source.0, &["rev-parse", "HEAD"]);
    let url = url(&source.0);

    let (commit, content) = fetch(&url, None).unwrap();
    assert_eq!(commit, second);
    assert_eq!(
        paths(&content),
        [
            "layer.json",
            "skills/review/SKILL.md",
            "skills/review/scripts/run.sh"
        ]
    );
    assert_eq!(content[0].1, br#"{"routing": {}}"#);
    // A pinned commit gives that commit's content back.
    let (commit, content) = fetch(&url, Some(&first)).unwrap();
    assert_eq!(commit, first);
    assert_eq!(content[0].1, b"{}");

    let error = fetch(&url, Some("no-such-branch")).unwrap_err();
    assert!(
        error.starts_with("cannot fetch no-such-branch from "),
        "{error}"
    );
    let error = fetch(&format!("{url}/missing"), None).unwrap_err();
    assert!(error.starts_with("cannot fetch HEAD from "), "{error}");
}

#[cfg(unix)]
#[test]
fn a_link_or_a_submodule_in_a_git_source_is_refused() {
    let source = dir("git-link");
    git(&source.0, &["init", "-q"]);
    write(&source.0, SOURCE);
    std::os::unix::fs::symlink("/etc/hosts", source.0.join("skills/review/hosts")).unwrap();
    git(&source.0, &["add", "."]);
    git(&source.0, &["commit", "-qm", "link"]);
    let error = fetch(&url(&source.0), None).unwrap_err();
    assert!(
        error.contains("skills/review/hosts may not be a symlink"),
        "{error}"
    );
}

#[test]
fn a_pin_that_cannot_be_written_puts_the_old_content_back() {
    let project = dir("install");
    let old: Content = vec![("layer.json".into(), b"{}".to_vec())];
    install(&project.0, &old, || Ok(())).unwrap();
    assert_eq!(kept(&project.0).unwrap().unwrap(), old);

    let new: Content = vec![
        ("layer.json".into(), br#"{"routing": {}}"#.to_vec()),
        ("skills/x/SKILL.md".into(), b"x".to_vec()),
    ];
    let error = install(&project.0, &new, || Err("disk full".into())).unwrap_err();
    assert_eq!(error, "disk full");
    assert_eq!(kept(&project.0).unwrap().unwrap(), old);
    // Nothing staged or set aside is left behind.
    let names: Vec<String> = fs::read_dir(project.0.join(".craft"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["baseline"]);

    install(&project.0, &new, || Ok(())).unwrap();
    assert_eq!(kept(&project.0).unwrap().unwrap(), new);
    assert!(uninstall(&project.0, || Err("read-only".into())).is_err());
    assert!(kept(&project.0).unwrap().is_some());
    uninstall(&project.0, || Ok(())).unwrap();
    assert!(kept(&project.0).unwrap().is_none());
}
