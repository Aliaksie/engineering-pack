//! The project a command or hook works on: its root, its Git checkouts, effective settings
//! with value origins, private state placement and the current worker budget.
use crate::failure::Failure;
use crate::telemetry::{Operation, Recorder, now_ms, observe};
use craft_engine::layers::{self, Layer, team};
use craft_engine::{contracts, values, workers};
use craft_platform::{documents, files, state};
use serde_json::{Map, Value, json};
use std::path::{Component, Path, PathBuf};

pub fn preference_file() -> PathBuf {
    std::env::home_dir()
        .unwrap_or_default()
        .join(".config")
        .join("craft")
        .join("preferences.json")
}

fn document(read: Result<Value, documents::DocumentError>) -> Result<Value, Failure> {
    let mut value = read?;
    values::normalize_numbers(&mut value);
    Ok(value)
}

/// The validated project configuration, for commands that read it without settings.
pub fn configuration(root: &Path) -> Result<Value, Failure> {
    let project = document(documents::project(root))?;
    contracts::validate_project(&project)?;
    Ok(project)
}

pub fn input(file: &Path) -> Result<Value, Failure> {
    document(documents::input(file))
}

/// `input` recorded as an `input.loaded` child operation of `parent`.
pub(crate) fn read_input(
    recorder: &mut Recorder,
    parent: &Operation,
    file: &str,
) -> Result<Value, Failure> {
    observe(
        recorder,
        "input.loaded",
        parent,
        "INVALID_INPUT",
        Map::new(),
        |_, _| {
            input(Path::new(file)).map_err(|mut failure| {
                // An agent may pass the document itself where its file is expected.
                if file.trim_start().starts_with(['{', '[']) {
                    failure.message = "expected the path of a JSON file, got JSON text: write it to a file and pass its path".into();
                    failure
                } else if std::fs::symlink_metadata(file).is_err() {
                    failure.about(&format!("cannot read {file}"))
                } else {
                    failure
                }
            })
        },
    )
}

/// `path.resolve`: absolute against the working directory, with `.` and `..` removed lexically.
pub(crate) fn absolute(path: &str) -> PathBuf {
    let joined = std::env::current_dir().unwrap_or_default().join(path);
    let mut resolved = PathBuf::new();
    for component in joined.components() {
        match component {
            Component::ParentDir => {
                resolved.pop();
            }
            Component::CurDir => {}
            other => resolved.push(other),
        }
    }
    resolved
}

/// The nearest ancestor (at most 30 levels) with project configuration or a Git entry,
/// else the directory itself.
pub(crate) fn project_root(cwd: &Path) -> PathBuf {
    let mut directory = cwd;
    for _ in 0..30 {
        if directory.join(".craft/project.json").exists() || directory.join(".git").exists() {
            return directory.to_path_buf();
        }
        match directory.parent() {
            Some(parent) => directory = parent,
            None => break,
        }
    }
    cwd.to_path_buf()
}

/// A `--root` given on the command line must name an existing directory. Without this a
/// command would answer for an empty project (no standards, no plans) with success, and no
/// command creates its root. Checked before anything is recorded, so a refused root is never
/// written to.
pub(crate) fn given_root(given: Option<&str>) -> Result<(), Failure> {
    let Some(root) = given else { return Ok(()) };
    match std::fs::metadata(absolute(root)) {
        Ok(metadata) if metadata.is_dir() => Ok(()),
        Ok(_) => Err(format!("--root {root}: not a directory").into()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Err(format!("--root {root}: no such directory").into())
        }
        Err(error) => Err(format!("--root {root}: {error}").into()),
    }
}

/// The project a command works on: `--root` as given, which may name a folder inside a
/// repository on purpose; without it, the project the current directory is in, as a hook
/// finds it, so a command run from a subfolder never keeps state of its own there.
pub(crate) fn resolve_root(given: Option<&str>) -> PathBuf {
    match given {
        Some(root) => absolute(root),
        None => project_root(&absolute(".")),
    }
}

/// One Git checkout of a project: its own, or a member repository of a workspace.
pub(crate) struct Checkout {
    pub(crate) directory: PathBuf,
    /// The member's folder as files are named from the workspace root (`api/`); empty for
    /// the project's own checkout.
    pub(crate) folder: String,
    /// Where `directory` lies beneath the top of its checkout, as Git prints it (`web/` or
    /// empty). Git names changed files from the top; a project whose root is a folder below
    /// it reads them from its own root.
    pub(crate) prefix: String,
}

/// The checkouts `root` reads changes from: its own when Git knows it, otherwise its member
/// repositories; none for a plain folder.
pub(crate) fn checkouts(root: &Path) -> Vec<Checkout> {
    let own = |prefix| Checkout {
        directory: root.to_owned(),
        folder: String::new(),
        prefix,
    };
    if std::fs::symlink_metadata(root.join(".git")).is_ok() {
        return vec![own(String::new())];
    }
    // Asked only when `root` is not the top itself.
    let below = craft_platform::process::git(root, &["rev-parse", "--show-prefix"], 4096)
        .ok()
        .flatten()
        .and_then(|output| String::from_utf8(output).ok());
    if let Some(prefix) = below {
        return vec![own(prefix.trim_end().to_owned())];
    }
    crate::conventions::repositories(root)
        .into_iter()
        .map(|member| Checkout {
            directory: root.join(&member),
            folder: format!("{member}/"),
            prefix: String::new(),
        })
        .collect()
}

/// Paths in the form `stateLocation` reports them; failures are reported, not raised.
fn state_location(root: &Path) -> Value {
    let located =
        state::canonical_root(root).and_then(|canonical| state::location(&canonical, None));
    match located {
        Ok(location) => json!({
            "directory": location.directory.to_string_lossy(),
            "scope": "workspace-local",
            "formatVersion": 4,
        }),
        Err(reason) => json!({ "status": "unavailable", "reason": reason.to_string() }),
    }
}

/// Where the organization's configuration is read from: the file `CRAFT_ORGANIZATION_CONFIG`
/// names (an empty value means none), else the location an administrator manages on this
/// platform. `None` when there is none to read.
pub fn organization_file() -> Result<Option<PathBuf>, Failure> {
    match std::env::var_os(ORGANIZATION_VARIABLE) {
        Some(path) if path.is_empty() => Ok(None),
        Some(path) => {
            let path = PathBuf::from(path);
            match path.is_absolute() {
                true => Ok(Some(path)),
                false => Err(format!("{ORGANIZATION_VARIABLE} must be an absolute path").into()),
            }
        }
        None => Ok(managed_file()),
    }
}

pub const ORGANIZATION_VARIABLE: &str = "CRAFT_ORGANIZATION_CONFIG";

#[cfg(target_os = "macos")]
fn managed_file() -> Option<PathBuf> {
    Some(PathBuf::from(
        "/Library/Application Support/Craft/organization.json",
    ))
}

/// Windows has no default: its shared data folder lets any account create the file, and
/// ownership cannot be checked there, so the organization names the file explicitly.
#[cfg(windows)]
fn managed_file() -> Option<PathBuf> {
    None
}

#[cfg(not(any(target_os = "macos", windows)))]
fn managed_file() -> Option<PathBuf> {
    Some(PathBuf::from("/etc/craft/organization.json"))
}

/// The layer files of a request: `None` reads the default location of each.
#[derive(Clone, Copy, Default)]
pub struct Sources<'a> {
    pub organization: Option<&'a Path>,
    pub preferences: Option<&'a Path>,
}

pub struct Settings<'a> {
    pub preferences: Option<&'a Path>,
    pub organization: Option<&'a Path>,
    pub overrides: Value,
    /// Fresh worker observations and the session they must belong to.
    pub workers: Option<(Value, Option<&'a str>)>,
}

/// A baseline layer as read: its file, when there is one to read, and its document.
struct Read {
    origin: &'static str,
    file: Option<PathBuf>,
    document: Value,
    /// Fields of the file this build does not know and left out.
    ignored: Vec<String>,
    /// The organization configuration the project committed, when there is one.
    pin: Option<Pin>,
    /// The team layer's source, revision and digest, as the project pins them.
    adopted: Option<Value>,
}

/// `.craft/organization.json` beside the organization layer.
enum Pin {
    /// The machine has no organization file: the pin is the layer.
    InUse,
    /// The machine's file is the layer; whether the pin holds the same document.
    Beside { file: PathBuf, matches: bool },
}

impl Read {
    fn label(&self) -> String {
        let file = self.file.as_deref().unwrap_or(Path::new(""));
        match self.pin {
            Some(Pin::InUse) => format!("{} layer (pinned) {}", self.origin, file.display()),
            _ => format!("{} layer {}", self.origin, file.display()),
        }
    }

    fn summary(&self, history: &Map<String, Value>) -> Value {
        let state = match &self.file {
            _ if matches!(self.pin, Some(Pin::InUse)) => "pinned",
            None => "none",
            Some(_) if self.adopted.is_some() => "loaded",
            Some(file) if fs_exists(file) => "loaded",
            Some(_) => "absent",
        };
        let mut summary = json!({
            "name": self.origin,
            "file": self.file.as_ref().map(|file| file.to_string_lossy()),
            "state": state,
            "values": layers::contributed(history, self.origin),
        });
        if !self.ignored.is_empty() {
            summary["ignored"] = json!(self.ignored);
        }
        if let Some(adopted) = &self.adopted {
            summary["baseline"] = adopted.clone();
        }
        if let Some(Pin::Beside { file, matches }) = &self.pin {
            summary["pin"] = json!({
                "file": file.to_string_lossy(),
                "state": if *matches { "matches" } else { "differs" },
            });
        }
        summary
    }
}

fn fs_exists(file: &Path) -> bool {
    std::fs::symlink_metadata(file).is_ok()
}

/// The organization configuration a project commits so that CI and teammates without the
/// machine's file get the same layer.
pub fn pin_file(root: &Path) -> PathBuf {
    root.join(".craft").join("organization.json")
}

/// The organization, team and user layers, earliest first; the team layer is read once the
/// project file is valid (`team`). A file that cannot be read or parsed is an error naming the
/// layer and the file. The organization layer is the machine's file where it exists, else the
/// project's pin; with both, the pin is only compared with it.
fn baseline(root: &Path, sources: Sources) -> Result<[Read; 3], Failure> {
    let organization = match sources.organization {
        Some(file) => Some(file.to_path_buf()),
        None => organization_file()?,
    };
    let user = sources
        .preferences
        .map_or_else(preference_file, Path::to_path_buf);
    let mut layers = [
        Read {
            origin: "organization",
            file: organization,
            document: json!({}),
            ignored: Vec::new(),
            pin: None,
            adopted: None,
        },
        Read {
            origin: team::ORIGIN,
            file: None,
            document: json!({}),
            ignored: Vec::new(),
            pin: None,
            adopted: None,
        },
        Read {
            origin: "user",
            file: Some(user),
            document: json!({}),
            ignored: Vec::new(),
            pin: None,
            adopted: None,
        },
    ];
    let mut machine = None;
    for layer in &mut layers {
        let Some(file) = &layer.file else { continue };
        let read = match layer.origin {
            "organization" => documents::organization(file),
            _ => documents::preferences(file),
        };
        let read = document(read).map_err(|error| error.about(&layer.label()))?;
        (layer.document, layer.ignored) = layers::known(&read);
        if layer.origin == "organization" && fs_exists(file) {
            machine = Some(read);
        }
    }
    let pin = pin_file(root);
    let label = || format!("organization layer (pinned) {}", pin.display());
    let pinned = match documents::organization_pin(root) {
        Ok(Some(read)) => Some(document(Ok(read)).map_err(|error| error.about(&label()))?),
        Ok(None) => None,
        Err(error) => return Err(Failure::from(error).about(&label())),
    };
    let organization = &mut layers[0];
    match (pinned, machine) {
        (Some(pinned), Some(machine)) => {
            let matches = same_document(&machine, &pinned);
            organization.pin = Some(Pin::Beside { file: pin, matches });
        }
        (Some(pinned), None) => {
            (organization.document, organization.ignored) = layers::known(&pinned);
            organization.file = Some(pin);
            organization.pin = Some(Pin::InUse);
        }
        (None, _) => {}
    }
    Ok(layers)
}

/// The team layer the project pins: the content kept in `.craft/baseline/`, used only when it
/// hashes to the pinned digest. Missing or changed content is an error naming the layer, so a
/// partly updated baseline never applies; nothing is fetched to repair it.
/// Returns the project with the skills the layer declares joined to its own, and their names.
fn team(root: &Path, project: Value, layer: &mut Read) -> Result<(Value, Vec<String>), Failure> {
    let Some(pin) = team::pin(&project)? else {
        return Ok((project, Vec::new()));
    };
    let folder = root.join(team::FOLDER);
    layer.file = Some(folder.join(team::LAYER_FILE));
    let label = format!("team layer {}", folder.display());
    let recover = "restore .craft/baseline from version control, or review and adopt the pin again with `craft baseline`";
    let files = craft_platform::baseline::kept(root)
        .map_err(|error| Failure::from(error).about(&label))?
        .ok_or_else(|| {
            format!(
                "{label}: content missing; the project pins {} from {}: {recover}",
                pin.digest, pin.source
            )
        })?;
    let digest = team::digest(&files);
    if digest != pin.digest {
        return Err(format!(
            "{label}: content hashes to {digest}, not the pinned {}; none of it is used: {recover}",
            pin.digest
        )
        .into());
    }
    let read = match files.iter().find(|(path, _)| path == team::LAYER_FILE) {
        Some((_, bytes)) => serde_json::from_slice(bytes)
            .map_err(|error| format!("{label}: {} is not JSON: {error}", team::LAYER_FILE))?,
        None => json!({}),
    };
    let (known, ignored) = layers::known(&read);
    let adopted = json!({
        "source": pin.source,
        "revision": pin.revision,
        "digest": pin.digest,
    });
    let (joined, document, names) =
        team::declared(&project, &known).map_err(|error| format!("{label}: {error}"))?;
    (layer.document, layer.ignored, layer.adopted) = (document, ignored, Some(adopted));
    Ok((joined, names))
}

fn project_file(root: &Path) -> PathBuf {
    root.join(".craft").join("project.json")
}

/// What `resolve` adds beneath the organization layer.
#[derive(Clone, Copy, PartialEq)]
enum Detect {
    /// The standards the project's own files state, while it declares none.
    Conventions,
    /// The same for a host hook, which runs on every event: what Git was asked is kept in
    /// the project's state. A command a person runs writes no state for it.
    Kept,
    /// Nothing: the settings as the files of the layers declare them.
    Nothing,
}

fn resolve(
    root: &Path,
    sources: Sources,
    overrides: &Value,
    explain: bool,
    detect: Detect,
) -> Result<(Value, [Read; 3]), Failure> {
    let named = |error: Failure| error.about(&project_file(root).to_string_lossy());
    let project = document(documents::project(root)).map_err(named)?;
    resolve_project(root, project, sources, overrides, explain, detect)
}

/// `resolve` over a project document already read.
fn resolve_project(
    root: &Path,
    project: Value,
    sources: Sources,
    overrides: &Value,
    explain: bool,
    detect: Detect,
) -> Result<(Value, [Read; 3]), Failure> {
    let named = |error: Failure| error.about(&project_file(root).to_string_lossy());
    let mut baseline = baseline(root, sources)?;
    // The catalog files are read only once the project names them validly.
    contracts::validate_project(&project).map_err(|error| named(error.into()))?;
    let (project, team_skills) = team(root, project, &mut baseline[1])?;
    let catalogs = contracts::anchor_catalogs(&project)
        .into_iter()
        .map(|path| {
            let document = document(documents::anchor_catalog(root, &path))?;
            Ok((path, document))
        })
        .collect::<Result<Vec<_>, Failure>>()?;
    // Only the front matter of declared skills: the host lists and loads the skill itself.
    let skills = craft_engine::skills::declared_files(&project)
        .into_iter()
        .map(|path| {
            let header = documents::skill_header(root, &path, craft_engine::skills::MAX_HEADER);
            (path, header)
        })
        .collect();
    let documents = contracts::Documents { catalogs, skills };
    let mut layers: Vec<Layer> = baseline
        .iter()
        .map(|layer| Layer {
            origin: layer.origin,
            label: layer.label(),
            document: &layer.document,
        })
        .collect();
    let mut settings =
        contracts::layered_settings(&project, &layers, overrides, &documents, explain)?;
    // A project that declares no standards is held to the ones its own files state. Read
    // against the settings without them, so a standard a layer declares is not stated twice.
    // What the files state never invalidates a configuration that is valid without it.
    let detected = (detect != Detect::Nothing
        && !craft_engine::conventions::declares(&project)
        && craft_engine::delivery::convention_proposals(&settings["settings"]))
    .then(|| {
        let keep = detect == Detect::Kept;
        crate::conventions::proposed(root, &settings["settings"], keep).ok()
    })
    .flatten()
    .and_then(|proposed| craft_engine::conventions::layer(&proposed));
    if let Some(document) = &detected {
        layers.insert(
            0,
            Layer {
                origin: layers::DETECTED,
                label: "standards read from the project's files".into(),
                document,
            },
        );
        match contracts::layered_settings(&project, &layers, overrides, &documents, explain) {
            Ok(with) => settings = with,
            // Said by `craft config` and `craft settings`, so nothing is dropped in silence.
            Err(error) => settings["detectedNotApplied"] = json!(error),
        }
    }
    drop(layers);
    if !team_skills.is_empty() {
        // Which declared skills came from the team layer, for a route to name their origin.
        settings["settings"]["skills"]["team"] = json!(team_skills);
    }
    Ok((settings, baseline))
}

/// The effective settings without the standards read from the project's own files: what
/// the conventions scan compares those files with.
pub(crate) fn declared_settings(root: &Path) -> Result<Value, Failure> {
    Ok(resolve(root, Sources::default(), &json!({}), false, Detect::Nothing)?.0["settings"].take())
}

/// The secret-file patterns the layers and the project declare, for work that reads the
/// project's files. Work that never read the organization or user file keeps running when
/// one cannot be used: it then honours the project file's own patterns, while hooks and
/// `craft config` report the broken layer.
pub(crate) fn secret_files(root: &Path) -> craft_engine::safety::secrets::Declared {
    use craft_engine::safety::secrets::Declared;
    declared_settings(root)
        .or_else(|_| configuration(root))
        .map(|settings| Declared::of(&settings))
        .unwrap_or_default()
}

/// Validated effective settings without task overrides, as commands consume them.
pub fn settings(root: &Path, preferences: Option<&Path>) -> Result<Value, Failure> {
    let sources = Sources {
        preferences,
        ..Sources::default()
    };
    Ok(resolve(root, sources, &json!({}), false, Detect::Conventions)?.0["settings"].take())
}

/// `settings` with `project` in place of the project file `root` holds, as read from a
/// revision. The organization and user layers, anchor catalogs and declared skills still come
/// from where they are found now.
pub(crate) fn settings_of(root: &Path, mut project: Value) -> Result<Value, Failure> {
    values::normalize_numbers(&mut project);
    let resolved = resolve_project(
        root,
        project,
        Sources::default(),
        &json!({}),
        false,
        Detect::Conventions,
    );
    Ok(resolved?.0["settings"].take())
}

/// `settings` recorded as a `project.loaded` child operation of `parent`.
pub(crate) fn loaded(
    recorder: &mut Recorder,
    parent: &Operation,
    root: &Path,
    preferences: Option<&Path>,
) -> Result<Value, Failure> {
    observe(
        recorder,
        "project.loaded",
        parent,
        "CONFIG_INVALID",
        Map::new(),
        |_, _| settings(root, preferences),
    )
}

/// `loaded` with the layer of every id-merged entry an organization or user layer set
/// (`entries`, empty when the project alone declares them), for a person reading a route.
pub(crate) fn loaded_with_entries(
    recorder: &mut Recorder,
    parent: &Operation,
    root: &Path,
    preferences: Option<&Path>,
) -> Result<(Value, Value), Failure> {
    let sources = Sources {
        preferences,
        ..Sources::default()
    };
    observe(
        recorder,
        "project.loaded",
        parent,
        "CONFIG_INVALID",
        Map::new(),
        |_, _| {
            let (mut resolved, _) = resolve(root, sources, &json!({}), false, Detect::Conventions)?;
            Ok((resolved["settings"].take(), resolved["entries"].take()))
        },
    )
}

/// `loaded_with_entries` with every value each field took, in merge order, as
/// `craft config --explain` reads it: for a route that explains where its guidance came from.
pub(crate) fn loaded_with_history(
    recorder: &mut Recorder,
    parent: &Operation,
    root: &Path,
    preferences: Option<&Path>,
) -> Result<(Value, Value, Map<String, Value>), Failure> {
    let sources = Sources {
        preferences,
        ..Sources::default()
    };
    observe(
        recorder,
        "project.loaded",
        parent,
        "CONFIG_INVALID",
        Map::new(),
        |_, _| {
            let (mut resolved, _) = resolve(root, sources, &json!({}), true, Detect::Conventions)?;
            let history = match resolved["history"].take() {
                Value::Object(history) => history,
                _ => Map::new(),
            };
            Ok((
                resolved["settings"].take(),
                resolved["entries"].take(),
                history,
            ))
        },
    )
}

/// `settings` for a host hook. Hooks load them on every event, so a success is recorded as
/// `project.loaded` only when the session has not yet recorded these effective settings;
/// a failure is always recorded and makes the next success record again.
pub(crate) fn hook_loaded(
    recorder: &mut Recorder,
    parent: &Operation,
    root: &Path,
) -> Result<Value, Failure> {
    hook_loaded_known(recorder, parent, root).map(|(settings, _)| settings)
}

/// `hook_loaded` with the project file's fields this build does not know, by place. A field
/// another Craft build added would otherwise turn every hook of every session in the checkout
/// into a failure: the hook leaves such fields out and reads the rest, while `craft validate`
/// still reports them. A file that is invalid for any other reason still fails.
pub(crate) fn hook_loaded_known(
    recorder: &mut Recorder,
    parent: &Operation,
    root: &Path,
) -> Result<(Value, Vec<String>), Failure> {
    let operation = recorder.start("project.loaded", Some(parent));
    let settings = |(mut resolved, _): (Value, [Read; 3])| resolved["settings"].take();
    let loaded = match resolve(root, Sources::default(), &json!({}), false, Detect::Kept) {
        Ok(resolved) => Ok((settings(resolved), Vec::new())),
        Err(error) => match document(documents::project(root))
            .map(|project| contracts::known_project(&project))
        {
            Ok((project, ignored)) if !ignored.is_empty() => {
                let detect = Detect::Kept;
                resolve_project(root, project, Sources::default(), &json!({}), false, detect)
                    .map(|resolved| (settings(resolved), ignored))
                    .map_err(|_| error)
            }
            _ => Err(error),
        },
    };
    match &loaded {
        Ok((settings, _)) => {
            let digest = craft_engine::digest(&craft_engine::canonical(settings));
            if recorder.settings_changed(Some(&digest)) {
                recorder.complete(operation, Map::new(), None);
            }
        }
        Err(error) => {
            recorder.settings_changed(None);
            recorder.complete(operation, Map::new(), Some(error.code("CONFIG_INVALID")));
        }
    }
    loaded
}

pub fn effective_settings(root: &Path, request: Settings) -> Result<Value, Failure> {
    let sources = Sources {
        organization: request.organization,
        preferences: request.preferences,
    };
    let (mut result, baseline) = resolve(
        root,
        sources,
        &request.overrides,
        false,
        Detect::Conventions,
    )?;
    // Where the organization and user layers were read from; `craft config` counts values.
    result["layers"] = baseline
        .iter()
        .map(|layer| {
            let mut summary = layer.summary(&Map::new());
            summary.as_object_mut().map(|row| row.remove("values"));
            summary
        })
        .collect();
    let (facts, session) = request.workers.unwrap_or((json!({}), None));
    let budget = workers::budget(&result["settings"], &facts, session, now_ms())?;
    result["state"] = state_location(root);
    result["workers"] = budget;
    result["features"] = features(root);
    Ok(result)
}

/// `craft config`: the layers a project's settings come from, each value one layer set over
/// another and, with `explain`, every effective value with its layer. `field` keeps the rows
/// at or beneath one dotted field.
pub fn layers(
    root: &Path,
    sources: Sources,
    explain: bool,
    field: Option<&str>,
) -> Result<Value, Failure> {
    let (mut result, baseline) = resolve(root, sources, &json!({}), true, Detect::Conventions)?;
    let history = match result["history"].take() {
        Value::Object(history) => history,
        _ => Map::new(),
    };
    let project = project_file(root);
    let mut read = vec![json!({
        "name": "bundled",
        "values": layers::contributed(&history, "bundled"),
    })];
    let mut detected = json!({
        "name": layers::DETECTED,
        "values": layers::contributed(&history, layers::DETECTED),
    });
    if let Some(reason) = result["detectedNotApplied"].as_str() {
        detected["state"] = json!("not-applied");
        detected["reason"] = json!(reason);
    }
    read.push(detected);
    read.extend(baseline.iter().map(|layer| layer.summary(&history)));
    read.push(json!({
        "name": "project",
        "file": project.to_string_lossy(),
        "state": if fs_exists(&project) { "loaded" } else { "absent" },
        "values": layers::contributed(&history, "project"),
    }));
    let rows: Vec<Value> = layers::explanation(&history)
        .into_iter()
        .filter(|row| {
            let name = row["field"].as_str().unwrap_or_default();
            field.is_none_or(|field| layers::beneath(name, field))
        })
        .collect();
    // What a reader acts on: a value set over a declared one, or an entry that changes nothing.
    let overrides: Vec<&Value> = rows
        .iter()
        .filter(|row| {
            row["disablesNothing"] == true
                || row["overrides"]
                    .as_array()
                    .is_some_and(|hidden| hidden.iter().any(|step| step["origin"] != "bundled"))
        })
        .collect();
    let mut report = json!({
        "order": &layers::ORDER[..6],
        "layers": read,
        "overrides": overrides,
        "rule": "A later layer wins field by field; lists are replaced whole, except standards, safety.rules, safety.deny and safety.secretFiles, which merge by id. Layers are defaults, not enforcement.",
    });
    if explain {
        report["values"] = json!(rows);
    }
    Ok(report)
}

/// `craft config --sync`: the machine's organization file as the project's pin
/// (`.craft/organization.json`), so CI and teammates without that file get the same layer.
/// Without `apply` only says what would change. The file must load as a layer here first.
pub fn sync(root: &Path, organization: Option<&Path>, apply: bool) -> Result<Value, Failure> {
    let file = match organization {
        Some(file) => Some(file.to_path_buf()),
        None => organization_file()?,
    };
    let Some(file) = file.filter(|file| fs_exists(file)) else {
        return Err(format!(
            "no organization file on this machine to pin: set {ORGANIZATION_VARIABLE} or pass --organization"
        )
        .into());
    };
    let label = format!("organization layer {}", file.display());
    let machine = document(documents::organization(&file)).map_err(|error| error.about(&label))?;
    let (known, _) = layers::known(&machine);
    layers::validate(&Layer {
        origin: "organization",
        label: label.clone(),
        document: &known,
    })?;
    let pin = pin_file(root);
    let pinned = documents::organization_pin(root).map_err(|error| {
        Failure::from(error).about(&format!("organization layer (pinned) {}", pin.display()))
    })?;
    let state = match &pinned {
        None => "absent",
        Some(pinned) if same_document(pinned, &machine) => "matches",
        Some(_) => "differs",
    };
    let writes = state != "matches";
    if writes && apply {
        write_pin(&pin, &machine)?;
    }
    Ok(json!({
        "sync": {
            "organization": file.to_string_lossy(),
            "pin": pin.to_string_lossy(),
            "state": state,
            "applied": writes && apply,
        }
    }))
}

/// Whether two read documents state the same thing, key order and spacing aside.
fn same_document(left: &Value, right: &Value) -> bool {
    craft_engine::canonical(left) == craft_engine::canonical(right)
}

/// Replace the pin in one rename, readable by everyone who clones the repository.
fn write_pin(pin: &Path, document: &Value) -> Result<(), Failure> {
    let directory = pin.parent().ok_or("the pin has no directory")?;
    std::fs::create_dir_all(directory)
        .map_err(|error| format!("{} cannot be created: {error}", directory.display()))?;
    let mut text = serde_json::to_string_pretty(document)
        .map_err(|error| format!("the pin cannot be serialized: {error}"))?;
    text.push('\n');
    files::replace(pin, text.as_bytes(), None)
        .map_err(|error| format!("{} cannot be written: {error}", pin.display()).into())
}

/// Switches read outside the merged settings, with where each value came from: Project
/// Intelligence from `.craft/project.json`, the background index warm-up from the host's
/// environment, telemetry from `.craft/telemetry.json`.
fn features(root: &Path) -> Value {
    let configured = configuration(root).ok().and_then(|project| {
        project
            .get("evidence")
            .and_then(|evidence| evidence.get("enabled"))
            .and_then(Value::as_bool)
    });
    let evidence = configured.unwrap_or(true);
    let warm_off = std::env::var_os("CRAFT_EVIDENCE_WARM").is_some_and(|value| value == "0");
    json!({
        "projectIntelligence": {
            "enabled": evidence,
            "origin": if configured.is_some() { "project" } else { "bundled" },
        },
        "backgroundWarm": {
            "enabled": evidence && !warm_off && !cfg!(windows),
            "origin": if warm_off { "environment" } else if cfg!(windows) { "platform" } else { "bundled" },
        },
        "telemetry": crate::telemetry::effective(root),
    })
}
