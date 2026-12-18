//! One bounded literal scan over a Git inventory or explicit paths.
use crate::process;
use craft_engine::{
    discovery::{self, MAX_FILE_BYTES, Search},
    routing::private_path,
    safety::secrets::Declared,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
};

#[derive(Debug)]
pub enum SearchError {
    Io(std::io::Error),
    Invalid(String),
}
impl From<std::io::Error> for SearchError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}
/// Search keeps its own error codes; a state path failure reports as invalid input.
impl From<crate::Error> for SearchError {
    fn from(error: crate::Error) -> Self {
        Self::Invalid(error.to_string())
    }
}
impl From<String> for SearchError {
    fn from(message: String) -> Self {
        Self::Invalid(message)
    }
}
impl From<&str> for SearchError {
    fn from(message: &str) -> Self {
        Self::Invalid(message.into())
    }
}
impl std::fmt::Display for SearchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => error.fmt(f),
            Self::Invalid(message) => f.write_str(message),
        }
    }
}
impl SearchError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Io(error) => match error.kind() {
                std::io::ErrorKind::NotFound => "ENOENT",
                std::io::ErrorKind::PermissionDenied => "EACCES",
                std::io::ErrorKind::NotADirectory => "ENOTDIR",
                _ => "SEARCH_FAILED",
            },
            Self::Invalid(_) => "INVALID_INPUT",
        }
    }
}

const OMIT: &[&str] = &[".git", "node_modules", "dist"];
const LIMITATIONS: &[&str] = &[
    "Case-sensitive literal matches are navigation evidence, not semantic definitions.",
    "No match is not proof of absence: ignores, scopes, skips and bounds restrict coverage.",
    "Symlinks, generated directories, files that commonly hold secrets and binary or oversized files are excluded; this is not a sandbox against concurrent filesystem changes.",
];

pub(crate) fn safe_file(root: &Path, relative: &str) -> Result<Option<PathBuf>, SearchError> {
    let mut current = root.to_path_buf();
    let mut parts = relative.split('/').peekable();
    while let Some(part) = parts.next() {
        current.push(part);
        let kind = fs::symlink_metadata(&current)?.file_type();
        if kind.is_symlink() {
            return Ok(None);
        }
        // Windows reports a path below a regular file as missing; name it as Unix does.
        if !kind.is_dir() && parts.peek().is_some() {
            return Err(SearchError::Io(std::io::ErrorKind::NotADirectory.into()));
        }
    }
    Ok(Some(current))
}

/// Whether `relative` is, or lies below, a symlink in `root`: a path a search never reads.
pub fn symlinked(root: &Path, relative: &str) -> bool {
    matches!(safe_file(root, relative), Ok(None))
}

/// Refuse a final symlink or special-file replacement at open. Directory replacement
/// races remain outside this path-based traversal contract.
pub(crate) fn open_source(path: &Path) -> std::io::Result<File> {
    #[cfg(unix)]
    let file = {
        use rustix::fs::{Mode, OFlags, open};
        File::from(open(
            path,
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        )?)
    };
    #[cfg(windows)]
    let file = {
        use std::os::windows::fs::OpenOptionsExt;
        fs::OpenOptions::new()
            .read(true)
            .custom_flags(0x00200000)
            .open(path)?
    };
    #[cfg(not(any(unix, windows)))]
    let file = File::open(path)?;
    let opened = file.metadata()?;
    if !opened.is_file() || opened.file_type().is_symlink() {
        return Err(std::io::Error::other("source is not a regular file"));
    }
    Ok(file)
}

struct Scan<'a> {
    request: &'a Search,
    secrets: &'a Declared,
    files: BTreeSet<String>,
    truncation: Vec<&'static str>,
    skipped: Value,
    entries: usize,
}
impl Scan<'_> {
    fn truncate(&mut self, reason: &'static str) {
        if !self.truncation.contains(&reason) {
            self.truncation.push(reason);
        }
    }
    fn skip(&mut self, reason: &str) {
        self.skipped[reason] = json!(self.skipped[reason].as_u64().unwrap_or(0) + 1);
    }
    fn add(&mut self, name: String) {
        if private_path(&name)
            || !self.request.scopes.iter().any(|entry| {
                entry == "." || name == *entry || name.starts_with(&format!("{entry}/"))
            }) && !self.request.scopes.is_empty()
            || name.split('/').any(|part| OMIT.contains(&part))
        {
            return;
        }
        // A match line would show the secret itself.
        if self.secrets.secret_file(&name) {
            self.skip("secret");
            return;
        }
        if self.files.len() >= self.request.max_files && !self.files.contains(&name) {
            self.truncate("maxFiles");
            return;
        }
        self.files.insert(name);
    }
    fn visit(&mut self, root: &Path, name: &str) -> Result<(), SearchError> {
        if private_path(name) {
            return Ok(());
        }
        self.entries += 1;
        if self.entries > self.request.max_files * 10 {
            self.truncate("traversalEntries");
            return Ok(());
        }
        let Some(absolute) = safe_file(root, name)? else {
            self.skip("symlink");
            return Ok(());
        };
        let stat = fs::metadata(&absolute)?;
        if stat.is_file() {
            self.add(name.to_string());
            return Ok(());
        }
        if !stat.is_dir() {
            return Ok(());
        }
        let mut children = Vec::new();
        for child in fs::read_dir(&absolute)? {
            let child = child?;
            if children.len() >= self.request.max_files * 10 - self.entries {
                self.truncate("traversalEntries");
                break;
            }
            children.push(child.file_name().to_string_lossy().into_owned());
        }
        children.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
        for child in children {
            if OMIT.contains(&child.as_str()) {
                self.skip("excludedDirectory");
                continue;
            }
            if self.entries >= self.request.max_files * 10 {
                self.truncate("traversalEntries");
                break;
            }
            self.visit(
                root,
                &if name == "." {
                    child
                } else {
                    format!("{name}/{child}")
                },
            )?;
        }
        Ok(())
    }
}

fn inventory(root: &Path) -> Result<Option<Vec<u8>>, String> {
    process::git(
        root,
        &[
            "ls-files",
            "--cached",
            "--others",
            "--exclude-standard",
            "-z",
        ],
        2_097_152,
    )
}

/// Files Git's literal text search finds for `terms`, as NUL-separated paths relative to
/// `root`, or `None` when `root` has no Git worktree to search.
fn candidates(
    root: &Path,
    terms: &[String],
    pathspecs: &[String],
) -> Result<Option<Vec<u8>>, String> {
    process::git_grep_files(root, terms, pathspecs, 2_097_152)
}

fn selected_candidates(
    root: &Path,
    repositories: &[String],
    terms: &[String],
) -> Result<Vec<u8>, SearchError> {
    let mut paths = Vec::new();
    for (scope, canonical) in crate::repository::snapshot::roots(root, repositories)? {
        let output = candidates(&canonical, terms, &[])?
            .ok_or_else(|| format!("Selected repository inventory failed: {scope}"))?;
        for name in output.split(|b| *b == 0).filter(|p| !p.is_empty()) {
            if scope != "." {
                paths.extend_from_slice(scope.as_bytes());
                paths.push(b'/');
            }
            paths.extend_from_slice(name);
            paths.push(0);
        }
    }
    Ok(paths)
}

/// Bytes read to classify a file as binary, as Git does: a NUL among the first 8000 bytes.
const SNIFF_BYTES: usize = 8000;

/// Search `request` under `root`, never reading a file that commonly holds secrets or that a
/// pattern in `secrets` names.
pub fn scan(
    root: &Path,
    request: &Search,
    repositories: Option<&[String]>,
    secrets: &Declared,
) -> Result<Value, SearchError> {
    let root = fs::canonicalize(root)?;
    for scope in &request.scopes {
        if safe_file(&root, scope)?.is_none() {
            return Err(format!("Symlink scope is not supported: {scope}").into());
        }
    }
    // Git preselects the files that contain a term, so bounds are spent only on files that
    // can match and the file set equals what `git grep` finds; without a worktree the
    // explicit paths are walked and every text file is read.
    let output = match repositories {
        Some(roots) => Some(selected_candidates(&root, roots, &request.terms)?),
        None => candidates(&root, &request.terms, &request.scopes)?,
    };
    let git_inventory = output.is_some();
    if !git_inventory && request.scopes.is_empty() {
        return Err("Without a Git inventory, explicit paths are required".into());
    }
    let mut scan = Scan {
        request,
        secrets,
        files: BTreeSet::new(),
        truncation: Vec::new(),
        skipped: json!({"symlink":0,"binary":0,"oversized":0,"unreadable":0,"excludedDirectory":0,"secret":0}),
        entries: 0,
    };
    if let Some(output) = output {
        let text = String::from_utf8_lossy(&output);
        let mut names: Vec<_> = text.split('\0').filter(|p| !p.is_empty()).collect();
        names.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
        for name in names {
            scan.add(name.to_string());
        }
    } else {
        for scope in &request.scopes {
            scan.visit(&root, scope)?;
        }
    }
    let mut matches = Vec::new();
    let mut bytes_read = 0;
    let mut files_scanned = 0;
    let mut more_files = Vec::new();
    let mut files: Vec<_> = scan.files.iter().cloned().collect();
    files.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    for (index, name) in files.iter().enumerate() {
        if matches.len() >= request.max_matches {
            scan.truncate("maxMatches");
            // Git already named every file that contains a term: list those whose lines no
            // longer fit, so a file-level answer stays as complete as `git grep -l`.
            if git_inventory {
                more_files.extend(files[index..].iter().cloned());
            }
            break;
        }
        let name = name.clone();
        let read = (|| -> Result<Option<Vec<u8>>, String> {
            let Some(absolute) = safe_file(&root, &name).map_err(|e| e.to_string())? else {
                scan.skip("symlink");
                return Ok(None);
            };
            let stat = fs::metadata(&absolute).map_err(|e| e.to_string())?;
            if !stat.is_file() {
                return Ok(None);
            }
            if stat.len() > MAX_FILE_BYTES as u64 {
                scan.skip("oversized");
                return Ok(None);
            }
            let file = open_source(&absolute).map_err(|e| e.to_string())?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                let opened = file.metadata().map_err(|e| e.to_string())?;
                if stat.dev() != opened.dev() || stat.ino() != opened.ino() {
                    return Err("source changed at open".into());
                }
            }
            // A binary file is recognised from its start and never spends the byte bound.
            let mut file = file.take(stat.len());
            let mut bytes = Vec::new();
            (&mut file)
                .take(SNIFF_BYTES as u64)
                .read_to_end(&mut bytes)
                .map_err(|e| e.to_string())?;
            if bytes.contains(&0) {
                scan.skip("binary");
                return Ok(None);
            }
            if stat.len() > (request.max_bytes - bytes_read) as u64 {
                scan.truncate("maxBytes");
                return Ok(None);
            }
            file.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
            if bytes.contains(&0) {
                scan.skip("binary");
                return Ok(None);
            }
            Ok(Some(bytes))
        })();
        let bytes = match read {
            Ok(Some(bytes)) => bytes,
            Ok(None) => continue,
            Err(_) => {
                scan.skip("unreadable");
                continue;
            }
        };
        if bytes.len() > request.max_bytes - bytes_read {
            scan.truncate("maxBytes");
            continue;
        }
        bytes_read += bytes.len();
        files_scanned += 1;
        matches.extend(discovery::matches(
            &String::from_utf8_lossy(&bytes),
            &name,
            &request.terms,
            request.max_matches - matches.len(),
        ));
        if matches.len() >= request.max_matches {
            scan.truncate("maxMatches");
        }
    }
    Ok(
        json!({"inventory":if git_inventory { "git" } else { "explicit-paths" },"terms":request.terms,"paths":request.scopes,"bounds":request.bounds(),"filesScanned":files_scanned,"bytesRead":bytes_read,"matches":matches,"skipped":scan.skipped,"truncated":!scan.truncation.is_empty(),"truncation":scan.truncation,"moreFiles":more_files,"limitations":LIMITATIONS}),
    )
}

/// Of `paths` under `root`, those read in full as a search reads them that do not hold `term`,
/// in path order; `None` when they number more than `max_files` or would need more than
/// `max_bytes` read. A source a search would not read (symlinked, private, secret, binary,
/// oversized or unreadable) is never reported absent.
pub fn absent(
    root: &Path,
    paths: &[String],
    term: &str,
    secrets: &Declared,
    max_files: usize,
    max_bytes: usize,
) -> Option<Vec<String>> {
    if paths.len() > max_files {
        return None;
    }
    let mut paths = paths.to_vec();
    paths.sort();
    let mut read = 0usize;
    let mut absent = Vec::new();
    for path in paths {
        if private_path(&path)
            || secrets.secret_file(&path)
            || path.split('/').any(|part| OMIT.contains(&part))
        {
            continue;
        }
        let Ok(Some(file)) = safe_file(root, &path) else {
            continue;
        };
        let Ok(stat) = fs::metadata(&file) else {
            continue;
        };
        if !stat.is_file() || stat.len() > MAX_FILE_BYTES as u64 {
            continue;
        }
        read += stat.len() as usize;
        if read > max_bytes {
            return None;
        }
        let mut bytes = Vec::new();
        let Ok(_) = open_source(&file).and_then(|f| f.take(stat.len()).read_to_end(&mut bytes))
        else {
            continue;
        };
        if !bytes.contains(&0) && !String::from_utf8_lossy(&bytes).contains(term) {
            absent.push(path);
        }
    }
    Some(absent)
}

/// A locator-only metadata identity. Unavailable or unsafe observations never certify reuse.
/// The running artifact participates so a different implementation cannot reuse old packets.
pub fn identity(root: &Path, scopes: &[String], max_files: usize) -> Option<String> {
    fn metadata(path: &Path) -> Option<Value> {
        let stat = match fs::symlink_metadata(path) {
            Ok(stat) if !stat.file_type().is_symlink() => stat,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Some(Value::Null),
            _ => return None,
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            Some(json!([
                stat.dev().to_string(),
                stat.ino().to_string(),
                stat.len().to_string(),
                format!("{}:{}", stat.mtime(), stat.mtime_nsec()),
                format!("{}:{}", stat.ctime(), stat.ctime_nsec())
            ]))
        }
        #[cfg(not(unix))]
        {
            Some(json!([
                stat.len().to_string(),
                format!("{:?}", stat.modified().ok()?),
                format!("{:?}", stat.created().ok()?)
            ]))
        }
    }
    fn version(root: &Path, name: &str, remaining: &mut usize) -> Option<Value> {
        let mut file = root.to_path_buf();
        for part in name.split('/') {
            if part == ".." || Path::new(name).is_absolute() {
                return None;
            }
            file.push(part);
            if fs::symlink_metadata(&file).is_ok_and(|s| s.file_type().is_symlink()) {
                return None;
            }
        }
        let version = metadata(&file)?;
        let _ = &remaining;
        // Windows std metadata has no change time or stable file ID. Verify bounded
        // contents too, so restoring mtime after a same-size edit cannot reuse a packet.
        #[cfg(not(unix))]
        if !version.is_null() {
            let mut bytes = Vec::new();
            open_source(&file)
                .ok()?
                .take(MAX_FILE_BYTES as u64 + 1)
                .read_to_end(&mut bytes)
                .ok()?;
            if bytes.len() > MAX_FILE_BYTES || bytes.len() > *remaining {
                return None;
            }
            *remaining -= bytes.len();
            return Some(json!([version, craft_engine::hash(&bytes)]));
        }
        Some(version)
    }

    if scopes.iter().any(|p| private_path(p)) {
        return None;
    }
    let inventory = inventory(root).ok()??;
    let head = process::git(root, &["rev-parse", "--verify", "HEAD"], 16384).ok()??;
    let mut names: Vec<_> = String::from_utf8(inventory)
        .ok()?
        .split('\0')
        .filter(|name| {
            !name.is_empty()
                && !private_path(name)
                && !name.split('/').any(|p| OMIT.contains(&p))
                && (scopes.is_empty()
                    || scopes.iter().any(|scope| {
                        scope == "." || name == scope || name.starts_with(&format!("{scope}/"))
                    }))
        })
        .map(str::to_string)
        .collect();
    names.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    names.dedup();
    if names.len() > max_files {
        return None;
    }
    names.push(".craft/project.json".into());
    let mut prefixes = vec![String::new()];
    for scope in scopes {
        let mut directory = root.to_path_buf();
        let mut prefix = String::new();
        for part in scope.split('/') {
            directory.push(part);
            let stat = match fs::symlink_metadata(&directory) {
                Ok(stat) => stat,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => break,
                _ => return None,
            };
            if stat.file_type().is_symlink() {
                return None;
            }
            if !stat.is_dir() {
                break;
            }
            prefix.push_str(part);
            prefix.push('/');
            if !prefixes.contains(&prefix) {
                prefixes.push(prefix.clone());
            }
        }
    }
    for prefix in prefixes {
        for manifest in [
            "package.json",
            "pyproject.toml",
            "go.mod",
            "pom.xml",
            "build.gradle",
            "build.gradle.kts",
        ] {
            names.push(format!("{prefix}{manifest}"));
        }
    }
    let mut remaining = 2_097_152;
    let versions: Option<Vec<_>> = names
        .iter()
        .map(|name| Some(json!([name, version(root, name, &mut remaining)?])))
        .collect();
    let binary = metadata(&std::env::current_exe().ok()?)?;
    Some(craft_engine::discovery::planning::digest(&json!([
        "rust-discovery-v1",
        binary,
        String::from_utf8(head).ok()?.trim(),
        versions?
    ])))
}

#[cfg(test)]
mod scope_tests {
    use super::*;
    #[test]
    fn a_scope_below_a_regular_file_is_not_a_directory_on_every_platform() {
        let root = std::env::temp_dir().join(format!("craft-search-scope-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("source"), "needle").unwrap();
        let error = safe_file(&root, "source/child").unwrap_err();
        assert_eq!(error.code(), "ENOTDIR");
        assert_eq!(
            safe_file(&root, "missing/child").unwrap_err().code(),
            "ENOENT"
        );
        assert!(safe_file(&root, "source").unwrap().is_some());
        fs::remove_dir_all(&root).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_sources_read_in_full_without_the_term_are_absent() {
        let root = std::env::temp_dir().join(format!("craft-search-absent-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("k")).unwrap();
        let files = [
            ("k/a.kt", b"fun other() = 1\n".to_vec()),
            ("k/b.kt", b"bean.determineAutowireCandidate(x)\n".to_vec()),
            ("k/c.kt", b"val \0binary".to_vec()),
            ("k/d.kt", vec![b'a'; MAX_FILE_BYTES + 1]),
            ("k/e.kt", b"val token = 1\n".to_vec()),
            ("k/f.groovy", b"def other() {}\n".to_vec()),
        ];
        for (path, bytes) in &files {
            fs::write(root.join(path), bytes).unwrap();
        }
        let mut paths: Vec<String> = files.iter().map(|(p, _)| p.to_string()).collect();
        paths.push("k/missing.kt".into());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("k/a.kt"), root.join("k/link.kt")).unwrap();
            paths.push("k/link.kt".into());
        }
        paths.reverse();
        let secrets =
            Declared::of(&json!({"safety": {"secretFiles": [{"id": "k", "pattern": "e.kt"}]}}));
        let term = "determineAutowireCandidate";
        // The term's holder, binary, oversized, secret, missing and symlinked sources stay gaps.
        assert_eq!(
            absent(&root, &paths, term, &secrets, 100, 1 << 20),
            Some(vec!["k/a.kt".into(), "k/f.groovy".into()])
        );
        // Past either bound nothing is left out.
        assert_eq!(
            absent(&root, &paths, term, &secrets, paths.len() - 1, 1 << 20),
            None
        );
        assert_eq!(absent(&root, &paths, term, &secrets, 100, 20), None);
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn opened_symlinks_and_special_files_are_refused_without_blocking() {
        let root = std::env::temp_dir().join(format!("craft-search-open-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let target = root.join("target");
        fs::write(&target, "outside").unwrap();
        let link = root.join("link");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(open_source(&link).is_err());
        let fifo = root.join("fifo");
        assert!(
            std::process::Command::new("mkfifo")
                .arg(&fifo)
                .status()
                .unwrap()
                .success()
        );
        assert!(open_source(&fifo).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
