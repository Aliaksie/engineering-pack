//! The project's safety policy: rules that refuse destructive shell commands, commands that
//! reach outside the project or publish, deploy and post for other people, and reads of files
//! that commonly hold secrets, through any tool the hook sees. A rule only ever refuses or hands the call to the user; nothing here
//! approves one, so the host's own prompts, sandbox and deny rules keep applying.
//!
//! It is a guardrail, not a security boundary. The recognizer reads literal commands,
//! scripts passed to supported shells with `-c` and `$()`/backtick substitutions; aliases,
//! other interpreters, variable expansion and scripts on disk are outside it. Paths are
//! judged by name: the caller passes each spelling of the project root it knows.
use crate::contracts::kebab;
use crate::review::walk;
use crate::text::Template;
use crate::values::object;
use serde_json::{Value, json};

type Result<T = ()> = std::result::Result<T, String>;

pub mod outward;
pub mod secrets;

/// The rule that keeps secret files out of the model's context.
pub const SECRET_RULE: &str = "read-secret-file";

/// A built-in rule: its id and what it refuses, in the words shown to the user and model.
pub const RULES: [(&str, &str); 10] = [
    (
        "delete-outside-project",
        "a recursive delete whose target is outside the project and the temporary directories, in the home directory, an unexpanded variable or read from input",
    ),
    (
        "delete-project-root",
        "a recursive delete of the project root, everything in it or its Git directory",
    ),
    (
        "force-push",
        "a forced push, which rewrites the remote branch",
    ),
    (
        "delete-remote-branch",
        "a push that deletes a remote branch or tag",
    ),
    (
        "discard-changes",
        "a Git command that discards uncommitted work or stashes",
    ),
    (
        "system-administration",
        "a privileged or system-level command (sudo, shutdown, service, mount or disk changes)",
    ),
    (
        outward::PUBLISH,
        "publishing a package, container image or release (npm, cargo or twine publish, docker push, gh release create)",
    ),
    (
        outward::DEPLOY,
        "changing a deployed environment (terraform apply, kubectl apply, helm upgrade, a cloud or hosting CLI's deploy)",
    ),
    (
        outward::POST,
        "creating or changing pull requests, issues, comments, releases or repositories on a code host, or a writing gh or glab api call",
    ),
    (
        SECRET_RULE,
        "reading a file that commonly holds secrets (.env files, private keys, credential and token files) through any tool",
    ),
];
/// The built-in rules that ask the user first unless a layer sets another outcome: the call
/// reaches the remote, other people or the model's context, and the person may well mean it.
const ASKS: [&str; 6] = [
    "force-push",
    "delete-remote-branch",
    outward::PUBLISH,
    outward::DEPLOY,
    outward::POST,
    SECRET_RULE,
];

/// What a matching rule does with a tool call, from least to most strict. `Allow` lets the
/// policy pass the call to the host's own permissions; it never approves it there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Outcome {
    Allow,
    Ask,
    Forbid,
}

impl Outcome {
    pub const NAMES: [&'static str; 3] = ["allow", "ask", "forbid"];

    fn parse(value: &Value) -> Option<Self> {
        match value.as_str()? {
            "allow" => Some(Self::Allow),
            "ask" => Some(Self::Ask),
            "forbid" => Some(Self::Forbid),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }
}

/// The rule reported for a command nested too deep to read.
const UNREADABLE: (&str, &str) = (
    "unreadable-command",
    "a command nested too deep for the policy to read",
);
const MAX_DENY: usize = 32;
const MAX_WORDS: usize = 8;
const MAX_REASON: usize = 200;

/// Words that run the command that follows them.
const WRAPPERS: [&str; 5] = ["env", "command", "nohup", "time", "exec"];
const GIT_VALUE_OPTIONS: [&str; 7] = [
    "-C",
    "-c",
    "--git-dir",
    "--work-tree",
    "--namespace",
    "--config-env",
    "--super-prefix",
];
const SYSTEM: [&str; 12] = [
    "sudo", "doas", "shutdown", "reboot", "halt", "poweroff", "umount", "fdisk", "parted",
    "mkswap", "swapoff", "chroot",
];
const SERVICE_ACTIONS: [&str; 4] = ["stop", "disable", "mask", "kill"];
/// `xargs` options whose value is the next word.
const XARGS_VALUE_OPTIONS: [&str; 15] = [
    "-a",
    "-d",
    "-E",
    "-I",
    "-L",
    "-n",
    "-P",
    "-s",
    "--arg-file",
    "--delimiter",
    "--max-args",
    "--max-chars",
    "--max-lines",
    "--max-procs",
    "--process-slot-var",
];
/// `find` tests that narrow what an expression matches by name, place, time, size or owner.
const FIND_TESTS: [&str; 30] = [
    "-name",
    "-iname",
    "-path",
    "-ipath",
    "-wholename",
    "-iwholename",
    "-regex",
    "-iregex",
    "-lname",
    "-ilname",
    "-newer",
    "-mtime",
    "-mmin",
    "-atime",
    "-amin",
    "-ctime",
    "-cmin",
    "-size",
    "-empty",
    "-user",
    "-group",
    "-nouser",
    "-nogroup",
    "-perm",
    "-links",
    "-inum",
    "-samefile",
    "-uid",
    "-gid",
    "-used",
];

/// Where a command runs, as absolute `/`-separated paths: the project root under each
/// spelling it may be written in (as given, as resolved on disk), the working directory, and
/// the temporary directories strictly below which a recursive delete is allowed.
pub struct Place<'a> {
    pub roots: &'a [String],
    pub cwd: &'a str,
    pub temp: &'a [String],
}

/// How the user runs a command themselves, in the words a refusal gives the agent: `prefix`
/// is what the host puts before a command its user types in the session, where that command is
/// known to reach no tool hook.
fn run_themselves(prefix: Option<&str>) -> String {
    prefix.map_or_else(
        || "in their own terminal".to_owned(),
        |prefix| format!("typed in this session after `{prefix}` or in their own terminal"),
    )
}

/// Whether the user may be told to run the command `decision` refuses: a rule asks about it, and
/// no part of it reads a secret file, which the session would show the model, or deletes a
/// target the policy could not expand. Only such a decision says what its rule `covers`.
pub fn user_may_run(decision: &Value) -> bool {
    decision["outcome"] == "ask" && decision["covers"].is_string()
}

/// `decision` for a host whose hook cannot ask: a command the user may run themselves stays
/// refused, and the reason says how they run it, in short when the session already `repeated`
/// it. Any other decision is unchanged.
pub fn unasked(mut decision: Value, prefix: Option<&str>, repeated: bool) -> Value {
    if !user_may_run(&decision) {
        return decision;
    }
    let rule = decision["rule"].as_str().unwrap_or_default();
    let how = run_themselves(prefix);
    let reason = if repeated {
        REFUSE_ASK_AGAIN.render(&[("rule", rule), ("how", &how)])
    } else {
        let covers = decision["covers"].as_str().unwrap_or_default();
        REFUSE_ASK.render(&[("rule", rule), ("covers", covers), ("how", &how)])
    };
    decision["reason"] = json!(reason);
    decision
}

/// `decision` for a command a skill runs while it loads, on a host that asks the user only at a
/// tool call: one a rule asks about stays refused, and the reason names that way to ask. Any
/// other decision is unchanged.
pub fn unasked_while_loading(mut decision: Value) -> Value {
    if decision["outcome"] == "ask" {
        let rule = decision["rule"].as_str().unwrap_or_default();
        decision["reason"] = json!(REFUSE_ASK_LOADING.render(&[("rule", rule)]));
    }
    decision
}

/// Whether the policy is on in resolved settings, where it is on unless a layer or the
/// project sets `safety.enabled` to false.
pub fn enabled(settings: &Value) -> bool {
    settings["safety"]["enabled"] == true
}

/// Whether the project asks that a safety hook which fails or times out stop the tool call:
/// `safety.hookFailure` is `closed`. Hooks are registered by the host, so this is a request
/// `craft doctor` checks and, with `--fail-closed`, sets up where the host has a switch.
pub fn fails_closed(settings: &Value) -> bool {
    settings["safety"]["hookFailure"] == "closed"
}

/// Whether the secret-file rule is in force: the policy is on, does not leave the rule out and
/// does not set it to `allow`.
pub fn guards_secret_files(settings: &Value) -> bool {
    enabled(settings) && builtin_outcome(settings, SECRET_RULE).is_some()
}

/// The outcome of built-in rule `id` under `settings`: its default unless `safety.outcomes`
/// sets another; `None` when the rule is left out or set to `allow`, which judges nothing.
fn builtin_outcome(settings: &Value, id: &str) -> Option<Outcome> {
    if disabled(settings, id) {
        return None;
    }
    let default = if ASKS.contains(&id) {
        Outcome::Ask
    } else {
        Outcome::Forbid
    };
    let outcome = Outcome::parse(&settings["safety"]["outcomes"][id]).unwrap_or(default);
    (outcome != Outcome::Allow).then_some(outcome)
}

/// Validate `safety`: `enabled`, `disables` naming built-in rules, `outcomes` setting a
/// built-in rule's outcome, `rules` and `deny` of the project's own, each an id, the leading
/// words of a command, an optional reason and, in `rules`, an outcome (`deny` forbids), and
/// `secretFiles`, each an id and a file pattern, and `hookFailure`, `open` or `closed`.
pub fn validate(safety: &Value) -> Result {
    let map = object(
        safety,
        &[
            "enabled",
            "disables",
            "outcomes",
            "rules",
            "deny",
            "secretFiles",
            "hookFailure",
        ],
        "safety",
    )?;
    if !map
        .get("hookFailure")
        .is_none_or(|value| value == "open" || value == "closed")
    {
        return Err("safety.hookFailure must be open or closed".into());
    }
    if let Some(patterns) = map.get("secretFiles") {
        validate_secret_files(patterns)?;
    }
    if !map.get("enabled").is_none_or(Value::is_boolean) {
        return Err("safety.enabled must be boolean".into());
    }
    let mut ids: Vec<&str> = RULES.iter().map(|(id, _)| *id).collect();
    if let Some(outcomes) = map.get("outcomes") {
        let outcomes = outcomes
            .as_object()
            .ok_or("safety.outcomes must be an object")?;
        for (id, outcome) in outcomes {
            if !ids.contains(&id.as_str()) {
                return Err(format!("safety.outcomes: unknown rule {id}"));
            }
            if Outcome::parse(outcome).is_none() {
                return Err(format!(
                    "safety.outcomes {id}: outcome must be allow, ask or forbid"
                ));
            }
        }
    }
    if let Some(disables) = map.get("disables") {
        let names = disables
            .as_array()
            .ok_or("safety.disables must be an array")?;
        for name in names {
            if !name.as_str().is_some_and(|name| ids.contains(&name)) {
                return Err(format!("safety.disables: unknown rule {name}"));
            }
        }
    }
    for (list, fields) in [
        ("deny", &["id", "command", "reason", "disabled"][..]),
        (
            "rules",
            &["id", "command", "outcome", "reason", "disabled"][..],
        ),
    ] {
        let Some(declared) = map.get(list) else {
            continue;
        };
        let rules = declared
            .as_array()
            .filter(|rules| rules.len() <= MAX_DENY)
            .ok_or_else(|| format!("safety.{list} must be an array of at most {MAX_DENY}"))?;
        for rule in rules {
            let rule = object(rule, fields, &format!("safety.{list} rule"))?;
            let id = rule
                .get("id")
                .and_then(Value::as_str)
                .filter(|id| kebab(id) && id.len() <= 64)
                .ok_or_else(|| format!("safety.{list} rule id must be kebab-case"))?;
            if ids.contains(&id) || id == UNREADABLE.0 {
                return Err(format!("duplicate safety rule id: {id}"));
            }
            ids.push(id);
            // An entry that only removes the rule of this id an earlier layer declared.
            match rule.get("disabled") {
                None | Some(Value::Bool(false)) => {}
                Some(Value::Bool(true)) if rule.len() == 2 => continue,
                Some(Value::Bool(true)) => {
                    return Err(format!(
                        "safety rule {id}: a disabled entry takes only its id"
                    ));
                }
                Some(_) => return Err(format!("safety rule {id}: disabled must be boolean")),
            }
            let words = rule.get("command").and_then(Value::as_array);
            let valid = words.is_some_and(|words| {
                (1..=MAX_WORDS).contains(&words.len())
                    && words.iter().all(|word| {
                        word.as_str().is_some_and(|word| {
                            !word.is_empty() && !word.contains(char::is_whitespace)
                        })
                    })
            });
            if !valid {
                return Err(format!(
                    "safety rule {id}: command must be 1..{MAX_WORDS} words without spaces"
                ));
            }
            if !rule
                .get("outcome")
                .is_none_or(|o| Outcome::parse(o).is_some())
            {
                return Err(format!(
                    "safety rule {id}: outcome must be allow, ask or forbid"
                ));
            }
            if !rule.get("reason").is_none_or(|reason| {
                reason.as_str().is_some_and(|reason| {
                    !reason.trim().is_empty() && reason.chars().count() <= MAX_REASON
                })
            }) {
                return Err(format!(
                    "safety rule {id}: reason must be text of at most {MAX_REASON} characters"
                ));
            }
        }
    }
    Ok(())
}

/// `safety.secretFiles`: at most [`secrets::MAX_DECLARED`] entries of a unique kebab-case id
/// and a pattern, or an id and `disabled` to remove the entry an earlier layer declared.
fn validate_secret_files(patterns: &Value) -> Result {
    let max = secrets::MAX_DECLARED;
    let entries = patterns
        .as_array()
        .filter(|entries| entries.len() <= max)
        .ok_or_else(|| format!("safety.secretFiles must be an array of at most {max}"))?;
    let mut ids = Vec::new();
    for entry in entries {
        let entry = object(
            entry,
            &["id", "pattern", "disabled"],
            "safety.secretFiles entry",
        )?;
        let id = entry
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| kebab(id) && id.len() <= 64)
            .ok_or("safety.secretFiles entry id must be kebab-case")?;
        if ids.contains(&id) {
            return Err(format!("duplicate safety.secretFiles id: {id}"));
        }
        ids.push(id);
        match entry.get("disabled") {
            None | Some(Value::Bool(false)) => {}
            Some(Value::Bool(true)) if entry.len() == 2 => continue,
            Some(Value::Bool(true)) => {
                return Err(format!(
                    "safety.secretFiles {id}: a disabled entry takes only its id"
                ));
            }
            Some(_) => {
                return Err(format!("safety.secretFiles {id}: disabled must be boolean"));
            }
        }
        let pattern = entry
            .get("pattern")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("safety.secretFiles {id}: pattern must be text"))?;
        if let Some(error) = secrets::pattern_error(pattern) {
            return Err(format!("safety.secretFiles {id}: pattern {error}"));
        }
    }
    Ok(())
}

fn disabled(settings: &Value, id: &str) -> bool {
    settings["safety"]["disables"]
        .as_array()
        .is_some_and(|names| names.iter().any(|name| name == id))
}

/// The project's own rules in force with their outcome: `rules` as declared, `deny` forbids.
fn project_rules(settings: &Value) -> impl Iterator<Item = (&Value, Outcome)> {
    let list = |name: &str| {
        settings["safety"][name]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|rule| !crate::layers::disabled(rule))
    };
    list("rules")
        .map(|rule| {
            let outcome = Outcome::parse(&rule["outcome"]).unwrap_or(Outcome::Forbid);
            (rule, outcome)
        })
        .chain(list("deny").map(|rule| (rule, Outcome::Forbid)))
}

/// What a project rule covers, in the words shown with its decision.
fn covers(rule: &Value) -> String {
    rule["reason"].as_str().map_or_else(
        || format!("commands starting with `{}`", words_of(rule).join(" ")),
        str::to_owned,
    )
}

/// The policy as `craft settings` shows it: whether it is on, each rule in force with where
/// it comes from, the built-in rules the project turned off and the secret-file patterns a
/// layer added.
pub fn listing(settings: &Value) -> Value {
    let mut rules: Vec<Value> = RULES
        .iter()
        .filter(|(id, _)| !disabled(settings, id))
        .map(|(id, covers)| {
            let outcome = builtin_outcome(settings, id).unwrap_or(Outcome::Allow);
            json!({"id": id, "source": "craft", "outcome": outcome.name(), "refuses": covers})
        })
        .collect();
    rules.extend(project_rules(settings).map(|(rule, outcome)| {
        json!({
            "id": rule["id"],
            "source": "project",
            "outcome": outcome.name(),
            "refuses": covers(rule),
        })
    }));
    let off: Vec<&str> = RULES
        .iter()
        .map(|(id, _)| *id)
        .filter(|id| disabled(settings, id))
        .collect();
    let patterns: Vec<Value> = settings["safety"]["secretFiles"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|entry| !crate::layers::disabled(entry))
        .map(|entry| json!({"id": entry["id"], "pattern": entry["pattern"], "source": "project"}))
        .collect();
    json!({
        "enabled": enabled(settings),
        "origin": "bundled",
        "rules": rules,
        "disabled": off,
        "secretFiles": patterns,
        "effect": "A matching rule forbids the call, asks the user first or allows it. `ask` hands the call to the user where the host lets a hook do so (Claude Code, Antigravity, Copilot CLI) and refuses it elsewhere, saying how you run it yourself; `allow` only passes the call to the host's own permissions. Approves nothing. A guardrail, not a security boundary.",
    })
}

/// `listing` for resolved settings (`settings`, `origins`, `entries`): the switch and each
/// declared rule name the layer they came from.
pub fn layered_listing(resolved: &Value) -> Value {
    let mut listing = listing(&resolved["settings"]);
    if let Some(origin) = resolved["origins"]["safety.enabled"].as_str() {
        listing["origin"] = json!(origin);
    }
    for rule in listing["rules"].as_array_mut().into_iter().flatten() {
        let layer = rule["id"].as_str().and_then(|id| {
            ["safety.rules", "safety.deny"]
                .iter()
                .find_map(|list| resolved["entries"][list][id].as_str())
        });
        if let Some(layer) = layer.filter(|_| rule["source"] == "project") {
            rule["source"] = json!(layer);
        }
    }
    let layers = &resolved["entries"]["safety.secretFiles"];
    for pattern in listing["secretFiles"].as_array_mut().into_iter().flatten() {
        if let Some(layer) = pattern["id"].as_str().and_then(|id| layers[id].as_str()) {
            pattern["source"] = json!(layer);
        }
    }
    listing
}

fn words_of(rule: &Value) -> Vec<&str> {
    rule["command"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect()
}

fn basename(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

/// The command a segment runs: leading variable assignments and wrapper words removed.
pub(crate) fn command(words: &[String]) -> &[String] {
    let mut rest = words;
    loop {
        match rest.first().map(String::as_str) {
            Some(word) if assignment(word) => rest = &rest[1..],
            Some(word) if WRAPPERS.contains(&basename(word)) => {
                rest = &rest[1..];
                // `env -i`, `time -p`, `exec -a name`: options belong to the wrapper.
                while rest.first().is_some_and(|word| word.starts_with('-')) {
                    rest = &rest[1..];
                }
            }
            _ => return rest,
        }
    }
}

fn assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty()
            && !name.starts_with(|c: char| c.is_ascii_digit())
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

/// A short option group holding `flag`, as `-f`, `-rf` or `-fd`; never a long option.
fn short(word: &str, flag: char) -> bool {
    word.strip_prefix('-')
        .is_some_and(|group| !group.starts_with('-') && group.contains(flag))
}

/// A path's segments with `.` and `..` resolved by name; `None` when it climbs above `/`.
fn normalized(path: &str) -> Option<Vec<&str>> {
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    Some(parts)
}

/// Where a delete target lies, by name alone: nothing is read from disk.
#[derive(Debug, PartialEq, Eq)]
enum Target {
    Inside,
    /// The project root, all of its content or its Git directory.
    Root,
    Outside,
    /// A variable or substitution, which is not expanded here.
    Unexpanded,
}

/// A Windows drive segment such as `C:`.
fn drive(segment: &str) -> bool {
    let bytes = segment.as_bytes();
    bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

/// `path` below `base`: the segments left, with drive letters compared without case.
fn below<'p>(path: &'p [&'p str], base: &[&str]) -> Option<&'p [&'p str]> {
    (path.len() >= base.len()
        && path
            .iter()
            .zip(base)
            .all(|(a, b)| a == b || drive(a) && a.eq_ignore_ascii_case(b)))
    .then(|| &path[base.len()..])
}

/// A segment that names everything in a directory: `*`, `.`, `.*` and the like.
fn everything(segment: &str) -> bool {
    segment.chars().all(|c| matches!(c, '*' | '.' | '?'))
}

fn target(place: &Place, word: &str) -> Target {
    if word.starts_with('~') {
        return Target::Outside;
    }
    if word.contains('$') || word.contains('`') {
        return Target::Unexpanded;
    }
    // A Windows drive or network path, with either separator; a bare drive (`D:`, `D:x`)
    // means that drive's own working directory, which is not known here.
    let windows = word.starts_with("\\\\") || word.get(..2).is_some_and(drive);
    let word = if windows {
        word.replace('\\', "/")
    } else {
        word.to_string()
    };
    let absolute = if word.starts_with('/') || word.get(2..3) == Some("/") && windows {
        word
    } else if windows {
        return Target::Outside;
    } else {
        format!("{}/{word}", place.cwd)
    };
    let Some(path) = normalized(&absolute) else {
        return Target::Outside;
    };
    for root in place.roots.iter().filter_map(|root| normalized(root)) {
        if let Some(rest) = below(&path, &root) {
            return match rest {
                [] | [".git"] => Target::Root,
                [all] if everything(all) => Target::Root,
                _ => Target::Inside,
            };
        }
    }
    // Strictly below a temporary directory: never the directory itself or all of it.
    let temporary = place
        .temp
        .iter()
        .filter_map(|temp| normalized(temp))
        .any(|temp| match below(&path, &temp) {
            None | Some([]) => false,
            Some([one]) => !everything(one),
            Some(_) => true,
        });
    if temporary {
        Target::Inside
    } else {
        Target::Outside
    }
}

fn recursive(word: &str) -> bool {
    word == "--recursive" || short(word, 'r') || short(word, 'R')
}

/// A built-in rule a command breaks and, for a delete refused only for a target the policy
/// cannot expand, that target as written.
type Broken = (&'static str, Option<String>);

/// The refusal for delete targets judged at `places`: outside the project or read from
/// `input` first, then a target holding a variable, then the project root unless `narrowed`.
fn verdict(places: &[(Target, &str)], input: bool, narrowed: bool) -> Option<Broken> {
    let found = |kind: Target| places.iter().find(|(place, _)| *place == kind);
    if input || found(Target::Outside).is_some() {
        Some(("delete-outside-project", None))
    } else if let Some((_, word)) = found(Target::Unexpanded) {
        Some(("delete-outside-project", Some((*word).to_string())))
    } else if found(Target::Root).is_some() && !narrowed {
        Some(("delete-project-root", None))
    } else {
        None
    }
}

/// A recursive `rm` judged by its targets; `input` adds targets read from standard input,
/// which are not known here.
fn delete(args: &[String], place: &Place, input: bool) -> Option<Broken> {
    let mut recursive = false;
    let mut targets = Vec::new();
    let mut options = true;
    for word in args {
        if options && word == "--" {
            options = false;
        } else if options && word.starts_with('-') && word.len() > 1 {
            recursive |= self::recursive(word);
        } else {
            targets.push(word.as_str());
        }
    }
    if !recursive {
        return None;
    }
    let places: Vec<(Target, &str)> = targets.iter().map(|t| (target(place, t), *t)).collect();
    verdict(&places, input, false)
}

fn git(args: &[String]) -> Option<&'static str> {
    let mut index = 0;
    while index < args.len() && args[index].starts_with('-') {
        if GIT_VALUE_OPTIONS.contains(&args[index].as_str()) {
            index += 1;
        }
        index += 1;
    }
    let (verb, rest) = args.get(index..)?.split_first()?;
    let has = |name: &str| rest.iter().any(|word| word == name);
    let whole_tree = || {
        rest.iter()
            .any(|word| matches!(word.as_str(), "." | ":/" | "*"))
    };
    match verb.as_str() {
        "push"
            if has("--force")
                || has("--mirror")
                || rest.iter().any(|word| short(word, 'f'))
                || rest
                    .iter()
                    .any(|word| word.starts_with('+') && word.len() > 1) =>
        {
            Some("force-push")
        }
        // `--delete`, `-d`, `--prune` or an empty source, as in `:branch`.
        "push" => (has("--delete")
            || has("--prune")
            || rest.iter().any(|word| short(word, 'd'))
            || rest
                .iter()
                .any(|word| word.starts_with(':') && word.len() > 1))
        .then_some("delete-remote-branch"),
        "reset" => has("--hard").then_some("discard-changes"),
        "checkout" => (whole_tree() || has("--force") || rest.iter().any(|w| short(w, 'f')))
            .then_some("discard-changes"),
        "restore" => (whole_tree() && (!has("--staged") && !has("-S") || has("--worktree")))
            .then_some("discard-changes"),
        "clean" => ((has("--force") || rest.iter().any(|w| short(w, 'f')))
            && !has("--dry-run")
            && !rest.iter().any(|w| short(w, 'n')))
        .then_some("discard-changes"),
        "stash" => rest
            .first()
            .is_some_and(|action| action == "drop" || action == "clear")
            .then_some("discard-changes"),
        _ => None,
    }
}

fn system(executable: &str, args: &[String]) -> bool {
    if SYSTEM.contains(&executable) || executable.starts_with("mkfs") {
        return true;
    }
    let positional = || args.iter().filter(|word| !word.starts_with('-'));
    match executable {
        "systemctl" | "service" | "launchctl" => {
            positional().any(|word| SERVICE_ACTIONS.contains(&word.as_str()))
                || (executable == "launchctl"
                    && positional()
                        .any(|word| matches!(word.as_str(), "unload" | "bootout" | "remove")))
        }
        // Without a device and a place, `mount` only lists.
        "mount" => positional().count() >= 2,
        "dd" => args.iter().any(|word| word.starts_with("of=/dev/")),
        _ => false,
    }
}

/// The command `xargs` runs, with the targets it appends from standard input.
fn xargs(args: &[String], place: &Place) -> Option<Broken> {
    let mut index = 0;
    while let Some(word) = args.get(index).filter(|word| word.starts_with('-')) {
        index += if XARGS_VALUE_OPTIONS.contains(&word.as_str()) {
            2
        } else {
            1
        };
    }
    let words = command(args.get(index..)?);
    match words.split_first() {
        Some((rm, args)) if basename(rm) == "rm" => delete(args, place, true),
        _ => builtin(words, place),
    }
}

/// `find … -delete`, or `-exec rm -r`, judged by the places the search starts from: one
/// outside the project, or the project root with nothing narrowing what is matched.
fn find(args: &[String], place: &Place) -> Option<Broken> {
    let mut index = 0;
    while let Some(word) = args.get(index) {
        match word.as_str() {
            "-H" | "-L" | "-P" => index += 1,
            "-D" => index += 2,
            word if word.starts_with("-O") => index += 1,
            _ => break,
        }
    }
    let rest = args.get(index..).unwrap_or_default();
    let starts: Vec<&str> = rest
        .iter()
        .map(String::as_str)
        .take_while(|word| !word.starts_with('-') && !matches!(*word, "(" | "!"))
        .collect();
    let expression = &rest[starts.len()..];
    let mut deletes = false;
    let mut at = 0;
    while at < expression.len() {
        match expression[at].as_str() {
            "-delete" => deletes = true,
            "-exec" | "-execdir" | "-ok" | "-okdir" => {
                let end = expression[at + 1..]
                    .iter()
                    .position(|word| matches!(word.as_str(), ";" | "\\;" | "\\" | "+"))
                    .map_or(expression.len(), |end| at + 1 + end);
                let run = command(&expression[at + 1..end]);
                deletes |= run.split_first().is_some_and(|(rm, args)| {
                    basename(rm) == "rm" && args.iter().any(|word| recursive(word))
                });
                at = end;
            }
            _ => {}
        }
        at += 1;
    }
    if !deletes {
        return None;
    }
    let narrowed = expression
        .iter()
        .any(|word| FIND_TESTS.contains(&word.as_str()));
    let starts = if starts.is_empty() { vec!["."] } else { starts };
    let places: Vec<(Target, &str)> = starts
        .iter()
        .map(|start| (target(place, start), *start))
        .collect();
    verdict(&places, false, narrowed)
}

/// The built-in rule one command segment breaks, if any.
fn builtin(words: &[String], place: &Place) -> Option<Broken> {
    let (executable, args) = words.split_first()?;
    let executable = basename(executable);
    match executable {
        "rm" => delete(args, place, false),
        "xargs" => xargs(args, place),
        "find" => find(args, place),
        "git" => git(args).map(|id| (id, None)),
        _ if system(executable, args) => Some(("system-administration", None)),
        _ => outward::rule(executable, args).map(|id| (id, None)),
    }
}

/// Why a shell command is refused, said to the model.
const REFUSE_COMMAND: Template = Template {
    id: "safety.refuse-command",
    slots: &["rule", "refuses"],
    source: include_str!("../text/safety/refuse-command.txt"),
};

/// Why a command a rule asks about is refused where the host cannot hand it to the user.
const REFUSE_ASK: Template = Template {
    id: "safety.refuse-ask",
    slots: &["rule", "covers", "how"],
    source: include_str!("../text/safety/refuse-ask.txt"),
};

/// Why a command a rule asks about that deletes at an unexpanded target is refused where the
/// host cannot ask the user, who is not told to run it either.
const REFUSE_ASK_UNEXPANDED: Template = Template {
    id: "safety.refuse-ask-unexpanded",
    slots: &["rule", "target"],
    source: include_str!("../text/safety/refuse-ask-unexpanded.txt"),
};

/// Why the same command is refused again in a session, where the host cannot ask the user.
const REFUSE_ASK_AGAIN: Template = Template {
    id: "safety.refuse-ask-again",
    slots: &["rule", "how"],
    source: include_str!("../text/safety/refuse-ask-again.txt"),
};

/// Why a command a rule asks about is refused while a skill loads, where only a tool call can
/// be handed to the user.
const REFUSE_ASK_LOADING: Template = Template {
    id: "safety.refuse-ask-loading",
    slots: &["rule"],
    source: include_str!("../text/safety/refuse-ask-loading.txt"),
};

/// The question shown to the user where the host hands a command a rule asks about to them.
const ASK_COMMAND: Template = Template {
    id: "safety.ask-command",
    slots: &["rule", "covers"],
    source: include_str!("../text/safety/ask-command.txt"),
};

/// Why a secret file stays out of the model's context, said to the model.
const REFUSE_SECRET: Template = Template {
    id: "safety.refuse-secret",
    slots: &["file", "rule"],
    source: include_str!("../text/safety/refuse-secret.txt"),
};

/// The question shown to the user where the host hands a secret read to them.
const ASK_SECRET: Template = Template {
    id: "safety.ask-secret",
    slots: &["file", "rule"],
    source: include_str!("../text/safety/ask-secret.txt"),
};

/// Why a recursive delete of a target holding a variable is refused, said to the model.
const REFUSE_UNEXPANDED: Template = Template {
    id: "safety.refuse-unexpanded",
    slots: &["rule", "target"],
    source: include_str!("../text/safety/refuse-unexpanded.txt"),
};

pub(crate) const TEMPLATES: [&Template; 9] = [
    &REFUSE_COMMAND,
    &REFUSE_ASK,
    &REFUSE_ASK_AGAIN,
    &REFUSE_ASK_LOADING,
    &REFUSE_ASK_UNEXPANDED,
    &ASK_COMMAND,
    &REFUSE_UNEXPANDED,
    &REFUSE_SECRET,
    &ASK_SECRET,
];

/// The most characters of a delete target repeated in a refusal.
const MAX_TARGET: usize = 120;

/// The rule a command or read matches, with its outcome and what it covers; a secret read
/// names the file, a delete refused for a target the policy cannot expand names the target.
struct Verdict {
    rule: String,
    outcome: Outcome,
    covers: String,
    secret: Option<String>,
    target: Option<String>,
}

impl Verdict {
    fn new(rule: &str, outcome: Outcome, covers: &str) -> Self {
        Self {
            rule: rule.to_owned(),
            outcome,
            covers: covers.to_owned(),
            secret: None,
            target: None,
        }
    }

    /// `allow`, or `deny` with the rule, its outcome and the reason the model reads. A rule
    /// that asks also carries `ask`: the words shown to the user where the host can hand the
    /// call to them; elsewhere the call is refused with the reason.
    fn decision(&self) -> Value {
        let rule = self.rule.as_str();
        let asks = self.outcome == Outcome::Ask;
        let (reason, ask) = if let Some(file) = &self.secret {
            let values = [("file", file.as_str()), ("rule", rule)];
            (REFUSE_SECRET.render(&values), ASK_SECRET.render(&values))
        } else {
            let how = run_themselves(None);
            let values = [
                ("rule", rule),
                ("covers", self.covers.as_str()),
                ("how", &how),
            ];
            let reason = match &self.target {
                Some(target) => {
                    let target: String = target.chars().take(MAX_TARGET).collect();
                    REFUSE_UNEXPANDED.render(&[("rule", rule), ("target", &target)])
                }
                None if asks => REFUSE_ASK.render(&values),
                None => REFUSE_COMMAND.render(&[("rule", rule), ("refuses", &self.covers)]),
            };
            // The person sees the target the policy could not expand, as the model does.
            let covers = match &self.target {
                Some(target) => format!(
                    "a recursive delete of `{}`, whose variable the policy does not expand",
                    target.chars().take(MAX_TARGET).collect::<String>()
                ),
                None => self.covers.clone(),
            };
            (
                reason,
                ASK_COMMAND.render(&[("rule", rule), ("covers", &covers)]),
            )
        };
        match self.outcome {
            Outcome::Allow => json!({"decision": "allow"}),
            outcome => {
                let mut decision = json!({
                    "decision": "deny",
                    "outcome": outcome.name(),
                    "rule": rule,
                    "reason": reason,
                });
                if let Some(file) = &self.secret {
                    decision["file"] = json!(file);
                }
                if asks {
                    if self.secret.is_none() && self.target.is_none() {
                        decision["covers"] = json!(self.covers);
                    }
                    decision["ask"] = json!(ask);
                }
                decision
            }
        }
    }
}

/// What built-in rule `id` covers, in the words shown with its decision.
fn builtin_covers(id: &str) -> &'static str {
    RULES
        .iter()
        .find(|(known, _)| *known == id)
        .map_or("", |(_, covers)| covers)
}

/// Whether `words` start with the leading words of project `rule`, the executable by name.
fn matches(rule: &Value, words: &[String]) -> bool {
    let prefix = words_of(rule);
    !prefix.is_empty()
        && words.len() >= prefix.len()
        && basename(&words[0]) == prefix[0]
        && words[1..prefix.len()]
            .iter()
            .zip(&prefix[1..])
            .all(|(word, expected)| word == expected)
}

/// The rule one command matches. A built-in rule that forbids the command stands: only
/// `outcomes` or `disables`, which name it, relax it. Otherwise the project's own rules speak
/// first, the most specific match winning and the stricter on a tie, so an `allow` rule passes
/// a command a broader rule or a built-in one that asks would stop. Then the built-in command
/// rules, then a shell read of a secret file.
fn judged(
    settings: &Value,
    place: &Place,
    patterns: &secrets::Declared,
    words: &[String],
) -> Option<Verdict> {
    let builtin = builtin(words, place).and_then(|(id, target)| {
        let outcome = builtin_outcome(settings, id)?;
        Some(Verdict {
            target,
            ..Verdict::new(id, outcome, builtin_covers(id))
        })
    });
    if builtin
        .as_ref()
        .is_some_and(|found| found.outcome == Outcome::Forbid)
    {
        return builtin;
    }
    if let Some((rule, outcome)) = project_rules(settings)
        .filter(|(rule, _)| matches(rule, words))
        .max_by_key(|(rule, outcome)| (words_of(rule).len(), *outcome))
    {
        let id = rule["id"].as_str().unwrap_or_default();
        return Some(Verdict::new(id, outcome, &covers(rule)));
    }
    if builtin.is_some() {
        return builtin;
    }
    let outcome = builtin_outcome(settings, SECRET_RULE)?;
    let file = patterns.shell_read(words)?;
    Some(Verdict {
        secret: Some(file.to_owned()),
        ..Verdict::new(SECRET_RULE, outcome, "")
    })
}

/// The first file or search filter a tool call names that reaches secret files by the
/// built-in names; [`declared_secret`] adds the patterns a layer declared.
pub fn named_secret<'a>(files: &[&'a str], filters: &[&'a str]) -> Option<&'a str> {
    declared(&secrets::Declared::default(), files, filters)
}

/// The first file or search filter a tool call names that reaches secret files by the
/// built-in names or a pattern `settings` declare.
pub fn declared_secret<'a>(
    settings: &Value,
    files: &[&'a str],
    filters: &[&'a str],
) -> Option<&'a str> {
    declared(&secrets::Declared::of(settings), files, filters)
}

fn declared<'a>(
    patterns: &secrets::Declared,
    files: &[&'a str],
    filters: &[&'a str],
) -> Option<&'a str> {
    patterns.named(files, filters)
}

/// The decision for a tool call that reads, searches or rewrites `secret`, a file or filter
/// [`named_secret`] found: the secret-file rule's outcome while it is in force, else `allow`.
pub fn read_decision(settings: &Value, secret: &str) -> Value {
    if !enabled(settings) {
        return json!({"decision": "allow"});
    }
    match builtin_outcome(settings, SECRET_RULE) {
        None => json!({"decision": "allow"}),
        Some(outcome) => Verdict {
            secret: Some(secret.to_owned()),
            ..Verdict::new(SECRET_RULE, outcome, "")
        }
        .decision(),
    }
}

/// The secret file a command a rule asks about reads, also where a command rule spoke before
/// the secret-file rule was asked. `None` where the project lets the file be read.
fn secret_read(
    settings: &Value,
    patterns: &secrets::Declared,
    words: &[String],
    found: &Verdict,
) -> Option<String> {
    if found.outcome != Outcome::Ask {
        return None;
    }
    builtin_outcome(settings, SECRET_RULE)?;
    patterns.shell_read(words).map(str::to_owned)
}

/// The first word of `words` holding a variable or substitution, which is not expanded here.
fn variable(words: &[String]) -> Option<&str> {
    words
        .iter()
        .map(String::as_str)
        .find(|word| word.contains(['$', '`']))
}

/// Whether `words` delete recursively, themselves or through a command that runs `rm` (`sudo`,
/// `xargs`, `find -exec`): broader than the rules judge, as it only holds advice back.
fn deletes(words: &[String]) -> bool {
    let removes = words
        .iter()
        .position(|word| basename(word) == "rm")
        .is_some_and(|at| words[at + 1..].iter().any(|word| recursive(word)));
    let named = |name: &str| words.iter().any(|word| basename(word) == name);
    removes || named("find") && (named("-delete") || named("rm"))
}

/// The decision for one shell command run at `place`: `allow`, or `deny` with the rule, its
/// outcome and a reason, and `ask` where the rule asks the user first. Every command the
/// script runs is judged and the strictest outcome wins. With the policy off every command is
/// allowed.
pub fn decision(settings: &Value, place: &Place, shell: &str) -> Value {
    if !enabled(settings) {
        return json!({"decision": "allow"});
    }
    let patterns = secrets::Declared::of(settings);
    let mut strictest: Option<Verdict> = None;
    let mut secret: Option<String> = None;
    // Where the script last moved to a directory it names by a variable, and the unexpanded
    // word a recursive delete depends on.
    let mut moved: Option<String> = None;
    let mut unexpanded: Option<String> = None;
    let too_deep = walk(shell, &mut |words| {
        let words = command(words);
        if matches!(words.first().map(String::as_str), Some("cd" | "pushd")) {
            moved = variable(words).map(str::to_owned);
        } else if unexpanded.is_none() && deletes(words) {
            unexpanded = variable(words).map(str::to_owned).or_else(|| moved.clone());
        }
        let Some(found) = judged(settings, place, &patterns, words) else {
            return false;
        };
        if secret.is_none() {
            secret = secret_read(settings, &patterns, words, &found);
        }
        let forbids = found.outcome == Outcome::Forbid;
        if strictest
            .as_ref()
            .is_none_or(|held| found.outcome > held.outcome)
        {
            strictest = Some(found);
        }
        forbids
    });
    match strictest {
        Some(found) if found.outcome == Outcome::Forbid => found.decision(),
        _ if too_deep => Verdict::new(UNREADABLE.0, Outcome::Forbid, UNREADABLE.1).decision(),
        Some(found) => {
            let mut decision = found.decision();
            let reason = if found.outcome != Outcome::Ask {
                None
            } else if let Some(target) = unexpanded {
                let target: String = target.chars().take(MAX_TARGET).collect();
                Some(json!(
                    REFUSE_ASK_UNEXPANDED.render(&[("rule", &found.rule), ("target", &target)])
                ))
            } else {
                secret.map(|file| read_decision(settings, &file)["reason"].clone())
            };
            if let (Some(reason), Some(fields)) = (reason, decision.as_object_mut()) {
                fields.insert("reason".into(), reason);
                fields.remove("covers");
            }
            decision
        }
        None => json!({"decision": "allow"}),
    }
}

#[cfg(test)]
mod tests;
