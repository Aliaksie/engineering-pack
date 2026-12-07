use craft_platform::scratch;
use std::{
    collections::BTreeMap,
    fs, io,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

type Digests = BTreeMap<String, Option<String>>;
const STATE: &str = "csv-digests.json";
const JOURNAL: &str = ".craft-deck-publish-v1";
const MANIFEST: &str = "transaction.json";

/// What publishing changed and anything the author should know about recovery.
pub(super) struct Published {
    /// Slides whose data differs from the previous build.
    pub changed: Vec<String>,
    pub notes: Vec<String>,
}

/// An interrupted build Craft cannot undo by itself, with the manual way out.
fn stuck(folder: &Path, reason: &str) -> io::Error {
    io::Error::other(format!(
        "{reason}. Check {}, then delete {} and any .build-* folder beside it to build again",
        folder.join("build").display(),
        folder.join(JOURNAL).display()
    ))
}

/// A generated file the author shares, created with the default permissions.
fn deliverable(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write;
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?
        .write_all(bytes)
}

/// Link `target` to `source`, or copy it where the file system has no hard links. A copy
/// goes through a temporary name so `target` never appears half written.
fn link_or_copy(source: &Path, target: &Path) -> io::Result<()> {
    if fs::hard_link(source, target).is_ok() {
        return Ok(());
    }
    let mut partial = target.as_os_str().to_owned();
    partial.push(".partial");
    let partial = Path::new(&partial);
    fs::copy(source, partial)?;
    fs::rename(partial, target)
}

/// Remove stage folders a killed build left before its journal existed.
fn sweep(folder: &Path, files: &[&str]) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let stale = entry.file_name().to_string_lossy().starts_with(".build-")
            && entry.file_type().is_ok_and(|kind| kind.is_dir());
        if stale {
            // Leaves a folder that holds anything Craft did not write.
            let _ = cleanup(&entry.path(), files);
        }
    }
}

fn regular(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => Ok(true),
        Ok(_) => Err(io::Error::other(format!(
            "unsafe build file {}",
            path.display()
        ))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

fn digest(path: &Path) -> io::Result<Option<String>> {
    if !regular(path)? {
        return Ok(None);
    }
    Ok(Some(craft_engine::hash(&fs::read(path)?)))
}

// Staging contains only these generated names. Unexpected files keep the directory intact.
fn cleanup(stage: &Path, files: &[&str]) -> io::Result<()> {
    for name in files.iter().copied().chain([MANIFEST]) {
        let path = stage.join(name);
        if regular(&path)? {
            fs::remove_file(path)?;
        }
    }
    let previous = stage.join("previous");
    if scratch::directory(&previous, false)? {
        for name in files {
            let path = previous.join(name);
            if regular(&path)? {
                fs::remove_file(path)?;
            }
        }
        fs::remove_dir(previous)?;
    }
    fs::remove_dir(stage)
}

type Fingerprints = Vec<(Option<String>, String)>;

/// Undo a publish that stopped after its journal was written. A file the author changed since
/// then is kept beside the restored output instead of being replaced; returns a note for each.
fn recover(folder: &Path, build: &Path, files: &[&str]) -> io::Result<Vec<String>> {
    let journal = folder.join(JOURNAL);
    if !regular(&journal)? {
        return Ok(Vec::new());
    }
    let manifest = fs::read(&journal)?;
    let Ok((version, token, presentation, prints)) =
        serde_json::from_slice::<(u8, u128, String, Fingerprints)>(&manifest)
    else {
        return Err(stuck(folder, "unreadable deck publish journal"));
    };
    if version != 1 || presentation != files[0] || prints.len() != files.len() {
        return Err(stuck(folder, "unrecognized deck publish journal"));
    }
    let stage = folder.join(format!(".build-{token}"));
    let backups = stage.join("previous");
    if !scratch::directory(build, false)?
        || !scratch::directory(&stage, false)?
        || !scratch::directory(&backups, false)?
        || !regular(&stage.join(MANIFEST))?
        || fs::read(stage.join(MANIFEST))? != manifest
    {
        return Err(stuck(folder, "incomplete deck publish journal"));
    }
    for (name, (old, _)) in files.iter().zip(&prints) {
        if old.is_some() && digest(&backups.join(name))? != *old {
            return Err(stuck(folder, &format!("the backup of {name} changed")));
        }
    }
    let mut notes = Vec::new();
    for (name, (old, new)) in files.iter().zip(prints) {
        let target = build.join(name);
        let current = digest(&target)?;
        if current == old {
            continue;
        }
        if current.is_some() && current.as_ref() != Some(&new) {
            let kept = format!("{name}.edited-{token}");
            fs::rename(&target, build.join(&kept))?;
            notes.push(format!(
                "an interrupted build was undone; your edited build/{name} is kept as build/{kept}"
            ));
        }
        if old.is_some() {
            fs::rename(backups.join(name), target)?;
        } else if current.as_ref() == Some(&new) {
            fs::remove_file(target)?;
        }
    }
    fs::remove_file(journal)?;
    cleanup(&stage, files)?;
    Ok(notes)
}

pub(super) fn publish(
    folder: &Path,
    name: &str,
    pptx: &[u8],
    preview: &[u8],
    digests: &Digests,
) -> io::Result<Published> {
    let build = folder.join("build");
    let _lock = scratch::lock(&build)?
        .ok_or_else(|| io::Error::other("another build holds the deck lock"))?;
    let pptx_name = format!("{name}.pptx");
    let files = [pptx_name.as_str(), "preview.html", STATE];
    let mut notes = recover(folder, &build, &files)?;
    sweep(folder, &files);
    let existing = scratch::directory(&build, false)?;
    let token = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_nanos();
    let stage = folder.join(format!(".build-{token}"));
    fs::create_dir(&stage)?;
    let journal = folder.join(JOURNAL);
    let mut armed = false;
    let result = (|| -> io::Result<Vec<String>> {
        let state = serde_json::to_vec(digests)?;
        let contents = [pptx, preview, state.as_slice()];
        deliverable(&stage.join(files[0]), pptx)?;
        deliverable(&stage.join(files[1]), preview)?;
        scratch::create(&stage.join(STATE), &state)?;
        if !existing {
            fs::rename(&stage, &build)?;
            return Ok(Vec::new());
        }
        let backups = stage.join("previous");
        fs::create_dir(&backups)?;
        let mut prints = Fingerprints::new();
        for (name, bytes) in files.iter().zip(contents) {
            let target = build.join(name);
            let old = digest(&target)?;
            if old.is_some() {
                link_or_copy(&target, &backups.join(name))?;
            }
            prints.push((old, craft_engine::hash(bytes)));
        }
        let previous: Digests = if regular(&backups.join(STATE))? {
            serde_json::from_slice(&fs::read(backups.join(STATE))?)?
        } else {
            BTreeMap::new()
        };
        let changed = digests
            .iter()
            .filter(|(id, digest)| previous.get(*id).is_some_and(|old| old != *digest))
            .map(|(id, _)| id.clone())
            .collect();
        let marker = stage.join(MANIFEST);
        scratch::create(
            &marker,
            &serde_json::to_vec(&(1, token, &pptx_name, prints))?,
        )?;
        link_or_copy(&marker, &journal)?;
        armed = true;
        for name in files {
            fs::rename(stage.join(name), build.join(name))?;
        }
        fs::remove_file(&journal)?;
        armed = false;
        Ok(changed)
    })();
    if armed {
        notes.extend(recover(folder, &build, &files)?);
    } else if scratch::directory(&stage, false)? {
        cleanup(&stage, &files)?;
    }
    Ok(Published {
        changed: result?,
        notes,
    })
}

#[cfg(test)]
mod tests;
