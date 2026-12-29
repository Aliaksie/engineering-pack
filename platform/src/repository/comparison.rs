//! The committed comparison a review snapshot records: resolved revisions, their merge
//! base, the changed files and the diff. Reads Git only; project code never runs.
use crate::process;
use std::{path::Path, time::Duration};

const OUTPUT: usize = 16 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(15);
/// Run state is never part of a reviewed change.
const SCOPE: [&str; 6] = [
    "--",
    ".",
    ":(exclude,glob)**/.craft/state/**",
    ":(exclude,glob)**/.craft/state",
    ":(exclude,glob)**/.capabilities/state/**",
    ":(exclude,glob)**/.capabilities/state",
];

pub struct Comparison {
    pub base: String,
    pub head: String,
    pub merge_base: String,
    pub files: Vec<String>,
    pub diff: String,
}

fn git(root: &Path, args: &[&str], failure: impl FnOnce() -> String) -> Result<String, String> {
    match process::git_within("Git snapshot", root, args, OUTPUT, TIMEOUT) {
        Ok(Some(bytes)) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
        Ok(None) => Err(format!("Git snapshot failed: {}", failure())),
        Err(error) => Err(error),
    }
}

fn commit(root: &Path, reference: &str) -> Result<String, String> {
    let spec = format!("{reference}^{{commit}}");
    let args = ["rev-parse", "--verify", "--end-of-options", &spec];
    let id = git(root, &args, || {
        format!("`{reference}` does not name a commit in {}", root.display())
    })?;
    Ok(id.trim().to_string())
}

/// The merge-base comparison from `base` to `head`, which callers must already have
/// checked are explicit, non-option references.
pub fn compare(root: &Path, base: &str, head: &str) -> Result<Comparison, String> {
    let base_id = commit(root, base)?;
    let head_id = commit(root, head)?;
    let merge_base = git(root, &["merge-base", &base_id, &head_id], || {
        format!("`{base}` and `{head}` have no merge base")
    })?
    .trim()
    .to_string();
    let range = |options: &[&'static str]| {
        let mut args = vec!["diff"];
        args.extend_from_slice(options);
        args.extend([merge_base.as_str(), head_id.as_str()]);
        args.extend(SCOPE);
        args
    };
    let unavailable = || "the diff could not be read".to_string();
    let files = git(
        root,
        &range(&["--name-only", "-z", "--no-renames"]),
        unavailable,
    )?
    .split('\0')
    .filter(|file| !file.is_empty())
    .map(str::to_string)
    .collect();
    let diff = git(
        root,
        &range(&[
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--no-renames",
            "--unified=3",
        ]),
        unavailable,
    )?;
    Ok(Comparison {
        base: base_id,
        head: head_id,
        merge_base,
        files,
        diff,
    })
}

/// The repository a comparison was read in: a digest that names its Git directory, the same in
/// each of its worktrees, and the folder of `root` below the top (`""` there, else `a/b/`).
pub struct Checkout {
    pub id: String,
    pub folder: String,
}

/// The [`Checkout`] of `root`, or `None` when Git does not name one.
pub fn checkout(root: &Path) -> Option<Checkout> {
    let args = ["rev-parse", "--git-common-dir", "--show-prefix"];
    let output = git(root, &args, String::new).ok()?;
    let mut lines = output.lines();
    let common = std::fs::canonicalize(root.join(lines.next()?)).ok()?;
    Some(Checkout {
        id: craft_engine::hash(common.to_string_lossy().as_bytes()),
        folder: lines.next().unwrap_or_default().to_owned(),
    })
}

/// Whether the commit `base` is `commit` or an ancestor of it; `None` when Git cannot compare
/// them, as with a commit this repository does not hold.
pub fn ancestor(root: &Path, base: &str, commit: &str) -> Option<bool> {
    let ids = [base, commit];
    if !ids
        .iter()
        .all(|id| craft_engine::review::artifact::object_id(id))
    {
        return None;
    }
    let found = process::git(root, &["merge-base", base, commit], 256).ok()?;
    if let Some(found) = found {
        return Some(String::from_utf8_lossy(&found).trim() == base);
    }
    // No common history is an answer; a commit that is not there is none.
    let held = |id: &str| {
        let commit = format!("{id}^{{commit}}");
        matches!(
            process::git(root, &["cat-file", "-e", &commit], 256),
            Ok(Some(_))
        )
    };
    ids.into_iter().all(held).then_some(false)
}

/// A file of a commit as [`files_at`] and [`file_at`] read it.
pub struct Blob {
    pub path: String,
    /// A regular file; a symbolic link or submodule is listed without bytes.
    pub regular: bool,
    /// The file's bytes, or `None` when it is larger than the budget or not regular.
    pub bytes: Option<Vec<u8>>,
}

/// The entries among `paths` in `commit`, in tree order, named from the repository's top
/// level with `full_tree`, else from `root`. Absent paths and folders are left out.
fn entries_at(
    root: &Path,
    commit: &str,
    paths: &[String],
    max_bytes: usize,
    full_tree: bool,
) -> Result<Vec<Blob>, String> {
    if paths.is_empty() {
        return Ok(Vec::new());
    }
    let mut args = vec!["--literal-pathspecs", "ls-tree", "-z", "-l"];
    if full_tree {
        args.push("--full-tree");
    }
    args.extend([commit, "--"]);
    args.extend(paths.iter().map(String::as_str));
    let listing = git(root, &args, || {
        format!("the tree of {commit} could not be read")
    })?;
    let mut blobs = Vec::new();
    for entry in listing.split('\0').filter(|entry| !entry.is_empty()) {
        let Some((meta, path)) = entry.split_once('\t') else {
            continue;
        };
        let fields: Vec<&str> = meta.split_whitespace().collect();
        let [mode, kind, object, size] = fields[..] else {
            continue;
        };
        if kind == "tree" {
            continue;
        }
        // A symbolic link's blob is its target, never the file's content.
        let regular = kind == "blob" && (mode == "100644" || mode == "100755");
        let fits = size.parse::<usize>().is_ok_and(|size| size <= max_bytes);
        let bytes = if regular && fits {
            let read = process::git_within(
                "Git snapshot",
                root,
                &["cat-file", "blob", object],
                max_bytes,
                TIMEOUT,
            )?;
            Some(read.ok_or_else(|| format!("Git snapshot failed: {path} could not be read"))?)
        } else {
            None
        };
        blobs.push(Blob {
            path: path.to_string(),
            regular,
            bytes,
        });
    }
    Ok(blobs)
}

/// The regular files among `paths` (relative to the repository's top level) in `commit`,
/// in tree order; a path that is absent or not a regular file is left out. A file larger
/// than `max_bytes` is listed without its bytes.
pub fn files_at(
    root: &Path,
    commit: &str,
    paths: &[String],
    max_bytes: usize,
) -> Result<Vec<Blob>, String> {
    let entries = entries_at(root, commit, paths, max_bytes, true)?;
    Ok(entries.into_iter().filter(|blob| blob.regular).collect())
}

/// The entry at `path`, named from `root`, in `commit`; `None` when the commit has none.
pub fn file_at(
    root: &Path,
    commit: &str,
    path: &str,
    max_bytes: usize,
) -> Result<Option<Blob>, String> {
    let entries = entries_at(root, commit, &[path.to_string()], max_bytes, false)?;
    Ok(entries.into_iter().next())
}
