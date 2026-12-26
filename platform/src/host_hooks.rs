//! Fail-closed safety hooks, written only on an explicit request: Claude Code `PreToolUse` and
//! `PreSkillShellCommand` hooks with `onFailure: "block"` in the project's local settings, and `failClosed` on Craft's
//! own `preToolUse` entries of the project's Cursor hook file. Every other key and hook is
//! kept; a file of an unexpected shape is refused unchanged.
use crate::{Error, files, host_settings, state};
use serde_json::{Value, json};
use std::{fs, io::ErrorKind, path::Path};

/// Whether `command` runs Craft's before-tool hook for `host`.
pub fn is_craft_before_tool(command: &str, host: &str) -> bool {
    command.contains(&format!(" hook {host} before-tool "))
}

/// Whether `command` runs Craft's hook before a command that a loading Claude Code skill runs.
pub fn is_craft_before_skill_command(command: &str) -> bool {
    command.contains(" hook claude before-skill-command ")
}

/// What Craft's launcher reads to fail a before-tool hook whose runtime cannot answer, rather
/// than let the call through: the host then stops it.
pub const CLOSED: &str = "CRAFT_HOOK_FAILURE=closed";

/// Cursor's `r="<package>"; …` hook command with [`CLOSED`] exported after the package root,
/// unchanged when it already is; `None` for a command of another shape.
fn closed_command(command: &str) -> Option<String> {
    if command.contains(CLOSED) {
        return Some(command.to_owned());
    }
    let rest = command.strip_prefix("r=\"")?;
    let end = rest.find("\"; ")? + "r=\"".len() + "\"; ".len();
    Some(format!(
        "{}export {CLOSED}; {}",
        &command[..end],
        &command[end..]
    ))
}

/// The entries of `list` at `hooks.<event>`, created when absent; an error names the field
/// when it has another shape.
fn entries<'a>(
    settings: &'a mut Value,
    event: &str,
    file: &Path,
) -> Result<&'a mut Vec<Value>, Error> {
    let shape = |field: &str| -> Error {
        format!(
            "{}: `{field}` has an unexpected shape; add the hook by hand",
            file.display()
        )
        .into()
    };
    let hooks = settings
        .as_object_mut()
        .ok_or_else(|| shape("settings"))?
        .entry("hooks")
        .or_insert_with(|| json!({}));
    hooks
        .as_object_mut()
        .ok_or_else(|| shape("hooks"))?
        .entry(event)
        .or_insert_with(|| json!([]))
        .as_array_mut()
        .ok_or_else(|| shape(&format!("hooks.{event}")))
}

/// Make `command` run at `event` with `onFailure: "block"`. A hook there that `is_craft` and
/// blocks on failure is pointed at `command`; another hook is kept.
fn block(
    settings: &mut Value,
    file: &Path,
    (event, matcher): (&str, Option<&str>),
    command: &str,
    is_craft: impl Fn(&str) -> bool,
) -> Result<(), Error> {
    let groups = entries(settings, event, file)?;
    let mut found = false;
    for hook in groups
        .iter_mut()
        .filter_map(|group| group["hooks"].as_array_mut())
        .flatten()
    {
        let Some(existing) = hook["command"].as_str() else {
            continue;
        };
        let same = existing == command;
        if same || (is_craft(existing) && hook["onFailure"] == "block") {
            hook["command"] = json!(command);
            hook["onFailure"] = json!("block");
            found = true;
        }
    }
    if !found {
        let mut group =
            json!({"hooks": [{"type": "command", "command": command, "onFailure": "block"}]});
        if let Some(matcher) = matcher {
            group["matcher"] = json!(matcher);
        }
        groups.push(group);
    }
    Ok(())
}

/// Add Craft's before-tool hook running `command`, and `skill_command` before a command that a
/// loading skill runs where the install has that hook, to `.claude/settings.local.json` with
/// `onFailure: "block"`. Craft's own hooks already there that block on failure are pointed at
/// these commands, so a rerun after an upgrade replaces an earlier install's path.
pub fn claude(root: &Path, command: &str, skill_command: Option<&str>) -> Result<Value, Error> {
    let file = host_settings::target(root, true)?;
    let Some(_lock) = state::lock(&file)? else {
        return Err(Error::busy("Claude settings writer is busy"));
    };
    let before = host_settings::read(&file)?;
    let mut after = before.clone();
    block(&mut after, &file, ("PreToolUse", None), command, |found| {
        is_craft_before_tool(found, "claude")
    })?;
    if let Some(command) = skill_command {
        let event = ("PreSkillShellCommand", Some("Bash|PowerShell"));
        block(
            &mut after,
            &file,
            event,
            command,
            is_craft_before_skill_command,
        )?;
    }
    if after == before {
        return Ok(json!({"host": "claude", "status": "already-configured", "file": file}));
    }
    if host_settings::read(&file)? != before {
        return Err("Claude settings changed while doctor wrote them; run it again".into());
    }
    state::write(&file, &after, host_settings::BYTES, true)?;
    Ok(json!({"host": "claude", "status": "written", "file": file}))
}

/// Set `failClosed` on each of Craft's `preToolUse` entries in the project's
/// `.cursor/hooks.json`, as the export installed it. Nothing is added: without a Craft entry
/// the file is left as it is.
pub fn cursor(root: &Path) -> Result<Value, Error> {
    let root = state::canonical_root(root)?;
    let directory = root.join(".cursor");
    match fs::symlink_metadata(&directory) {
        Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => {}
        Ok(_) => return Err("Cursor settings directory must be a real directory".into()),
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Err("no .cursor/hooks.json: install Craft's Cursor hooks first".into());
        }
        Err(error) => return Err(error.into()),
    }
    let file = directory.join("hooks.json");
    if fs::symlink_metadata(&file).is_ok_and(|meta| meta.file_type().is_symlink()) {
        return Err(".cursor/hooks.json must be a regular file".into());
    }
    let Some(_lock) = state::lock(&file)? else {
        return Err(Error::busy("Cursor hooks writer is busy"));
    };
    let before = match files::read_bounded(&file, host_settings::BYTES) {
        Ok(bytes) => serde_json::from_slice::<Value>(&bytes)
            .map_err(|_| Error::from(".cursor/hooks.json is not valid JSON"))?,
        Err(files::ReadError::Io(error)) if error.kind() == ErrorKind::NotFound => {
            return Err("no .cursor/hooks.json: install Craft's Cursor hooks first".into());
        }
        Err(_) => return Err(".cursor/hooks.json cannot be read".into()),
    };
    let mut after = before.clone();
    let list = entries(&mut after, "preToolUse", &file)?;
    let mut craft = 0;
    for entry in list.iter_mut() {
        let Some(command) = entry["command"]
            .as_str()
            .filter(|command| is_craft_before_tool(command, "cursor"))
        else {
            continue;
        };
        let Some(command) = closed_command(command) else {
            return Err(".cursor/hooks.json: a Craft preToolUse command does not start from its package root; rebuild the Cursor hooks".into());
        };
        entry["command"] = json!(command);
        entry["failClosed"] = json!(true);
        craft += 1;
    }
    if craft == 0 {
        return Err(
            ".cursor/hooks.json has no Craft preToolUse hook: install Craft's Cursor hooks first"
                .into(),
        );
    }
    if after == before {
        return Ok(json!({"host": "cursor", "status": "already-configured", "file": file}));
    }
    state::write(&file, &after, host_settings::BYTES, true)?;
    Ok(json!({"host": "cursor", "status": "written", "file": file, "entries": craft}))
}

#[cfg(test)]
mod tests;
