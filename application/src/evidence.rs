//! Project Intelligence over one repository: the opt-in `craft project-evidence` command,
//! bounded refresh and background warming of its store, lookups and citation verification.
use crate::failure::Failure;
use crate::telemetry::Recorder;
use craft_engine::hash;
use craft_platform::{
    files,
    providers::{self, ACTIVE, extract, for_path},
    repository::{
        Inventory, database_guard, database_guard_within, database_reader_within, eligible, now,
        read_source, refresh_guard_within,
    },
    state,
    store::{Query, Store},
};
use serde_json::{Value, json};
use std::{
    path::Path,
    time::{Duration, Instant},
};

pub(crate) mod budget;
pub(crate) mod members;

pub fn run(operation: &str, input: &Value) -> Result<Value, Failure> {
    if operation == "warm" {
        return warm(Path::new(input["root"].as_str().ok_or("root is required")?));
    }
    let mut budget = if operation == "refresh" {
        Some(budget::Budget::from_input(input)?)
    } else {
        None
    };
    let root = state::canonical_root(Path::new(input["root"].as_str().ok_or("root is required")?))?;
    let expected = state::shared(&root, "intelligence", true)?.join("project.sqlite");
    let database = input["database"]
        .as_str()
        .map(Path::new)
        .unwrap_or(&expected);
    if database != expected {
        return Err("database must belong to the selected worktree shared state".into());
    }
    let _guard = database_guard(database)?;
    let mut store = Store::open(database)?;
    match operation {
        "status" => Ok(store.status()?),
        "backup" => {
            let backup = database.with_extension("sqlite.backup");
            let _backup_guard = database_guard(&backup)?;
            store.backup(&backup)?;
            Ok(json!({"backup":backup,"coverage":store.status()?}))
        }
        "rebuild" => {
            store.clear()?;
            Ok(json!({"cleared":true,"next":"refresh","coverage":store.status()?}))
        }
        "query" => {
            store.index()?;
            let text = |name: &str| {
                input
                    .get(name)
                    .map(|value| value.as_str().ok_or(format!("{name} must be a string")))
                    .transpose()
            };
            let source = input
                .get("sourcePath")
                .map(|value| {
                    value
                        .as_str()
                        .ok_or("sourcePath must be a relative source path")
                })
                .transpose()?;
            let (kind, under) = (text("kind")?, text("under")?);
            let mut result = store.query(&Query {
                field: input["field"].as_str().unwrap_or("name"),
                value: input["value"].as_str().ok_or("query value required")?,
                after: input["after"].as_str().unwrap_or(""),
                limit: input["limit"].as_u64().unwrap_or(30) as usize,
                source,
                kinds: kind.as_slice(),
                under: under.as_slice(),
            })?;
            let excerpt = input["excerpt"] == true;
            if input["verify"] == true || excerpt {
                verify(&root, &mut result, excerpt)?;
            }
            result["scope"] = json!(root);
            Ok(result)
        }
        "refresh" => {
            let budget = budget.as_mut().unwrap();
            let result = refresh(&root, &mut store, budget, &|_| true, &mut |_, _| {})?;
            // A bounded refresh is asked for by itself: what it stored can be queried.
            store.index()?;
            Ok(result)
        }
        _ => Err("unknown evidence operation".into()),
    }
}

/// Extraction time one warming chunk spends before it releases the store to a waiting lookup.
const WARM_CHUNK_MS: u64 = 250;
/// The same once the fill holds more than [`LOOKUP_ROWS`]: every lookup is then told the index
/// is not ready, and each chunk lists the whole project again.
const FILL_CHUNK_MS: u64 = 2_000;
/// How long warming waits for a store another process holds, and how long it runs at most.
const WARM_WAIT: Duration = Duration::from_secs(2);
const WARM_LIMIT: Duration = Duration::from_secs(60);

/// Refresh the store in short chunks until nothing is deferred, releasing it between chunks so
/// a prompt-time lookup takes its turn. Started in the background when a session starts, so
/// the first lookup finds a warm index instead of indexing within its own short budget.
pub fn warm(root: &Path) -> Result<Value, Failure> {
    warm_within(root, WARM_CHUNK_MS, FILL_CHUNK_MS, WARM_LIMIT)
}

fn warm_within(
    root: &Path,
    chunk_ms: u64,
    fill_ms: u64,
    limit: Duration,
) -> Result<Value, Failure> {
    let root = state::canonical_root(root)?;
    if !craft_engine::contracts::evidence_enabled(&crate::project::configuration(&root)?)? {
        return Ok(json!({"warmed": false, "reason": "disabled", "chunks": 0}));
    }
    let database = state::shared(&root, "intelligence", true)?.join("project.sqlite");
    let started = Instant::now();
    let (mut chunks, mut deferred, mut reason) = (0u64, None, "complete");
    // One connection for the whole warm-up: closing the last connection of a write-ahead
    // store copies its log into the database and syncs it, a cost per chunk when each chunk
    // opens its own. Only the lock is released between chunks.
    let mut opened: Option<Store> = None;
    loop {
        // A project removed while warming is not recreated by taking the store's lock.
        if !root.is_dir() || !database.parent().is_some_and(Path::is_dir) {
            reason = "removed";
            break;
        }
        let Ok(guard) = database_guard_within(&database, WARM_WAIT) else {
            // Leaving a fill would leave a store no lookup can use.
            if opened.as_ref().is_some_and(|store| !store.indexed()) && started.elapsed() < limit {
                continue;
            }
            reason = "busy";
            break;
        };
        let store = match &mut opened {
            Some(store) => store,
            None => opened.insert(Store::open(&database)?),
        };
        store.resume_fill(LOOKUP_ROWS)?;
        let short = store.indexed() || store.rows()? <= LOOKUP_ROWS;
        let chunk = if short { chunk_ms } else { fill_ms };
        let mut budget = budget::Budget::from_input(&json!({"maxDurationMs": chunk}))?;
        let result = refresh(&root, store, &mut budget, &|_| true, &mut |_, _| {})?;
        chunks += 1;
        deferred = result["deferred"].as_u64();
        if deferred == Some(0) {
            break;
        }
        if started.elapsed() >= limit {
            // Lookups answer from what is stored and say what is missing.
            store.index()?;
            reason = "time";
            break;
        }
        drop(guard);
        // Let a lookup waiting on the store take it before the next chunk.
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(
        json!({"warmed": deferred == Some(0), "reason": reason, "chunks": chunks, "deferred": deferred,
        "wallTimeMs": started.elapsed().as_millis()}),
    )
}

/// Rows for which any lookup makes the indexes itself: about 100 ms of work. More would
/// outlast a search hook, and would slow the rest of the fill down, so that store counts as
/// not ready until the warm-up, an explicit refresh or a complete `locate` ends its fill.
const LOOKUP_ROWS: i64 = if cfg!(test) { 200 } else { 40_000 };

/// The store a lookup reads, current as of its refresh, with the lock that keeps it so.
pub(crate) struct Current {
    pub store: Store,
    pub refreshed: Value,
    _guard: std::fs::File,
}

/// Open the store for a lookup and bring it up to date within `refresh_ms`. Over an unchanged
/// tree, lookups share the store: each checks it under the shared lock and reads it there. A
/// lookup whose check finds something to write waits for its turn to refresh, then checks
/// again, since the refresh before it may have written the same change; only if one is still
/// needed does it take the store alone to write. Every wait together is bounded by `wait`.
pub(crate) fn current(
    root: &Path,
    database: &Path,
    wait: Duration,
    refresh_ms: u64,
    observe: &mut dyn FnMut(&str, bool),
) -> Result<Current, Failure> {
    let deadline = Instant::now() + wait;
    let budget = || budget::Budget::from_input(&json!({"maxDurationMs": refresh_ms}));
    // The turn to refresh, taken after a check finds something to write, and the store's
    // generation that check saw.
    let (mut turn, mut stale_at) = (None, None);
    loop {
        let reader =
            database_reader_within(database, deadline.saturating_duration_since(Instant::now()))?;
        let opened = Store::open_reader(database)?;
        let generation = opened.as_ref().map(Store::generation).transpose()?;
        // With the turn and no refresh written since the check, this lookup writes. Otherwise
        // the turn goes back at once and the lookup checks again beside the others.
        if turn.is_none() || generation != stale_at {
            drop(turn.take());
            if let Some(mut store) = opened {
                let mut seen = Vec::new();
                let checked = refresh(
                    root,
                    &mut store,
                    &mut budget()?,
                    &|_| false,
                    &mut |path, unread| seen.push((path.to_string(), unread)),
                );
                match checked {
                    Ok(refreshed) => {
                        for (path, unread) in &seen {
                            observe(path, *unread);
                        }
                        return Ok(Current {
                            store,
                            refreshed,
                            _guard: reader,
                        });
                    }
                    Err(_) if store.needs_writing() => {}
                    Err(error) => return Err(error),
                }
            }
            stale_at = generation;
            drop(reader);
            let left = deadline.saturating_duration_since(Instant::now());
            turn = Some(refresh_guard_within(database, left)?);
            continue;
        }
        drop(opened);
        drop(reader);
        let left = deadline.saturating_duration_since(Instant::now());
        let writer = database_guard_within(database, left)?;
        let mut store = Store::open(database)?;
        // An asked lookup ends a complete fill whatever its size: where no warm-up runs, as
        // outside Git, nothing else would.
        let asked = refresh_ms >= crate::question::REFRESH_MS;
        let ends = |rows: i64| asked || rows <= LOOKUP_ROWS;
        let refreshed = refresh(root, &mut store, &mut budget()?, &ends, observe)?;
        if !store.indexed() {
            if store.rows()? > LOOKUP_ROWS {
                return Err(craft_platform::Error::busy(
                    "project evidence is busy: the index is still being built",
                )
                .into());
            }
            store.index()?;
        }
        return Ok(Current {
            store,
            refreshed,
            _guard: writer,
        });
    }
}

/// What one complete refresh found, for the later lookups of the same event: each reads the
/// store as that refresh left it instead of checking every source of the project again.
pub(crate) struct Refreshed {
    database: std::path::PathBuf,
    generation: i64,
    report: Value,
    /// Each path `observe` saw, in order.
    observed: Vec<(String, bool)>,
}

/// [`current`], or the store as `earlier` left it when nothing has written it since. A refresh
/// that deferred sources is not kept, so the next lookup continues it.
pub(crate) fn current_since(
    earlier: &mut Option<Refreshed>,
    root: &Path,
    database: &Path,
    wait: Duration,
    refresh_ms: u64,
    observe: &mut dyn FnMut(&str, bool),
) -> Result<Current, Failure> {
    if let Some(kept) = earlier.take().filter(|kept| kept.database == database) {
        let guard = database_reader_within(database, wait)?;
        if let Some(store) = Store::open_reader(database)?
            && store.generation()? == kept.generation
        {
            for (path, unread) in &kept.observed {
                observe(path, *unread);
            }
            let refreshed = kept.report.clone();
            *earlier = Some(kept);
            return Ok(Current {
                store,
                refreshed,
                _guard: guard,
            });
        }
    }
    let mut observed = Vec::new();
    let current = current(root, database, wait, refresh_ms, &mut |path, unread| {
        observed.push((path.to_string(), unread));
    })?;
    for (path, unread) in &observed {
        observe(path, *unread);
    }
    if current.refreshed["deferred"] == 0 {
        *earlier = Some(Refreshed {
            database: database.to_path_buf(),
            generation: current.store.generation()?,
            report: current.refreshed.clone(),
            observed,
        });
    }
    Ok(current)
}

/// One bounded refresh of the store from the root's inventory. `observe` sees each inventoried
/// path outside the consumer's exclusions, eligible or not, before it is read (`false`), and
/// again (`true`) when it is left unread as data its provider does not index. `index` says
/// whether to make the indexes a fill leaves out, given the stored rows, once nothing is left.
pub(crate) fn refresh(
    root: &Path,
    store: &mut Store,
    budget: &mut budget::Budget,
    index: &dyn Fn(i64) -> bool,
    observe: &mut dyn FnMut(&str, bool),
) -> Result<Value, Failure> {
    let mut reasons = std::collections::BTreeMap::<&str, u64>::new();
    let started = Instant::now();
    // Where the wall time goes, so a slow platform can be diagnosed from one refresh.
    let mut phases = Phases::default();
    let exclusions =
        craft_engine::contracts::evidence_exclusions(&crate::project::configuration(root)?)?;
    let secrets = crate::project::secret_files(root);
    let epoch = phases.time(Phase::Store, || store.begin_inventory())?;
    // After the inventory has read the sources, so their providers are not scanned again.
    let retired = phases.time(Phase::Store, || store.retain_providers(&ACTIVE))?;
    let mut inventory = phases.time(Phase::Inventory, || Inventory::start(root, &exclusions))?;
    phases.time(Phase::Store, || store.begin_batch())?;
    let (mut files, mut reused, mut changed, mut failed, mut bytes, mut deferred) =
        (0u64, 0u64, 0u64, 0u64, 0u64, 0u64);
    let mut unread = 0u64;
    let mut excluded = 0u64;
    let mut listed = std::collections::VecDeque::new();
    loop {
        if listed.is_empty() {
            listed = list(root, &mut inventory, &exclusions, &secrets, &mut phases)?;
        }
        let Some(Listed {
            path,
            skipped,
            eligible,
            stamp,
        }) = listed.pop_front()
        else {
            break;
        };
        if !skipped {
            observe(&path, false);
        }
        if !eligible {
            continue;
        }
        if skipped {
            excluded += 1;
            continue;
        }
        // Git's tracked inventory includes deleted files; completion retires them.
        let Some((size, stamp)) = stamp.transpose()?.flatten() else {
            continue;
        };
        if providers::data(&path, size) {
            observe(&path, true);
            continue;
        }
        let provider = for_path(&path).ok_or("eligible source has no provider")?;
        files += 1;
        if let Some(stamp) = &stamp
            && phases.time(Phase::Store, || store.reuse_stamped(&path, provider, stamp))
        {
            reused += 1;
            unread += 1;
            continue;
        }
        let stamp = stamp.as_deref();
        // A spent budget defers every source still to extract. One the store holds no
        // outcome for has nothing to reuse either, so it is deferred without being read:
        // the rest of a large project costs a bounded refresh no file reads.
        if let Some(reason) = budget.spent(started.elapsed())
            && !phases.time(Phase::Store, || store.holds(&path, provider))
        {
            store.defer(&path, provider, epoch)?;
            *reasons.entry(reason).or_default() += 1;
            deferred += 1;
            continue;
        }
        let observed_at = now();
        let content = match phases.time(Phase::Read, || read_source(root, &path)) {
            Ok(content) => content,
            Err(error) => {
                store.fail(
                    &path,
                    provider,
                    "",
                    &error.to_string(),
                    &observed_at,
                    epoch,
                    None,
                )?;
                failed += 1;
                continue;
            }
        };
        bytes += content.len() as u64;
        let digest = phases.time(Phase::Read, || hash(&content));
        if phases.time(Phase::Store, || {
            store.reuse(&path, provider, &digest, stamp)
        })? {
            reused += 1;
            continue;
        }
        // A store opened to read stops here: changed content needs extracting and writing.
        store.writable()?;
        if let Err(reason) = budget.start(content.len() as u64, started.elapsed()) {
            store.defer(&path, provider, epoch)?;
            *reasons.entry(reason).or_default() += 1;
            deferred += 1;
            continue;
        }
        match phases.time(Phase::Extract, || extract(&path, &content)) {
            Ok(extraction) => {
                if !budget.accept(&extraction)? {
                    store.defer(&path, provider, epoch)?;
                    *reasons.entry("maxOutputBytes").or_default() += 1;
                    deferred += 1;
                    continue;
                }
                phases.time(Phase::Store, || {
                    store.replace(&extraction, &observed_at, epoch, stamp)
                })?;
                changed += 1;
            }
            Err(error) => {
                store.fail(&path, provider, &digest, &error, &observed_at, epoch, stamp)?;
                failed += 1;
            }
        }
    }
    phases.time(Phase::Store, || store.commit_batch())?;
    let removed = phases.time(Phase::Store, || {
        store.finish_inventory(epoch, &inventory.describe(), &exclusions, excluded)
    })?;
    // Nothing is left to extract, so a fill ends here; a bounded refresh leaves the choice to
    // its caller, which knows whether the rest follows.
    if deferred == 0 && index(store.rows()?) {
        phases.time(Phase::Store, || store.index())?;
    }
    Ok(
        json!({"coverage":store.status()?,"files":files,"reused":reused,"reusedUnread":unread,"changed":changed,"failed":failed,"removed":removed,"excluded":excluded,
            "deferred":deferred,"deferredByLimit":reasons,"extractionAttempts":budget.attempted,
            "extractionBytes":budget.bytes,"outputBytes":budget.output_bytes,
            "retiredSources":retired,"bytesScanned":bytes,"wallTimeMs":started.elapsed().as_millis(),
            "phasesMs":phases.report(),"scope":root}),
    )
}

/// Paths listed before their metadata is read together. A source is still read after its
/// metadata, so one written in between is stored with a stamp its next check does not match.
const LISTED: usize = 4096;

/// One inventoried path, with its metadata when the refresh considers it as a source.
struct Listed {
    path: String,
    skipped: bool,
    eligible: bool,
    stamp: Option<std::io::Result<Option<files::Stamp>>>,
}

/// The next inventoried paths, none once the inventory is complete.
fn list(
    root: &Path,
    inventory: &mut Inventory,
    exclusions: &[String],
    secrets: &craft_engine::safety::secrets::Declared,
    phases: &mut Phases,
) -> Result<std::collections::VecDeque<Listed>, Failure> {
    let mut listed = std::collections::VecDeque::new();
    phases.time(Phase::Inventory, || -> Result<(), Failure> {
        while listed.len() < LISTED
            && let Some(path) = inventory.next_path()?
        {
            listed.push_back(Listed {
                skipped: craft_engine::contracts::excluded(&path, exclusions),
                eligible: eligible(&path, secrets),
                stamp: None,
                path,
            });
        }
        Ok(())
    })?;
    let considered = |entry: &Listed| entry.eligible && !entry.skipped;
    let paths: Vec<&str> = listed
        .iter()
        .filter(|entry| considered(entry))
        .map(|entry| entry.path.as_str())
        .collect();
    let stamps = phases.time(Phase::Metadata, || files::stamps(root, &paths));
    for (entry, stamp) in listed
        .iter_mut()
        .filter(|entry| considered(entry))
        .zip(stamps)
    {
        entry.stamp = Some(stamp);
    }
    Ok(listed)
}

#[derive(Clone, Copy)]
enum Phase {
    /// Listing sources: Git's tracked and untracked files, or a directory walk.
    Inventory,
    /// Whether an inventoried source still exists, and its metadata stamp.
    Metadata,
    /// Reading and hashing source content.
    Read,
    Extract,
    /// The evidence database.
    Store,
}

#[derive(Default)]
struct Phases([std::time::Duration; 5]);

impl Phases {
    fn time<T>(&mut self, phase: Phase, work: impl FnOnce() -> T) -> T {
        let started = Instant::now();
        let result = work();
        self.0[phase as usize] += started.elapsed();
        result
    }

    /// Milliseconds per phase, to a tenth.
    fn report(&self) -> Value {
        let ms = |phase: Phase| (self.0[phase as usize].as_secs_f64() * 10_000.0).round() / 10.0;
        json!({"inventory": ms(Phase::Inventory), "metadata": ms(Phase::Metadata),
            "read": ms(Phase::Read), "extract": ms(Phase::Extract), "store": ms(Phase::Store)})
    }
}

/// Rehash each cited source once and mark it verified or stale. A row from a verified source
/// spanning several lines gains its `endLine`; with `excerpt` it also carries its trimmed
/// first line. Stale sources give neither.
pub(crate) fn verify(root: &Path, result: &mut Value, excerpt: bool) -> Result<(), Failure> {
    let checked_at = now();
    let mut current = std::collections::HashMap::new();
    let sources = result["sources"]
        .as_object_mut()
        .ok_or("invalid query sources")?;
    for (path, source) in sources.iter_mut() {
        let content = read_source(root, path)
            .ok()
            .filter(|bytes| source["hash"].as_str() == Some(hash(bytes).as_str()));
        source["verification"] = json!(if content.is_some() {
            "verified-selected-source"
        } else {
            "stale-or-unavailable"
        });
        source["verifiedAt"] = json!(checked_at);
        if let Some(content) = content {
            current.insert(path.clone(), content);
        }
    }
    for row in result["results"]
        .as_array_mut()
        .ok_or("invalid query results")?
    {
        let (Some(content), Some(line), Some(start), Some(end)) = (
            row["path"].as_str().and_then(|path| current.get(path)),
            row["line"].as_u64(),
            row["startByte"].as_u64(),
            row["endByte"].as_u64(),
        ) else {
            continue;
        };
        let (start, end) = (start as usize, end as usize);
        if let Some(span) = content.get(start..end) {
            let lines = span.iter().filter(|&&b| b == b'\n').count() as u64;
            if lines > 0 {
                row["endLine"] = json!(line + lines);
            }
        }
        if excerpt {
            row["excerpt"] = json!(craft_engine::values::line_excerpt(
                content,
                start,
                EXCERPT_CHARS
            ));
        }
    }
    Ok(())
}

/// Longest excerpt, in characters; a longer line is cut and marked with `…`.
const EXCERPT_CHARS: usize = 160;

const OPERATIONS: &[&str] = &[
    "version", "refresh", "warm", "status", "query", "backup", "rebuild",
];
const USAGE: &str = "project-evidence version|refresh|warm|status|query|backup|rebuild --enable --root <directory> [--member <id>=<absolute-root> ...] [--field id|name|path|target --value <exact-value> --kind <kind> --under <directory> --source <relative-path> --limit 30 --after <id> --verify --excerpt] [--max-files N --max-bytes N --max-output-bytes N --max-duration-ms N] [--json]";

/// What `project-evidence --help` prints.
pub fn usage() -> String {
    format!("{USAGE}\n")
}

/// `craft project-evidence <operation> ...`: explicit opt-in Project Intelligence. Without
/// `--enable` nothing is read or written. Exits 0, or 1 with `CODE: message` on stderr.
pub fn main(args: &[String]) -> i32 {
    let (code, stdout, stderr, export) = command(args);
    print!("{stdout}");
    eprint!("{stderr}");
    Recorder::deliver(export);
    code
}

fn command(args: &[String]) -> (i32, String, String, Option<Value>) {
    if args.is_empty() || args.iter().any(|arg| arg == "--help") {
        return (0, usage(), String::new(), None);
    }
    let root = args
        .iter()
        .position(|arg| arg == "--root")
        .and_then(|index| args.get(index + 1))
        .filter(|value| !value.starts_with("--"));
    if let Err(failure) = crate::project::given_root(root.map(String::as_str)) {
        return (2, String::new(), format!("{}\n", failure.message), None);
    }
    let mut export = None;
    let (json, result) = match request(args) {
        Ok((json, None)) => (
            json,
            Ok(json!({"enabled": false, "reason": "Project evidence is disabled"})),
        ),
        Ok((json, Some((operation, input)))) => {
            let root = input["root"].as_str().unwrap_or(".");
            let mut recorder = Recorder::open(Path::new(root), None, None);
            let command = recorder.start("cli.command", None);
            let result = crate::project_evidence(&operation, &input);
            match &result {
                Ok(_) => recorder.complete(
                    command,
                    serde_json::Map::from_iter([("command".into(), json!("project-evidence"))]),
                    None,
                ),
                Err(failure) => recorder.complete(
                    command,
                    serde_json::Map::from_iter([
                        ("command".into(), json!("project-evidence")),
                        ("failedAt".into(), json!("run")),
                    ]),
                    Some(failure.code("INVALID_INPUT")),
                ),
            }
            export = recorder.finish();
            (
                json,
                result.map_err(|failure| format!("INVALID_INPUT: {}", failure.message)),
            )
        }
        Err(message) => (false, Err(format!("PROJECT_EVIDENCE_ERROR: {message}"))),
    };
    match result {
        Ok(result) => (0, render(&result, json), String::new(), export),
        Err(message) => (1, String::new(), format!("{message}\n"), export),
    }
}

/// Whether `--json` was given, and the native operation with its input when enabled.
type Request = (bool, Option<(String, Value)>);

fn request(args: &[String]) -> Result<Request, Failure> {
    let (operation, mut rest) = (args[0].clone(), args[1..].iter());
    let (mut options, mut members, mut flags) = (serde_json::Map::new(), Vec::new(), Vec::new());
    const VALUES: &[&str] = &[
        "--root",
        "--field",
        "--value",
        "--limit",
        "--after",
        "--source",
        "--kind",
        "--under",
        "--max-files",
        "--max-bytes",
        "--max-output-bytes",
        "--max-duration-ms",
    ];
    while let Some(key) = rest.next() {
        let key = key.as_str();
        if matches!(key, "--enable" | "--verify" | "--excerpt" | "--json") {
            flags.push(key);
        } else if key == "--member"
            && let Some(value) = rest.next()
        {
            match value.split_once('=') {
                Some((id, root)) if !id.is_empty() => members.push(json!({"id": id, "root": root})),
                _ => return Err("member must be id=absolute-root".into()),
            }
        } else if VALUES.contains(&key)
            && let Some(value) = rest.next()
        {
            options.insert(key[2..].to_string(), json!(value));
        } else {
            return Err(format!("unknown or incomplete option: {key}").into());
        }
    }
    let number = |name: &str| {
        options
            .get(name)
            .and_then(Value::as_str)
            .map(|text| crate::discovery::number(text).as_f64())
    };
    let integral = |value: Option<f64>, max: f64| {
        value.filter(|n| n.fract() == 0.0 && (1.0..=max).contains(n))
    };
    let limit = match number("limit") {
        None => 30.0,
        given => integral(given.flatten(), 200.0).ok_or("limit must be between 1 and 200")?,
    };
    let mut input = serde_json::Map::new();
    if !members.is_empty() {
        input.insert("members".into(), Value::Array(members));
    }
    for (flag, field) in [
        ("max-files", "maxFiles"),
        ("max-bytes", "maxBytes"),
        ("max-output-bytes", "maxOutputBytes"),
        ("max-duration-ms", "maxDurationMs"),
    ] {
        if let Some(value) = number(flag) {
            let value = integral(value, 9_007_199_254_740_991.0)
                .ok_or(format!("{flag} must be a positive safe integer"))?;
            input.insert(field.into(), json!(value as u64));
        }
    }
    for (option, field) in [
        ("source", "sourcePath"),
        ("field", "field"),
        ("value", "value"),
        ("after", "after"),
        ("kind", "kind"),
        ("under", "under"),
    ] {
        if let Some(value) = options.get(option) {
            input.insert(field.into(), value.clone());
        }
    }
    input.insert("limit".into(), json!(limit as u64));
    input.insert("verify".into(), json!(flags.contains(&"--verify")));
    input.insert("excerpt".into(), json!(flags.contains(&"--excerpt")));
    let json = flags.contains(&"--json");
    if !flags.contains(&"--enable") {
        return Ok((json, None));
    }
    if !OPERATIONS.contains(&operation.as_str()) {
        return Err("unknown project evidence operation".into());
    }
    let root = crate::project::resolve_root(options.get("root").and_then(Value::as_str));
    input.insert("root".into(), json!(root.to_string_lossy()));
    Ok((json, Some((operation, Value::Object(input)))))
}

/// Text view: one header per source, one line per row with its enclosing declaration and a
/// mark on rows matched by name only, and match counts to narrow a truncated query.
pub(crate) fn render(result: &Value, json: bool) -> String {
    let Some(rows) = result["results"].as_array().filter(|_| !json) else {
        return if json {
            format!("{result}\n")
        } else {
            format!(
                "{}\n",
                serde_json::to_string_pretty(result).expect("JSON values serialize")
            )
        };
    };
    let shown = crate::render::shown;
    let coverage = &result["coverage"];
    let matches = &result["matches"];
    let mut text = format!(
        "{} result(s){}{}; {}; inventory {}\n",
        rows.len(),
        matches["total"]
            .as_u64()
            .map(|total| format!(" of {total}"))
            .unwrap_or_default(),
        result["kind"]
            .as_str()
            .map(|kind| format!(" of kind {kind}"))
            .unwrap_or_default(),
        shown(&coverage["freshness"]),
        if coverage["inventoryComplete"] == true {
            "complete"
        } else {
            "partial"
        }
    );
    let counts = |value: &Value| {
        value
            .as_object()
            .map(|counts| {
                counts
                    .iter()
                    .map(|(key, count)| format!("{key} {}", shown(count)))
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default()
    };
    if matches.is_object() {
        text.push_str(&format!(
            "by kind: {}\nunder {}: {}\n",
            counts(&matches["kinds"]),
            match matches["under"].as_str() {
                Some("") | None => ".",
                Some(under) => under,
            },
            counts(&matches["directories"])
        ));
    }
    let mut current = None;
    for row in rows {
        let path = row["path"].as_str().unwrap_or_default();
        if current != Some(path) {
            current = Some(path);
            let verification = result["sources"][path]["verification"]
                .as_str()
                .unwrap_or("stored-snapshot");
            text.push_str(&format!("{path} [{verification}]\n"));
        }
        text.push_str(&format!(
            "  {}:{} ",
            shown(&row["line"]),
            shown(&row["column"])
        ));
        // A kind filter is stated once in the header.
        if result["kind"].is_null() {
            text.push_str(&format!("{} ", shown(&row["kind"])));
        }
        text.push_str(&shown(&row["name"]));
        if let Some(end) = row["endLine"].as_u64() {
            text.push_str(&format!(" (lines {}-{end})", shown(&row["line"])));
        }
        if let Some(target) = row["target"]
            .as_str()
            .filter(|t| Some(*t) != row["name"].as_str())
        {
            text.push_str(&format!(" -> {target}"));
        }
        let container = &row["container"];
        if container.is_object() {
            text.push_str(&format!(
                " in {} {}:{}",
                shown(&container["kind"]),
                shown(&container["name"]),
                shown(&container["line"])
            ));
        }
        // A row that only spells the name may mean another declaration of it.
        if row["basis"] == "name" {
            text.push_str(" [by name]");
        }
        text.push('\n');
        if let Some(excerpt) = row["excerpt"].as_str() {
            text.push_str(&format!("    | {excerpt}\n"));
        }
    }
    if let Some(after) = result["continuation"].as_str() {
        text.push_str(&format!("Continue with --after {after}\n"));
    }
    text
}

#[cfg(test)]
mod command_tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|arg| arg.to_string()).collect()
    }

    #[test]
    fn numbers_follow_javascript_number_and_bounds() {
        let input = |limit: &str| {
            request(&args(&["query", "--enable", "--limit", limit]))
                .map(|(_, request)| request.unwrap().1)
        };
        assert_eq!(input(" 0x10 ").unwrap()["limit"], 16);
        assert_eq!(input("1e2").unwrap()["limit"], 100);
        for invalid in ["", "0", "201", "2.5", "abc", "Infinity"] {
            assert_eq!(
                input(invalid).unwrap_err().message,
                "limit must be between 1 and 200"
            );
        }
        let budget = |value: &str| request(&args(&["refresh", "--enable", "--max-files", value]));
        assert_eq!(
            budget("9007199254740991").unwrap().1.unwrap().1["maxFiles"],
            9_007_199_254_740_991u64
        );
        assert_eq!(
            budget("9007199254740992").unwrap_err().message,
            "max-files must be a positive safe integer"
        );
    }

    #[test]
    fn disabled_access_names_no_operation_and_reads_nothing() {
        let (json, enabled) = request(&args(&["bogus", "--root", "/missing", "--json"])).unwrap();
        assert!(json && enabled.is_none());
        assert_eq!(
            request(&args(&["bogus", "--enable"])).unwrap_err().message,
            "unknown project evidence operation"
        );
        let (code, stdout, stderr, _) = command(&args(&["status"]));
        assert_eq!((code, stderr.as_str()), (0, ""));
        assert_eq!(
            serde_json::from_str::<Value>(&stdout).unwrap()["enabled"],
            false
        );
    }

    #[test]
    fn options_are_validated_before_access() {
        for (list, message) in [
            (
                &["query", "--binary", "/x"][..],
                "unknown or incomplete option: --binary",
            ),
            (
                &["query", "--limit"][..],
                "unknown or incomplete option: --limit",
            ),
            (
                &["query", "--member"][..],
                "unknown or incomplete option: --member",
            ),
            (
                &["query", "--member", "=x"][..],
                "member must be id=absolute-root",
            ),
        ] {
            let (code, stdout, stderr, _) = command(&args(list));
            assert_eq!((code, stdout.as_str()), (1, ""));
            assert_eq!(stderr, format!("PROJECT_EVIDENCE_ERROR: {message}\n"));
        }
        let (_, request) = request(&args(&[
            "query", "--enable", "--member", "a=b=c", "--verify",
        ]))
        .unwrap();
        let input = request.unwrap().1;
        assert_eq!(input["members"], json!([{"id": "a", "root": "b=c"}]));
        assert_eq!(input["verify"], true);
        assert!(Path::new(input["root"].as_str().unwrap()).is_absolute());
    }

    #[test]
    fn query_results_render_grouped_by_source_with_containers() {
        let result = json!({"results": [
                {"path": "a.java", "line": 2, "column": 8, "kind": "java:declares-method", "name": "go", "endLine": 4},
                {"path": "a.java", "line": 3, "column": 5, "basis": "name", "kind": "java:invokes-syntax", "name": "ping", "target": "ping",
                    "container": {"kind": "java:declares-method", "name": "go", "line": 2}, "excerpt": "ping();"},
                {"path": "b.js", "line": 1, "column": 1, "kind": "js:imports", "name": "x", "target": "./x.js"}],
            "sources": {"a.java": {"verification": "verified-selected-source"}, "b.js": {}},
            "matches": {"total": 9, "kinds": {"java:invokes-syntax": 8, "js:imports": 1}, "under": "", "directories": {"a.java": 8, "b.js": 1}},
            "coverage": {"freshness": "stored-snapshot", "inventoryComplete": false}, "continuation": "next"});
        assert_eq!(
            render(&result, false),
            "3 result(s) of 9; stored-snapshot; inventory partial
by kind: java:invokes-syntax 8, js:imports 1
under .: a.java 8, b.js 1
a.java [verified-selected-source]
  2:8 java:declares-method go (lines 2-4)
  3:5 java:invokes-syntax ping in java:declares-method go:2 [by name]
    | ping();
b.js [stored-snapshot]
  1:1 js:imports x -> ./x.js
Continue with --after next
"
        );
        assert_eq!(render(&result, true), format!("{result}\n"));
    }

    #[test]
    fn later_lookups_of_one_event_reuse_its_refresh_until_the_store_changes() {
        let directory =
            std::env::temp_dir().join(format!("craft-evidence-since-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let root = state::canonical_root(&directory).unwrap();
        let database = state::shared(&root, "intelligence", true)
            .unwrap()
            .join("project.sqlite");
        std::fs::write(root.join("a.js"), "function a() {}\n").unwrap();
        let wait = Duration::from_secs(5);
        let look = |earlier: &mut Option<Refreshed>, refresh_ms| {
            let mut seen = Vec::new();
            let current = current_since(
                earlier,
                &root,
                &database,
                wait,
                refresh_ms,
                &mut |path, _| seen.push(path.to_string()),
            )
            .unwrap();
            (seen, current.refreshed["files"].as_u64().unwrap())
        };
        let mut earlier = None;
        assert_eq!(look(&mut earlier, 5_000), (vec!["a.js".to_string()], 1));
        // The next lookup sees the same paths without checking the project again.
        std::fs::write(root.join("b.js"), "function b() {}\n").unwrap();
        assert_eq!(look(&mut earlier, 5_000), (vec!["a.js".to_string()], 1));
        // Another process refreshed the store since: this lookup checks the project itself.
        assert_eq!(look(&mut None, 5_000).1, 2);
        assert_eq!(look(&mut earlier, 5_000).1, 2);
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn a_lookup_during_a_large_fill_is_not_ready_and_the_warm_up_ends_the_fill() {
        let directory =
            std::env::temp_dir().join(format!("craft-evidence-fill-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let root = state::canonical_root(&directory).unwrap();
        let database = state::shared(&root, "intelligence", true)
            .unwrap()
            .join("project.sqlite");
        let functions = |prefix: &str| -> String {
            (0..300)
                .map(|n| format!("function {prefix}{n}() {{}}\n"))
                .collect()
        };
        std::fs::write(root.join("a.js"), functions("a")).unwrap();
        std::fs::write(root.join("b.js"), functions("b")).unwrap();
        // A chunk stored one source and left the other.
        let fill = || {
            let mut store = Store::open(&database).unwrap();
            store.clear().unwrap();
            let mut budget = budget::Budget::from_input(&json!({"maxFiles": 1})).unwrap();
            let left = refresh(&root, &mut store, &mut budget, &|_| true, &mut |_, _| {}).unwrap();
            assert_eq!(
                (&left["changed"], &left["deferred"]),
                (&json!(1), &json!(1))
            );
            assert!(!store.indexed());
        };
        let wait = Duration::from_secs(5);
        let look = |refresh_ms| current(&root, &database, wait, refresh_ms, &mut |_, _| {});
        fill();
        // More rows are stored than a lookup indexes: the caller hears the index is busy, also
        // when a stored source changed or went, which must not make the indexes either.
        std::fs::write(root.join("a.js"), functions("changed")).unwrap();
        let refused = look(1_000).err().unwrap();
        std::fs::remove_file(root.join("a.js")).unwrap();
        assert!(look(1_000).is_err());
        std::fs::write(root.join("a.js"), functions("a")).unwrap();
        assert!(refused.message.contains("busy"), "{}", refused.message);
        assert!(Store::open_reader(&database).unwrap().is_none());
        // One asked for by itself ends a complete fill and answers.
        let found = look(5_000).unwrap();
        assert!(found.store.indexed());
        assert_eq!(found.store.status().unwrap()["evidence"], 600);
        drop(found);

        fill();
        let stopped = warm_within(&root, 1, 1, Duration::ZERO).unwrap();
        assert_eq!(stopped["reason"], "time", "{stopped}");
        let store = Store::open_reader(&database).unwrap();
        assert!(store.is_some(), "what a stopped warm-up stored is indexed");
        drop(store);
        // That store has more rows than a lookup indexes, so the next warm-up keeps it answering.
        fill();
        Store::open(&database).unwrap().index().unwrap();
        warm_within(&root, 1, 1, Duration::ZERO).unwrap();
        assert!(Store::open_reader(&database).unwrap().is_some());
        fill();
        assert_eq!(warm(&root).unwrap()["warmed"], true);
        assert!(Store::open_reader(&database).unwrap().is_some());
        std::fs::remove_dir_all(&directory).unwrap();
    }
}
