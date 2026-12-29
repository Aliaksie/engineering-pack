//! The reviews a session checked: the record that keeps them, and the Git facts that say which
//! part of the session's change each one covers.
use super::{STOP_REVIEW, STOP_REVIEW_BYTES, session_start};
use crate::failure::Failure;
use crate::session::read_record;
use craft_engine::routing;
use craft_engine::session::{self, change_record::reviews};
use craft_platform::repository::{comparison, snapshot::Reading};
use craft_platform::state;
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

const REVIEWS: &str = "reviews.json";
/// Room for every kept result and open finding at its longest.
pub(super) const REVIEWS_BYTES: usize = 131_072;
/// A review prepared in a deeper folder is kept as one whose reach is not known.
const FOLDER_BYTES: usize = 1024;

pub(super) fn reviews_file(root: &Path, session: &str, create: bool) -> Result<PathBuf, Failure> {
    session::identity(&json!(session), &json!("reviews"))?;
    Ok(state::file(root, REVIEWS, create, Some(session))?)
}

/// A valid `review` of `snapshot` with its `verdict`, checked `at`.
pub(crate) struct Returned<'a> {
    pub snapshot: &'a Value,
    pub review: &'a Value,
    pub verdict: &'a Value,
    pub at: &'a str,
}

/// What keeping a review found: how much of the session's change it covers, and the findings
/// of its repository that stay open.
pub(crate) struct Kept {
    pub covers: &'static str,
    pub open: Vec<Value>,
}

/// Keep a valid review among the session's: the repository, folder and revisions it covered,
/// its recommendation and finding count, when it was checked, and the ids of findings left
/// open. Never its text.
pub(crate) fn record_review(
    root: &Path,
    session: &str,
    returned: &Returned,
) -> Result<Kept, Failure> {
    let file = reviews_file(root, session, true)?;
    let Some(_lock) = state::lock(&file)? else {
        return Err("the session's review record is busy; check the review again".into());
    };
    let saved = read_record(&file, REVIEWS_BYTES)?;
    let snapshot = returned.snapshot;
    let mut result = json!({"baseSha": snapshot["baseSha"], "headSha": snapshot["headSha"],
        "mergeBase": snapshot["mergeBase"], "recommendation": returned.verdict["recommendation"],
        "findings": returned.verdict["findings"], "at": returned.at});
    let checkout = &snapshot["checkout"];
    if let (Some(id), Some(folder)) = (checkout["id"].as_str(), checkout["folder"].as_str())
        && craft_engine::review::artifact::object_id(id)
        && folder.len() <= FOLDER_BYTES
    {
        result["repository"] = json!(id);
        result["folder"] = json!(folder);
    }
    let selected = super::repositories(root, session);
    // What Git cannot tell leaves the review kept and covering nothing Craft can name.
    let facts = repositories(
        &Reading::of(root),
        session,
        selected.as_ref(),
        std::slice::from_ref(&result),
        &|_| Vec::new(),
    )
    .unwrap_or_default();
    let coverage = reviews::covered(&result, &facts);
    let next = reviews::kept(&saved, &result, returned.review, coverage);
    state::write(&file, &next, REVIEWS_BYTES, false)?;
    let (open, _) = reviews::unresolved(&next, &result["repository"]);
    Ok(Kept {
        covers: coverage.name(),
        open,
    })
}

/// The commits the session's checked reviews covered, newest first.
pub(crate) fn reviewed_commits(root: &Path, session: &str) -> Vec<String> {
    let saved = reviews_file(root, session, false)
        .and_then(|file| read_record(&file, REVIEWS_BYTES))
        .unwrap_or(Value::Null);
    let results = saved["results"].as_array().into_iter().flatten().rev();
    results
        .filter_map(|result| result["headSha"].as_str().map(str::to_owned))
        .collect()
}

/// The facts [`reviews::coverage`] decides on, for each repository of the session: what
/// identifies it, the commits its change lies between and where each of `results` starts from.
/// `covering` names the review standards that cover the files changed in it.
pub(super) fn repositories(
    tree: &Reading,
    session: &str,
    selected: Option<&Value>,
    results: &[Value],
    covering: &dyn Fn(&[Value]) -> Vec<Value>,
) -> Result<Vec<Value>, Failure> {
    let record = state::file(tree.root(), STOP_REVIEW, false, Some(session))
        .ok()
        .and_then(|file| read_record(&file, STOP_REVIEW_BYTES).ok())
        .unwrap_or(Value::Null);
    let found = tree.task_changes(selected, &|path| session_start(&record, path))?;
    let mut facts = Vec::new();
    for (path, changes) in found {
        let directory = match path.as_str() {
            "" => tree.root().to_path_buf(),
            path => tree.root().join(path),
        };
        let checkout = comparison::checkout(&directory);
        let start = session_start(&record, &path);
        let mut ancestors = Map::new();
        for base in results.iter().filter_map(|r| r["mergeBase"].as_str()) {
            if !ancestors.contains_key(base) {
                let before = start
                    .as_deref()
                    .and_then(|start| comparison::ancestor(&directory, base, start));
                ancestors.insert(base.to_owned(), json!(before));
            }
        }
        // A list Git could not give says neither: a review may or may not hold everything.
        let uncommitted = match changes.uncommitted.is_empty() {
            false => json!(true),
            true if changes.complete => json!(false),
            true => Value::Null,
        };
        let files: Vec<Value> = changes
            .committed
            .unwrap_or_default()
            .into_iter()
            .chain(changes.uncommitted.into_iter().map(|(file, _)| file))
            .map(|file| match path.trim_end_matches('/') {
                "" => file,
                path => format!("{path}/{file}"),
            })
            .filter(|file| !routing::private_path(file))
            .map(Value::from)
            .collect();
        facts.push(
            json!({"path": path, "id": checkout.as_ref().map(|c| c.id.as_str()),
            "folder": checkout.as_ref().map(|c| c.folder.as_str()), "start": start,
            "head": changes.head, "uncommitted": uncommitted, "standards": covering(&files),
            "ancestors": ancestors}),
        );
    }
    Ok(facts)
}
