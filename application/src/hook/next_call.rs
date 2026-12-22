//! Context a host takes at no tool call, held for its next model call. Antigravity's tool
//! hooks cannot add context, but its hook before every model call can: what an edit's hooks
//! found is kept here per session and given to the model once, at the call after it.
use crate::failure::Failure;
use crate::session::read_record;
use craft_engine::delivery::budget::{self, Ceiling, Piece};
use craft_platform::state;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

const RECORD: &str = "next-call.json";
const RECORD_BYTES: usize = 65_536;

fn file(root: &Path, session: &str, create: bool) -> Result<PathBuf, Failure> {
    Ok(state::file(root, RECORD, create, Some(session))?)
}

fn held(record: &Value) -> Vec<String> {
    record["context"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|text| text.as_str().map(str::to_owned))
        .collect()
}

/// Keep `context` for the session's next model call, after what is already held and once:
/// the same text found at two tool calls before one model call is given once. What no longer
/// fits the record is left out, oldest first.
pub fn hold(root: &Path, session: &str, context: &str) -> Result<(), Failure> {
    let target = file(root, session, true)?;
    let Some(_lock) = state::lock(&target)? else {
        return Err("next-call context record is busy".into());
    };
    let mut context_held = held(&read_record(&target, RECORD_BYTES)?);
    if !context_held.iter().any(|text| text == context) {
        context_held.push(context.to_owned());
    }
    let record = |held: &[String]| json!({"formatVersion": 1, "context": held});
    while context_held.len() > 1 && record(&context_held).to_string().len() > RECORD_BYTES / 2 {
        context_held.remove(0);
    }
    Ok(state::write(
        &target,
        &record(&context_held),
        RECORD_BYTES,
        false,
    )?)
}

/// The context held for the session's next model call, within `ceiling`, and no longer held.
/// `None` when nothing is.
pub fn take(root: &Path, session: &str, ceiling: Ceiling) -> Result<Option<String>, Failure> {
    let target = file(root, session, false)?;
    if !target.exists() {
        return Ok(None);
    }
    let Some(_lock) = state::lock(&target)? else {
        return Ok(None);
    };
    let context_held = held(&read_record(&target, RECORD_BYTES)?);
    std::fs::remove_file(&target).map_err(|error| Failure::from(error.to_string()))?;
    // The newest finding matters most when they no longer fit together.
    let count = context_held.len();
    let pieces = context_held
        .into_iter()
        .enumerate()
        .map(|(at, text)| Piece {
            name: "context found at earlier tool calls",
            rank: u8::try_from(count - at).unwrap_or(u8::MAX),
            text,
        })
        .collect();
    let fitted = budget::fit(pieces, ceiling).text;
    Ok((!fitted.is_empty()).then_some(fitted))
}

#[cfg(test)]
mod tests {
    use super::*;
    use craft_engine::delivery::budget::Unit;

    const CEILING: Ceiling = Ceiling {
        bytes: 9000,
        unit: Unit::Encoded,
    };

    fn root(name: &str) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("craft-next-call-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::canonicalize(root).unwrap()
    }

    #[test]
    fn held_context_is_given_once_and_the_same_text_only_once() {
        let root = root("once");
        assert_eq!(take(&root, "S-1", CEILING).unwrap(), None);
        hold(&root, "S-1", "standard A").unwrap();
        hold(&root, "S-1", "standard B").unwrap();
        hold(&root, "S-1", "standard A").unwrap();
        let given = take(&root, "S-1", CEILING).unwrap().unwrap();
        assert_eq!(given.matches("standard A").count(), 1, "{given}");
        assert!(given.contains("standard B"), "{given}");
        assert_eq!(take(&root, "S-1", CEILING).unwrap(), None, "given once");
        assert_eq!(take(&root, "S-2", CEILING).unwrap(), None, "per session");
        let _ = std::fs::remove_dir_all(&root);
    }
}
