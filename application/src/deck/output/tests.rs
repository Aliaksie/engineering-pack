use super::*;

#[test]
fn interrupted_replacement_restores_last_build_and_preserves_user_files() {
    let token = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let folder = std::env::temp_dir().join(format!("deck-recovery-{token}"));
    let build = folder.join("build");
    let stage = folder.join(format!(".build-{token}"));
    let backups = stage.join("previous");
    fs::create_dir_all(&backups).unwrap();
    fs::create_dir(&build).unwrap();
    let files = ["pilot.pptx", "preview.html", STATE];
    let prints: Fingerprints = files
        .iter()
        .map(|name| {
            let old = (*name != "preview.html").then(|| {
                fs::write(backups.join(name), b"original").unwrap();
                craft_engine::hash(b"original")
            });
            fs::write(build.join(name), b"replacement").unwrap();
            (old, craft_engine::hash(b"replacement"))
        })
        .collect();
    fs::write(build.join("my notes"), b"mine").unwrap();
    fs::write(
        stage.join(MANIFEST),
        serde_json::to_vec(&(1, token, files[0], prints)).unwrap(),
    )
    .unwrap();
    fs::hard_link(stage.join(MANIFEST), folder.join(JOURNAL)).unwrap();
    fs::write(build.join(STATE), b"user edit").unwrap();
    assert!(recover(&folder, &build, &files).is_err());
    assert_eq!(fs::read(build.join(STATE)).unwrap(), b"user edit");
    assert!(folder.join(JOURNAL).exists());
    fs::write(build.join(STATE), b"replacement").unwrap();
    recover(&folder, &build, &files).unwrap();
    assert_eq!(fs::read(build.join(files[0])).unwrap(), b"original");
    assert_eq!(fs::read(build.join(STATE)).unwrap(), b"original");
    assert!(!build.join("preview.html").exists());
    assert_eq!(fs::read(build.join("my notes")).unwrap(), b"mine");
    assert!(!folder.join(JOURNAL).exists());
    fs::remove_dir_all(folder).unwrap();
}
