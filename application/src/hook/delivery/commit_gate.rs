//! The commit gate of a shell command: each commit it makes is judged in the checkout it
//! takes files from, which for a linked worktree is the project's folder in that worktree.
use super::{Event, git_calls, project_directory};
use crate::failure::Failure;
use crate::project::{self, project_root};
use crate::telemetry::{Operation, Recorder};
use craft_engine::{checks, standards::CommitDirectory};
use craft_platform::state;
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

/// The top of the Git checkout holding `directory`.
fn top(directory: &Path) -> Option<PathBuf> {
    let directory = state::canonical_root(directory).ok()?;
    let top = directory.ancestors().find(|dir| dir.join(".git").exists());
    top.map(Path::to_path_buf)
}

/// The project's folder in another checkout of its repository than the root's, when that
/// checkout holds `directory`.
fn sibling(root: &Path, directory: &Path) -> Option<PathBuf> {
    let root = state::canonical_root(root).ok()?;
    let (own, other) = (top(&root)?, top(directory)?);
    let home = |dir: &Path| state::main_checkout(dir).unwrap_or_else(|| dir.to_path_buf());
    if other == own || home(&other) != home(&own) {
        return None;
    }
    let below = root.strip_prefix(&own).ok()?;
    // Joining an empty path would leave a trailing separator in the folder the refusal names.
    Some(match below.as_os_str().is_empty() {
        true => other,
        false => other.join(below),
    })
}

fn same(a: &Path, b: &Path) -> bool {
    state::canonical_root(a).ok() == state::canonical_root(b).ok()
}

/// Whether the project's folder in a checkout still holds the project. One whose branch
/// removed it, or never had it, has nowhere to run a check: at most Craft's own records keep
/// the folder there.
fn holds_project(folder: &Path) -> bool {
    folder.join(".craft/project.json").is_file()
        || std::fs::read_dir(folder)
            .is_ok_and(|entries| entries.flatten().any(|entry| entry.file_name() != ".craft"))
}

/// The refusal of the project folder `folder`, `None` to let its commit through. `from` is
/// where the call's shell stands, so a command run there may check another folder.
fn gate(
    event: &Event,
    settings: &Value,
    session: &str,
    (folder, from): (&Path, &Path),
    recorder: &mut Recorder,
    hook: &Operation,
) -> Result<Option<Value>, Failure> {
    let mut load = |folder: &Path| -> Result<Value, Failure> {
        if same(folder, event.root) {
            return Ok(settings.clone());
        }
        Ok(project::hook_loaded_known(recorder, hook, folder)?.0)
    };
    let own = load(folder)?;
    let settings = crate::checks::followed(folder, own, load)?;
    let named = folder != event.root || !same(&project_root(from), folder);
    let at = named.then(|| {
        let path = folder.to_string_lossy();
        // Windows reads forward slashes, and Git Bash keeps them as written.
        let path = if cfg!(windows) {
            path.replace('\\', "/")
        } else {
            path.into_owned()
        };
        checks::root_argument(&path, event.powershell)
    });
    crate::checks::commit_gate(
        folder,
        &settings,
        session,
        at.as_deref().unwrap_or_default(),
    )
}

/// The first refusal among the checkouts `command`'s unchecked commits take: each must pass.
/// A directory the text does not name is judged at the project root. A gate that cannot read
/// its facts lets the commit through and says so in telemetry.
pub(super) fn held(
    event: &Event,
    settings: &Value,
    session: &str,
    command: &str,
    recorder: &mut Recorder,
    hook: &Operation,
) -> Option<Value> {
    let from = match event.command_directory {
        Some(Some(folder)) => event.cwd.join(folder),
        _ => event.cwd.to_path_buf(),
    };
    let mut folders: Vec<PathBuf> = Vec::new();
    for commit in git_calls(command, &|subcommand, _| subcommand == "commit") {
        if commit.checked {
            continue;
        }
        let folder = match &commit.directory {
            CommitDirectory::Unknown => Some(event.root.to_path_buf()),
            CommitDirectory::Changes(changes) => {
                let directory = changes
                    .iter()
                    .fold(from.clone(), |directory, change| directory.join(change));
                sibling(event.root, &directory).or_else(|| {
                    project_directory(event.root, &directory).then(|| event.root.to_path_buf())
                })
            }
        };
        let judged = |f: &PathBuf| f == event.root || holds_project(f);
        if let Some(folder) = folder.filter(|f| judged(f) && !folders.contains(f)) {
            folders.push(folder);
        }
    }
    folders.iter().find_map(|folder| {
        gate(event, settings, session, (folder, &from), recorder, hook).unwrap_or_else(|_| {
            recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook);
            None
        })
    })
}
