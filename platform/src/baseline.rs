//! A team baseline's content as files: the copy a project keeps in `.craft/baseline/`, a
//! source folder on this machine, or a Git source at one commit. Files are only read: nothing
//! in them is run, a Git source is never checked out, so no filter, hook or LFS download runs,
//! and a symlink or a submodule is refused rather than followed.
use crate::documents::DocumentError;
use crate::files::{ReadError, read_bounded};
use crate::process;
use craft_engine::layers::team::{self, Content};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long fetching one commit of a Git source may take.
const FETCH: Duration = Duration::from_secs(120);
/// How long reading one object of the fetched commit may take.
const READ: Duration = Duration::from_secs(10);
/// How much of Git's own message a failed fetch keeps.
const MESSAGE: usize = 2048;

fn bounds() -> String {
    format!(
        "team baseline content must be at most {} regular files and {} bytes",
        team::MAX_FILES,
        team::MAX_BYTES
    )
}

/// The files under `folder` that `select` keeps, by `/`-separated path, in path order. A
/// folder `select` refuses is not entered. A symlink, a special file or content past the
/// bounds is an error, never a partial listing.
fn walk(folder: &Path, select: fn(&str) -> bool) -> Result<Content, String> {
    let mut files = Vec::new();
    let mut total = 0usize;
    let mut pending = vec![(folder.to_path_buf(), String::new())];
    while let Some((directory, prefix)) = pending.pop() {
        let entries = fs::read_dir(&directory)
            .map_err(|error| format!("{} cannot be read: {error}", directory.display()))?;
        for entry in entries {
            let entry = entry.map_err(|error| format!("{}: {error}", directory.display()))?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                return Err("team baseline content holds a name that is not UTF-8".into());
            };
            let path = format!("{prefix}{name}");
            if team::METADATA.contains(&name) || !select(&path) {
                continue;
            }
            let kind = entry
                .file_type()
                .map_err(|error| format!("{path}: {error}"))?;
            if kind.is_symlink() {
                return Err(format!("team baseline content {path} may not be a symlink"));
            }
            if kind.is_dir() {
                pending.push((entry.path(), format!("{path}/")));
                continue;
            }
            if !kind.is_file() || files.len() == team::MAX_FILES {
                return Err(bounds());
            }
            let bytes =
                read_bounded(&entry.path(), team::MAX_BYTES - total).map_err(
                    |error| match error {
                        ReadError::Io(error) => format!("{path}: {error}"),
                        _ => bounds(),
                    },
                )?;
            total += bytes.len();
            files.push((path, bytes));
        }
    }
    files.sort_by(|left, right| left.0.cmp(&right.0));
    Ok(files)
}

/// The content the project keeps (`.craft/baseline/`), every file of it, or `None` when the
/// folder is absent. Read on every hook, only to hash and merge.
pub fn kept(root: &Path) -> Result<Option<Content>, DocumentError> {
    let folder = root.join(team::FOLDER);
    for candidate in [&root.join(".craft"), &folder] {
        if fs::symlink_metadata(candidate).is_ok_and(|meta| meta.file_type().is_symlink()) {
            return Err(DocumentError::Invalid(
                "team baseline content may not be a symlink".into(),
            ));
        }
    }
    if fs::symlink_metadata(&folder).is_err() {
        return Ok(None);
    }
    walk(&folder, |_| true)
        .map(Some)
        .map_err(DocumentError::Invalid)
}

/// The content a source folder on this machine offers: its `layer.json` and `skills/`.
pub fn folder(source: &Path) -> Result<Content, String> {
    match fs::symlink_metadata(source) {
        Ok(meta) if meta.is_dir() => walk(source, team::selected),
        Ok(_) => Err(format!("{} is not a folder", source.display())),
        Err(error) => Err(format!("{} cannot be read: {error}", source.display())),
    }
}

/// A scratch repository removed when dropped, whatever happened in it.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Scratch {
    fn new() -> Result<Self, String> {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.subsec_nanos());
        let dir =
            std::env::temp_dir().join(format!("craft-baseline-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&dir)
            .map_err(|error| format!("{} cannot be created: {error}", dir.display()))?;
        Ok(Self(dir))
    }

    /// Git's output in the scratch repository, or an error naming `what`.
    fn git(&self, what: &str, args: &[&str], max_bytes: usize) -> Result<Vec<u8>, String> {
        match process::git_within(what, &self.0, args, max_bytes, READ) {
            Ok(Some(output)) => Ok(output),
            Ok(None) => Err(format!("{what} failed")),
            Err(error) if process::overflowed(&error) => Err(bounds()),
            Err(error) => Err(error),
        }
    }
}

/// The content of the Git `source` at `revision` (the remote's default branch when `None`)
/// and the commit it resolved to. One commit is fetched into a scratch repository that is
/// removed afterwards; Git asks for no credentials and runs no hook of its own or the user's.
pub fn fetch(source: &str, revision: Option<&str>) -> Result<(String, Content), String> {
    let scratch = Scratch::new()?;
    scratch.git("Git init", &["init", "-q", "--bare"], 4096)?;
    let hooks = format!("core.hooksPath={}", scratch.0.join("no-hooks").display());
    let wanted = revision.unwrap_or("HEAD");
    let ran = process::git_bounded(
        &scratch.0,
        &[
            "-c",
            &hooks,
            "-c",
            "protocol.ext.allow=never",
            "fetch",
            "--quiet",
            "--depth",
            "1",
            "--no-tags",
            "--no-recurse-submodules",
            source,
            wanted,
        ],
        FETCH,
        MESSAGE,
    );
    if ran.exit != Some(0) {
        let said = String::from_utf8_lossy(&ran.output);
        let reason = match (&ran.error, ran.timed_out) {
            (Some(error), _) => error.clone(),
            (None, true) => format!("no answer within {} seconds", FETCH.as_secs()),
            (None, false) => said
                .trim()
                .lines()
                .last()
                .unwrap_or("git fetch failed")
                .into(),
        };
        return Err(format!("cannot fetch {wanted} from {source}: {reason}"));
    }
    let commit = scratch.git(
        "Git revision",
        &["rev-parse", "--verify", "FETCH_HEAD^{commit}"],
        256,
    )?;
    let commit = String::from_utf8_lossy(&commit).trim().to_string();
    let listing = scratch.git(
        "Git listing",
        &[
            "ls-tree",
            "-r",
            "-z",
            "--full-tree",
            &commit,
            "--",
            team::LAYER_FILE,
            team::SKILLS,
        ],
        1024 * 1024,
    )?;
    let mut files = Vec::new();
    let mut total = 0usize;
    for entry in listing
        .split(|byte| *byte == 0)
        .filter(|entry| !entry.is_empty())
    {
        let entry = String::from_utf8(entry.to_vec())
            .map_err(|_| "team baseline content holds a name that is not UTF-8".to_string())?;
        let (head, path) = entry.split_once('\t').ok_or("unexpected Git listing")?;
        let mut fields = head.split(' ');
        let (mode, kind, object) = (fields.next(), fields.next(), fields.next());
        match (mode, kind) {
            (Some("120000"), _) => {
                return Err(format!("team baseline content {path} may not be a symlink"));
            }
            (_, Some("commit")) => {
                return Err(format!(
                    "team baseline content {path} is a submodule; adopt its files instead"
                ));
            }
            (_, Some("blob")) => {}
            _ => return Err("unexpected Git listing".into()),
        }
        if !team::contained(path) {
            return Err(format!(
                "team baseline content {path:?} is not a plain path inside the baseline"
            ));
        }
        if !team::selected(path) || files.len() == team::MAX_FILES {
            return Err(bounds());
        }
        let object = object.ok_or("unexpected Git listing")?;
        let bytes = scratch.git(
            "Git object",
            &["cat-file", "blob", object],
            team::MAX_BYTES - total,
        )?;
        total += bytes.len();
        files.push((path.to_string(), bytes));
    }
    files.sort_by(|left, right| left.0.cmp(&right.0));
    Ok((commit, files))
}

/// Put `content` in place of the content the project keeps, then let `pin` record it. The new
/// content is written beside the old and checked before the two change places, and a pin that
/// cannot be written puts the old content back: the project never holds a mix of both, and
/// whatever a failure leaves behind is refused by the digest check rather than used.
pub fn install(
    root: &Path,
    content: &Content,
    pin: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let folder = root.join(team::FOLDER);
    let parent = folder.parent().ok_or("the baseline folder has no parent")?;
    for candidate in [parent, folder.as_path()] {
        if fs::symlink_metadata(candidate).is_ok_and(|meta| meta.file_type().is_symlink()) {
            return Err(format!("{} may not be a symlink", candidate.display()));
        }
    }
    team::paths(content)?;
    fs::create_dir_all(parent)
        .map_err(|error| format!("{} cannot be created: {error}", parent.display()))?;
    let pid = std::process::id();
    let staging = parent.join(format!("baseline.incoming-{pid}"));
    let previous = parent.join(format!("baseline.previous-{pid}"));
    let _ = fs::remove_dir_all(&staging);
    let staged = (|| {
        for (path, bytes) in content {
            let file = staging.join(path);
            if let Some(directory) = file.parent() {
                fs::create_dir_all(directory).map_err(|error| {
                    format!("{} cannot be created: {error}", directory.display())
                })?;
            }
            fs::write(&file, bytes)
                .map_err(|error| format!("{} cannot be written: {error}", file.display()))?;
        }
        if team::digest(&walk(&staging, |_| true)?) != team::digest(content) {
            return Err("the written baseline content does not match what was fetched".into());
        }
        Ok(())
    })();
    if let Err(error) = staged {
        let _ = fs::remove_dir_all(&staging);
        return Err(error);
    }
    let had = fs::symlink_metadata(&folder).is_ok();
    if had {
        let _ = fs::remove_dir_all(&previous);
        if let Err(error) = fs::rename(&folder, &previous) {
            let _ = fs::remove_dir_all(&staging);
            return Err(format!("{} cannot be replaced: {error}", folder.display()));
        }
    }
    let restore = || {
        let _ = fs::remove_dir_all(&folder);
        if had {
            let _ = fs::rename(&previous, &folder);
        }
    };
    if let Err(error) = fs::rename(&staging, &folder) {
        let _ = fs::remove_dir_all(&staging);
        restore();
        return Err(format!("{} cannot be written: {error}", folder.display()));
    }
    if let Err(error) = pin() {
        restore();
        return Err(error);
    }
    if had {
        let _ = fs::remove_dir_all(&previous);
    }
    Ok(())
}

/// Take the kept content away once `unpin` has removed the project's pin; a failed `unpin`
/// leaves both as they were.
pub fn uninstall(root: &Path, unpin: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    let folder = root.join(team::FOLDER);
    if fs::symlink_metadata(&folder).is_ok_and(|meta| meta.file_type().is_symlink()) {
        return Err(format!("{} may not be a symlink", folder.display()));
    }
    unpin()?;
    match fs::remove_dir_all(&folder) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!(
            "the pin is removed but {} could not be: {error}; delete it",
            folder.display()
        )),
    }
}

/// The files of the skill folder at `relative` in the project, every one, or `None` when the
/// folder is absent. Read only to compare with a team copy.
pub fn skill_folder(root: &Path, relative: &str) -> Result<Option<Content>, String> {
    let folder = root.join(relative);
    match fs::symlink_metadata(&folder) {
        Err(_) => Ok(None),
        Ok(meta) if meta.is_dir() => walk(&folder, |_| true).map(Some),
        Ok(_) => Err(format!("{relative} is not a folder")),
    }
}

/// Put the skill folder `files` at `relative` in the project in one rename, replacing what
/// is there; `None` removes the folder.
pub fn place_skill(root: &Path, relative: &str, files: Option<&Content>) -> Result<(), String> {
    if !team::contained(relative)
        || !team::COPIES.iter().any(|copies| {
            relative
                .strip_prefix(copies)
                .and_then(|rest| rest.strip_prefix('/'))
                .is_some_and(|name| !name.contains('/'))
        })
    {
        return Err(format!("{relative:?} is not a team skill copy"));
    }
    if let Some(files) = files {
        team::paths(files)?;
    }
    let folder = root.join(relative);
    let parent = folder
        .parent()
        .ok_or_else(|| format!("{relative} has no parent"))?;
    let name = folder
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| format!("{relative} has no name"))?;
    let pid = std::process::id();
    let aside = parent.join(format!(".{name}.previous-{pid}"));
    let _ = fs::remove_dir_all(&aside);
    let Some(files) = files else {
        return match fs::remove_dir_all(&folder) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                Err(format!("{relative} cannot be removed: {error}"))
            }
            _ => Ok(()),
        };
    };
    let staging = parent.join(format!(".{name}.incoming-{pid}"));
    let _ = fs::remove_dir_all(&staging);
    let written = (|| {
        for (path, bytes) in files {
            let file = staging.join(path);
            if let Some(directory) = file.parent() {
                fs::create_dir_all(directory).map_err(|error| {
                    format!("{} cannot be created: {error}", directory.display())
                })?;
            }
            fs::write(&file, bytes)
                .map_err(|error| format!("{} cannot be written: {error}", file.display()))?;
        }
        Ok::<(), String>(())
    })();
    if let Err(error) = written {
        let _ = fs::remove_dir_all(&staging);
        return Err(error);
    }
    let had = fs::symlink_metadata(&folder).is_ok();
    if had && let Err(error) = fs::rename(&folder, &aside) {
        let _ = fs::remove_dir_all(&staging);
        return Err(format!("{relative} cannot be replaced: {error}"));
    }
    if let Err(error) = fs::rename(&staging, &folder) {
        let _ = fs::remove_dir_all(&staging);
        if had {
            let _ = fs::rename(&aside, &folder);
        }
        return Err(format!("{relative} cannot be written: {error}"));
    }
    let _ = fs::remove_dir_all(&aside);
    Ok(())
}

#[cfg(test)]
mod tests;
