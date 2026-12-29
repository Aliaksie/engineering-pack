//! An installed package's files against the digests its build recorded in `support/files.json`.
use super::{PLUGIN_ENTRIES, json_file};
use crate::files;
use serde_json::{Value, json};
use std::{collections::BTreeSet, fs, io::ErrorKind, path::Path};

const RECORD: &str = "support/files.json";
/// How large a packaged file is read; a larger one is not what the build recorded.
const FILE_BYTES: usize = 16 * 1024 * 1024;
/// Native bundles, whose executable `runtime.json` covers.
const NATIVE: [&str; 2] = ["support/native-bin", "support/artifacts-bin"];

/// A file a desktop or an interpreter leaves beside a package's own.
fn leftover(name: &str) -> bool {
    matches!(
        name,
        ".DS_Store" | "Thumbs.db" | "desktop.ini" | "__pycache__"
    ) || name.ends_with(".pyc")
}

/// Whether `bytes` are the recorded content, as built or as a Git checkout with CRLF line
/// endings writes it.
fn recorded(bytes: &[u8], digest: &str) -> bool {
    if craft_engine::hash(bytes) == digest {
        return true;
    }
    let mut unix = Vec::with_capacity(bytes.len());
    for (index, byte) in bytes.iter().enumerate() {
        if *byte != b'\r' || bytes.get(index + 1) != Some(&b'\n') {
            unix.push(*byte);
        }
    }
    unix.len() != bytes.len() && craft_engine::hash(&unix) == digest
}

/// `{status, changed, missing, extra, unreadable}` for the package at `root`: `compared` with
/// the four lists of paths, `not-recorded` when its build recorded no digests, or `unreadable`
/// when the record cannot be used. What a host keeps in dot entries of the package's top
/// folder is its own.
pub fn package_files(root: &Path) -> Value {
    let digests = match json_file(&root.join(RECORD)) {
        Ok(None) => return json!({"status": "not-recorded"}),
        Ok(Some(record)) => record["files"].as_object().cloned(),
        Err(_) => None,
    };
    let Some(digests) = digests.filter(|digests| {
        !digests.is_empty()
            && digests
                .iter()
                .all(|(path, digest)| craft_engine::valid_path(path) && digest.is_string())
    }) else {
        return json!({"status": "unreadable"});
    };
    let (mut changed, mut missing, mut unreadable) = (Vec::new(), Vec::new(), Vec::new());
    for (path, digest) in &digests {
        match files::read_bounded(&root.join(path), FILE_BYTES) {
            Ok(bytes) if recorded(&bytes, digest.as_str().unwrap_or_default()) => {}
            Err(files::ReadError::Io(error))
                if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) =>
            {
                missing.push(path.clone());
            }
            Err(files::ReadError::Io(_)) => unreadable.push(path.clone()),
            // Other content, or no longer a regular file of a size a package ships.
            _ => changed.push(path.clone()),
        }
    }
    let top: BTreeSet<&str> = digests
        .keys()
        .filter_map(|path| path.split('/').next())
        .collect();
    let mut extra = Vec::new();
    let (mut folders, mut entries) = (vec![String::new()], 0_usize);
    while let Some(folder) = folders.pop() {
        let Ok(found) = fs::read_dir(root.join(&folder)) else {
            unreadable.push(folder);
            continue;
        };
        for entry in found.flatten() {
            entries += 1;
            if entries > PLUGIN_ENTRIES {
                return json!({"status": "too-many-files"});
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            let hosts_own =
                folder.is_empty() && name.starts_with('.') && !top.contains(name.as_str());
            if leftover(&name) || hosts_own {
                continue;
            }
            let path = if folder.is_empty() {
                name
            } else {
                format!("{folder}/{name}")
            };
            if NATIVE.contains(&path.as_str()) || path == RECORD {
                continue;
            }
            // A link is named itself, never followed.
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                folders.push(path);
            } else if !digests.contains_key(&path) {
                extra.push(path);
            }
        }
    }
    extra.sort();
    unreadable.sort();
    json!({"status": "compared", "changed": changed, "missing": missing, "extra": extra,
        "unreadable": unreadable})
}

#[cfg(test)]
mod tests;
