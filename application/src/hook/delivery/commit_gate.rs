//! The commit gate of a shell command: each commit it makes is judged in the checkout it
//! takes files from, which for a linked worktree is the project's folder in that worktree.
use super::{Event, git_calls, project_directory};
use crate::checks::Taking;
use crate::failure::Failure;
use crate::project::{self, project_root};
use crate::telemetry::{Operation, Recorder};
use craft_engine::telemetry::State;
use craft_engine::{
    checks::{self, staged},
    standards::CommitDirectory,
};
use craft_platform::state;
use serde_json::Value;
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
/// where the call's shell stands, so a command run there may check another folder; `takings`
/// are its commits and `checked` whether each runs only after `craft check` passed.
fn gate(
    event: &Event,
    settings: &Value,
    session: &str,
    (folder, from): (&Path, &Path),
    (takings, checked): (&[Taking], bool),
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
        takings,
        checked,
    )
}

/// A project folder with its commits, and whether each of them runs only after `craft check`
/// passed.
struct Folder {
    path: PathBuf,
    takings: Vec<Taking>,
    checked: bool,
}

/// The first refusal among the checkouts `command`'s commits take: each must pass.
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
    let directory = |of: &CommitDirectory| match of {
        CommitDirectory::Unknown => None,
        CommitDirectory::Changes(changes) => Some(
            changes
                .iter()
                .fold(from.clone(), |directory, change| directory.join(change)),
        ),
    };
    let calls = staged::Calls::default();
    let found = git_calls(command, &|subcommand, words| {
        calls.wanted(subcommand, words)
    });
    let mut folders: Vec<Folder> = Vec::new();
    // What the command staged so far, and where.
    let mut before = Vec::new();
    for (commit, call) in found.iter().zip(calls.into_vec()) {
        let at = directory(&commit.directory);
        before.push((call.takes, at.clone()));
        if !call.commits {
            continue;
        }
        let calls = before.clone();
        // A commit of named files stages nothing for the next one.
        before.pop();
        let folder = match &at {
            None => Some(event.root.to_path_buf()),
            Some(directory) => sibling(event.root, directory).or_else(|| {
                project_directory(event.root, directory).then(|| event.root.to_path_buf())
            }),
        };
        let judged = |f: &PathBuf| f == event.root || holds_project(f);
        let Some(path) = folder.filter(judged) else {
            continue;
        };
        match folders.iter_mut().find(|folder| folder.path == path) {
            Some(folder) => {
                folder.takings.push(Taking { calls });
                folder.checked &= commit.checked;
            }
            None => folders.push(Folder {
                path,
                takings: vec![Taking { calls }],
                checked: commit.checked,
            }),
        }
    }
    folders.iter().find_map(|folder| {
        let place = (&*folder.path, &*from);
        let commits = (&*folder.takings, folder.checked);
        gate(event, settings, session, place, commits, recorder, hook).unwrap_or_else(|_| {
            recorder.state_unavailable(State::Checks, hook);
            None
        })
    })
}
