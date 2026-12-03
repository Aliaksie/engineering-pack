//! `keep-rule`: the rules the user asked to keep for this repository, read and changed under
//! the record's lock. A session restates them whenever its context is rebuilt.
use crate::failure::Failure;
use craft_engine::standards::kept;
use craft_platform::state;
use serde_json::{Value, json};
use std::path::Path;

/// The kept rules as context restates them; an absent record keeps none.
pub(crate) fn shown(root: &Path) -> Result<Vec<Value>, Failure> {
    Ok(kept::shown(&read(root)?))
}

fn read(root: &Path) -> Result<Value, Failure> {
    let file = state::kept_rules(root, false)?;
    match state::read(&file, kept::RECORD_BYTES)? {
        None => Ok(kept::empty()),
        Some(record) => {
            kept::validate(&record)?;
            Ok(record)
        }
    }
}

/// Keep `text`, drop the rule `drop`, or neither (list); returns the change and the rules.
pub(crate) fn run(root: &Path, text: Option<&str>, drop: Option<&str>) -> Result<Value, Failure> {
    if text.is_none() && drop.is_none() {
        return Ok(json!({"rules": shown(root)?}));
    }
    let file = state::kept_rules(root, true)?;
    let Some(_lock) = state::lock(&file)? else {
        return Err("kept rules are being changed by another command; try again".into());
    };
    let mut record = read(root)?;
    let mut result = json!({});
    if let Some(text) = text {
        let at = craft_engine::timestamp::format(crate::telemetry::now_ms());
        result["kept"] = kept::keep(&mut record, text, &at)?;
    }
    if let Some(id) = drop {
        result["dropped"] = kept::drop(&mut record, id)?;
    }
    state::write(&file, &record, kept::RECORD_BYTES, false)?;
    result["rules"] = json!(kept::shown(&record));
    Ok(result)
}
