//! Specification documents a repository keeps, read for import: bounded UTF-8 regular files
//! under the root, reached without following a symlink. Nothing is written.
use crate::search::{SearchError, open_source, safe_file};
use craft_engine::{contracts, routing};
use serde_json::json;
use std::{fs, io::Read, path::Path};

/// The largest document read.
pub const DOCUMENT_BYTES: usize = 256 * 1024;
/// The most documents one directory yields.
pub const DOCUMENTS: usize = 64;
const DEPTH: usize = 8;
const SKIP: &[&str] = &[".git", "node_modules", "dist", "target", ".craft"];

fn checked(name: &str) -> Result<String, SearchError> {
    let name = contracts::relative_file(&json!(name.trim_end_matches('/')))?;
    if routing::private_path(&name) {
        return Err(format!("{name} is not a specification Craft reads").into());
    }
    Ok(name)
}

/// What a root-relative path is: a regular file, a directory or absent. A symlink on the way
/// is refused.
pub enum Kind {
    File,
    Directory,
    Missing,
}

pub fn kind(root: &Path, name: &str) -> Result<Kind, SearchError> {
    let name = checked(name)?;
    let path = match safe_file(root, &name) {
        Ok(Some(path)) => path,
        Ok(None) => return Err(format!("{name} is reached through a symlink").into()),
        Err(SearchError::Io(error))
            if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) =>
        {
            return Ok(Kind::Missing);
        }
        Err(error) => return Err(error),
    };
    let meta = fs::symlink_metadata(path)?;
    Ok(if meta.is_dir() {
        Kind::Directory
    } else if meta.is_file() {
        Kind::File
    } else {
        Kind::Missing
    })
}

/// The text of a root-relative document, `None` when it does not exist.
pub fn read(root: &Path, name: &str) -> Result<Option<String>, SearchError> {
    let name = checked(name)?;
    let path = match safe_file(root, &name) {
        Ok(Some(path)) => path,
        Ok(None) => return Err(format!("{name} is reached through a symlink").into()),
        Err(SearchError::Io(error))
            if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) =>
        {
            return Ok(None);
        }
        Err(error) => return Err(error),
    };
    let file = open_source(&path)?;
    if file.metadata()?.len() > DOCUMENT_BYTES as u64 {
        return Err(format!("{name} is larger than {DOCUMENT_BYTES} bytes").into());
    }
    let mut bytes = Vec::new();
    file.take(DOCUMENT_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > DOCUMENT_BYTES {
        return Err(format!("{name} is larger than {DOCUMENT_BYTES} bytes").into());
    }
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|_| format!("{name} is not UTF-8 text").into())
}

/// Whether `a` and `b` name one file, however each is spelled: the same device and inode on
/// Unix (case, links), the same canonical path ignoring case elsewhere. `false` when either is
/// missing.
pub fn same_file(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        match (fs::metadata(a), fs::metadata(b)) {
            (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
            _ => false,
        }
    }
    #[cfg(not(unix))]
    {
        match (fs::canonicalize(a), fs::canonicalize(b)) {
            (Ok(a), Ok(b)) => a
                .to_string_lossy()
                .eq_ignore_ascii_case(&b.to_string_lossy()),
            _ => false,
        }
    }
}

/// The documents under a root-relative directory that `wanted` accepts by relative path, in
/// path order. Symlinks and generated or state folders are skipped; past [`DOCUMENTS`] fails.
pub fn documents(
    root: &Path,
    directory: &str,
    wanted: &dyn Fn(&str) -> bool,
) -> Result<Vec<String>, SearchError> {
    let directory = checked(directory)?;
    let mut found = Vec::new();
    let mut pending = vec![(directory, 0)];
    while let Some((folder, depth)) = pending.pop() {
        let Some(path) = safe_file(root, &folder)? else {
            continue;
        };
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let kind = entry.file_type()?;
            let relative = format!("{folder}/{name}");
            if kind.is_dir() && depth < DEPTH && !SKIP.contains(&name.as_str()) {
                pending.push((relative, depth + 1));
            } else if kind.is_file() && wanted(&relative) && !routing::private_path(&relative) {
                found.push(relative);
                if found.len() > DOCUMENTS {
                    return Err(format!(
                        "{folder} holds more than {DOCUMENTS} specification documents; name fewer"
                    )
                    .into());
                }
            }
        }
    }
    found.sort();
    Ok(found)
}
