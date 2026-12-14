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
    let path = path.display().to_string();
    let path = path
        .strip_prefix(r"\\?\")
        .unwrap_or(&path)
        .replace('\\', "/");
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

/// A tree Git itself would never write: entries named `..`, so the listing climbs out of
/// `skills/` (`skills/foo/../../../PWNED`).
#[test]
fn a_git_source_whose_paths_climb_out_is_refused_before_anything_is_written() {
    let source = dir("git-climb");
    git(&source.0, &["init", "-q"]);
    let hash = |args: &[&str], input: &[u8]| {
        use std::io::Write;
        let mut child = Command::new("git")
            .args(args)
            .current_dir(&source.0)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(input).unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "{args:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_string()
    };
    let blob = hash(&["hash-object", "-w", "--stdin"], b"pwned\n");
    let raw = |hex: &str| {
        (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect::<Vec<u8>>()
    };
    let tree = |name: &str, mode: &str, object: &str| {
        let mut entry = format!("{mode} {name}\0").into_bytes();
        entry.extend(raw(object));
        hash(
            &["hash-object", "-t", "tree", "-w", "--literally", "--stdin"],
            &entry,
        )
    };
    let mut object = tree("PWNED", "100644", &blob);
    for _ in 0..3 {
        object = tree("..", "40000", &object);
    }
    let object = tree("foo", "40000", &object);
    let root = tree("skills", "40000", &object);
    let commit = git(&source.0, &["commit-tree", &root, "-m", "climb"]);
    git(&source.0, &["update-ref", "refs/heads/main", &commit]);
    git(&source.0, &["symbolic-ref", "HEAD", "refs/heads/main"]);

    let error = fetch(&url(&source.0), None).unwrap_err();
    assert!(
        error.contains("is not a plain path inside the baseline"),
        "{error}"
    );

    // Writing such content is refused too, whatever produced it.
    let project = dir("climb-project");
    let climbing: Content = vec![("skills/foo/../../../PWNED".into(), b"pwned\n".to_vec())];
    assert!(install(&project.0, &climbing, || Ok(())).is_err());
    assert!(place_skill(&project.0, ".agents/skills/foo", Some(&climbing)).is_err());
    assert!(place_skill(&project.0, ".agents/skills/../../x", None).is_err());
    assert!(place_skill(&project.0, "src", None).is_err());
    assert!(
        !project.0.join("PWNED").exists() && !project.0.parent().unwrap().join("PWNED").exists()
    );
}

#[test]
fn files_an_operating_system_drops_in_a_folder_are_not_content() {
    let project = dir("metadata");
    let content: Content = vec![("layer.json".into(), b"{}".to_vec())];
    install(&project.0, &content, || Ok(())).unwrap();
    fs::write(project.0.join(".craft/baseline/.DS_Store"), "x").unwrap();
    assert_eq!(kept(&project.0).unwrap().unwrap(), content);
}
