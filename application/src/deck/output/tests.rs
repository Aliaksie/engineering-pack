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
    let notes = recover(&folder, &build, &files).unwrap();
    let kept = format!("{STATE}.edited-{token}");
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].contains(&kept), "{notes:?}");
    assert_eq!(fs::read(build.join(&kept)).unwrap(), b"user edit");
    assert_eq!(fs::read(build.join(files[0])).unwrap(), b"original");
    assert_eq!(fs::read(build.join(STATE)).unwrap(), b"original");
    assert!(!build.join("preview.html").exists());
    assert_eq!(fs::read(build.join("my notes")).unwrap(), b"mine");
    assert!(!folder.join(JOURNAL).exists());
    assert!(!stage.exists());
    fs::remove_dir_all(folder).unwrap();
}

fn folder(label: &str) -> std::path::PathBuf {
    let token = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let folder = std::env::temp_dir().join(format!("deck-{label}-{token}"));
    fs::create_dir_all(&folder).unwrap();
    folder
}

#[test]
fn an_unreadable_journal_names_the_way_out() {
    let folder = folder("journal");
    fs::create_dir(folder.join("build")).unwrap();
    fs::write(folder.join(JOURNAL), b"not json").unwrap();
    let error = publish(&folder, "pilot", b"pptx", b"html", &Digests::new())
        .err()
        .unwrap()
        .to_string();
    assert!(
        error.contains(JOURNAL) && error.contains("delete"),
        "{error}"
    );
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn publishing_sweeps_stale_stages_and_shares_outputs() {
    let folder = folder("sweep");
    let files = ["pilot.pptx", "preview.html", STATE];
    let stale = folder.join(".build-1");
    fs::create_dir_all(stale.join("previous")).unwrap();
    fs::write(stale.join("pilot.pptx"), b"old").unwrap();
    let foreign = folder.join(".build-2");
    fs::create_dir(&foreign).unwrap();
    fs::write(foreign.join("mine.txt"), b"mine").unwrap();
    for round in 0..2 {
        let published = publish(&folder, "pilot", b"pptx", b"html", &Digests::new()).unwrap();
        assert!(published.notes.is_empty(), "round {round}");
    }
    assert!(!stale.exists());
    assert_eq!(fs::read(foreign.join("mine.txt")).unwrap(), b"mine");
    assert_eq!(
        fs::read(folder.join("build").join(files[0])).unwrap(),
        b"pptx"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |name: &str| {
            fs::metadata(folder.join("build").join(name))
                .unwrap()
                .permissions()
                .mode()
        };
        // Shared outputs get the permissions of any new file; the digest state stays private.
        fs::write(folder.join("build/reference"), b"").unwrap();
        assert_eq!(mode(files[0]), mode("reference"));
        assert_eq!(mode(files[1]), mode("reference"));
        assert_eq!(mode(STATE) & 0o077, 0);
        fs::remove_file(folder.join("build/reference")).unwrap();
    }
    let leftovers: Vec<_> = fs::read_dir(&folder)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with(".build-") && n != ".build-2")
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn link_or_copy_writes_the_target() {
    let folder = folder("link");
    fs::write(folder.join("source"), b"bytes").unwrap();
    link_or_copy(&folder.join("source"), &folder.join("target")).unwrap();
    assert_eq!(fs::read(folder.join("target")).unwrap(), b"bytes");
    fs::remove_dir_all(folder).unwrap();
}
