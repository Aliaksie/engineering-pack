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

fn recover(folder: &Path, build: &Path, files: &[&str]) -> io::Result<()> {
    let journal = folder.join(JOURNAL);
    if !regular(&journal)? {
        return Ok(());
    }
    let manifest = fs::read(&journal)?;
    let (version, token, presentation, prints): (u8, u128, String, Fingerprints) =
        serde_json::from_slice(&manifest)?;
    if version != 1 || presentation != files[0] || prints.len() != files.len() {
        return Err(io::Error::other("unrecognized deck publish journal"));
    }
    let stage = folder.join(format!(".build-{token}"));
    let backups = stage.join("previous");
    if !scratch::directory(build, false)?
        || !scratch::directory(&stage, false)?
        || !scratch::directory(&backups, false)?
        || !regular(&stage.join(MANIFEST))?
        || fs::read(stage.join(MANIFEST))? != manifest
    {
        return Err(io::Error::other("incomplete deck publish journal"));
    }
    for (name, (old, new)) in files.iter().zip(prints) {
        let target = build.join(name);
        let current = digest(&target)?;
        if current == old {
            continue;
        }
        if current.as_ref() != Some(&new) {
            return Err(io::Error::other(format!(
                "output changed since interrupted publish: {name}"
            )));
        }
        if old.is_some() {
            let backup = backups.join(name);
            if digest(&backup)? != old {
                return Err(io::Error::other("deck backup changed"));
            }
            fs::rename(backup, target)?;
        } else {
            fs::remove_file(target)?;
        }
    }
    fs::remove_file(journal)?;
    cleanup(&stage, files)
}

pub(super) fn publish(
    folder: &Path,
    name: &str,
    pptx: &[u8],
    preview: &[u8],
    digests: &Digests,
) -> io::Result<Vec<String>> {
    let build = folder.join("build");
    let _lock = scratch::lock(&build)?
        .ok_or_else(|| io::Error::other("another build holds the deck lock"))?;
    let pptx_name = format!("{name}.pptx");
    let files = [pptx_name.as_str(), "preview.html", STATE];
    recover(folder, &build, &files)?;
    let existing = scratch::directory(&build, false)?;
    let token = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_nanos();
    let stage = folder.join(format!(".build-{token}"));
    fs::create_dir(&stage)?;
    let journal = folder.join(JOURNAL);
    let mut armed = false;
    let result = (|| {
        let state = serde_json::to_vec(digests)?;
        let contents = [pptx, preview, state.as_slice()];
        for (name, bytes) in files.iter().zip(contents) {
            scratch::create(&stage.join(name), bytes)?;
        }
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
                fs::hard_link(target, backups.join(name))?;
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
        fs::hard_link(marker, &journal)?;
        armed = true;
        for name in files {
            fs::rename(stage.join(name), build.join(name))?;
        }
        fs::remove_file(&journal)?;
        armed = false;
        Ok(changed)
    })();
    if armed {
        recover(folder, &build, &files)?;
    } else if scratch::directory(&stage, false)? {
        cleanup(&stage, &files)?;
    }
    result
}

#[cfg(test)]
mod tests;
