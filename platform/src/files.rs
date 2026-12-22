//! Bounded file reads, whole-file replacement, private file and directory creation, change
//! stamps and temporary directory spellings.
use std::{
    fs,
    fs::File,
    io,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

#[derive(Debug)]
pub enum ReadError {
    Io(io::Error),
    /// Not a regular file, or larger than the budget before reading.
    Bounds,
    /// The file grew past the budget while it was read.
    Grew,
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => error.fmt(f),
            Self::Bounds => f.write_str("file exceeds type or byte bounds"),
            Self::Grew => f.write_str("file grew beyond byte bound"),
        }
    }
}

/// `path` with `/` separators, without a Windows verbatim prefix.
fn slashed(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    match text.strip_prefix("//?/") {
        Some(rest) if !rest.starts_with("UNC/") => rest.to_string(),
        _ => text,
    }
}

/// A directory as given and, when it differs, as resolved on disk (links, `/tmp` on macOS),
/// with `/` separators.
pub fn spellings(path: &Path) -> Vec<String> {
    let mut spellings = vec![slashed(path)];
    if let Ok(resolved) = fs::canonicalize(path).map(|resolved| slashed(&resolved))
        && !spellings.contains(&resolved)
    {
        spellings.push(resolved);
    }
    spellings
}

/// The directories temporary files go to, under each spelling: the platform's own and, on
/// Unix, `/tmp` and `/var/tmp`. One that is the file system root, or holds the home
/// directory, is left out.
pub fn temporary_directories() -> Vec<String> {
    let mut candidates = vec![std::env::temp_dir()];
    if cfg!(unix) {
        candidates.extend(["/tmp".into(), "/var/tmp".into()]);
    }
    let home = std::env::home_dir();
    let mut directories = Vec::new();
    for candidate in candidates {
        if candidate.parent().is_none()
            || home
                .as_deref()
                .is_some_and(|home| home.starts_with(&candidate))
        {
            continue;
        }
        for spelling in spellings(&candidate) {
            let spelling = spelling.trim_end_matches('/').to_string();
            if !spelling.is_empty() && !directories.contains(&spelling) {
                directories.push(spelling);
            }
        }
    }
    directories
}

/// How long a file must have been left alone before its metadata stands for its content.
/// Timestamps are as coarse as two seconds on some filesystems, so a write in the same tick
/// as a read could leave the metadata unchanged; a file changed this recently is read.
const SETTLED: std::time::Duration = std::time::Duration::from_secs(2);

/// A file's size and its settled stamp, as [`stamp`] reads them.
pub type Stamp = (u64, Option<String>);

/// A file's size and, once it has settled, a stamp of the metadata any write changes: the
/// size, modification and status-change times, device and inode on Unix; the size, last
/// write and creation times on Windows. `None` when the file does not exist.
pub fn stamp(path: &Path) -> io::Result<Option<Stamp>> {
    stamp_settled(path, SETTLED)
}

/// Files one thread reads metadata for before another is worth starting.
const STAMPS_PER_THREAD: usize = 512;
const MAX_STAMP_THREADS: usize = 8;

/// A [`stamp`] per path under `root`, in the order given. Reading metadata is mostly waiting
/// for the filesystem, above all on Windows, so many paths are read on several threads.
pub fn stamps(root: &Path, paths: &[&str]) -> Vec<io::Result<Option<Stamp>>> {
    let read = |paths: &[&str]| -> Vec<_> { paths.iter().map(|p| stamp(&root.join(p))).collect() };
    let threads = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(MAX_STAMP_THREADS)
        .min(paths.len().div_ceil(STAMPS_PER_THREAD));
    if threads < 2 {
        return read(paths);
    }
    std::thread::scope(|scope| {
        let parts: Vec<_> = paths
            .chunks(paths.len().div_ceil(threads))
            .map(|part| scope.spawn(|| read(part)))
            .collect();
        parts
            .into_iter()
            .flat_map(|part| part.join().expect("reading metadata does not panic"))
            .collect()
    })
}

fn stamp_settled(path: &Path, settled: std::time::Duration) -> io::Result<Option<Stamp>> {
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let size = metadata.len();
    #[cfg(unix)]
    let (changed, stamp) = {
        use std::os::unix::fs::MetadataExt;
        let (seconds, nanos) = (metadata.ctime(), metadata.ctime_nsec())
            .max((metadata.mtime(), metadata.mtime_nsec()));
        let changed = std::time::UNIX_EPOCH
            + std::time::Duration::new(seconds.max(0) as u64, nanos.clamp(0, 999_999_999) as u32);
        let stamp = format!(
            "{size}:{}.{}:{}.{}:{}:{}",
            metadata.mtime(),
            metadata.mtime_nsec(),
            metadata.ctime(),
            metadata.ctime_nsec(),
            metadata.dev(),
            metadata.ino()
        );
        (Some(changed), stamp)
    };
    #[cfg(windows)]
    let (changed, stamp) = {
        use std::os::windows::fs::MetadataExt;
        let stamp = format!(
            "{size}:{}:{}",
            metadata.last_write_time(),
            metadata.creation_time()
        );
        (metadata.modified().ok(), stamp)
    };
    #[cfg(not(any(unix, windows)))]
    let (changed, stamp) = {
        let modified = metadata.modified().ok();
        let nanos = modified
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |since| since.as_nanos());
        (modified, format!("{size}:{nanos}"))
    };
    let settled = changed
        .and_then(|time| std::time::SystemTime::now().duration_since(time).ok())
        .is_some_and(|age| age >= settled);
    Ok(Some((size, settled.then_some(stamp))))
}

/// Create one directory readable only by its owner where the platform supports modes. An
/// existing entry is accepted; callers verify what the path resolves to.
pub fn create_private_directory(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    let created =
        std::os::unix::fs::DirBuilderExt::mode(&mut fs::DirBuilder::new(), 0o700).create(path);
    #[cfg(not(unix))]
    let created = fs::create_dir(path);
    match created {
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        result => result,
    }
}

/// Create one new, empty file readable only by its owner where the platform supports
/// modes. An existing entry is refused with `AlreadyExists`.
pub fn create_private_file(path: &Path) -> io::Result<File> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

/// Read a regular file within a byte budget. Refuse special files before opening
/// them: opening a FIFO for reading can otherwise wait indefinitely for a writer.
/// Callers own directory traversal and namespace policy.
pub fn read_bounded(path: &Path, max_bytes: usize) -> Result<Vec<u8>, ReadError> {
    let before = fs::symlink_metadata(path).map_err(ReadError::Io)?;
    if !before.is_file() || before.len() > max_bytes as u64 {
        return Err(ReadError::Bounds);
    }
    let file = File::open(path).map_err(ReadError::Io)?;
    let opened = file.metadata().map_err(ReadError::Io)?;
    if !opened.is_file() || opened.len() > max_bytes as u64 {
        return Err(ReadError::Bounds);
    }
    let mut bytes = Vec::new();
    file.take((max_bytes as u64).saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(ReadError::Io)?;
    if bytes.len() > max_bytes {
        return Err(ReadError::Grew);
    }
    Ok(bytes)
}

/// The first `max_bytes` of a regular file, for a record whose header comes first. Refuses
/// special files like [`read_bounded`]; a cut last line is kept as is.
pub fn read_head(path: &Path, max_bytes: usize) -> Result<Vec<u8>, ReadError> {
    let before = fs::symlink_metadata(path).map_err(ReadError::Io)?;
    if !before.is_file() {
        return Err(ReadError::Bounds);
    }
    let file = File::open(path).map_err(ReadError::Io)?;
    if !file.metadata().map_err(ReadError::Io)?.is_file() {
        return Err(ReadError::Bounds);
    }
    let mut bytes = Vec::new();
    file.take(max_bytes as u64)
        .read_to_end(&mut bytes)
        .map_err(ReadError::Io)?;
    Ok(bytes)
}

/// The last `max_bytes` of a regular file, for output whose summary comes last. Refuses
/// special files like [`read_bounded`]; a cut first line is kept as is.
pub fn read_tail(path: &Path, max_bytes: usize) -> Result<Vec<u8>, ReadError> {
    use std::io::{Seek, SeekFrom};
    let before = fs::symlink_metadata(path).map_err(ReadError::Io)?;
    if !before.is_file() {
        return Err(ReadError::Bounds);
    }
    let mut file = File::open(path).map_err(ReadError::Io)?;
    let opened = file.metadata().map_err(ReadError::Io)?;
    if !opened.is_file() {
        return Err(ReadError::Bounds);
    }
    let start = opened.len().saturating_sub(max_bytes as u64);
    file.seek(SeekFrom::Start(start)).map_err(ReadError::Io)?;
    let mut bytes = Vec::new();
    file.take(max_bytes as u64)
        .read_to_end(&mut bytes)
        .map_err(ReadError::Io)?;
    Ok(bytes)
}

/// A staging name beside `file` that no other writer, in this process or another, uses.
pub(crate) fn staging(file: &Path) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let mut name = file.as_os_str().to_owned();
    name.push(format!(
        ".{}-{nanos}-{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    PathBuf::from(name)
}

/// Replace `file` whole with `bytes`, so a failure midway leaves the previous file. The new
/// content goes to a fresh staging file beside it, created only where no entry exists, so a
/// file or symbolic link already at that path is never written through; it is then renamed
/// over `file`, which replaces a link at `file` instead of following it. With `permissions`
/// the file gets them; without, it gets the defaults of a newly created file.
pub fn replace(file: &Path, bytes: &[u8], permissions: Option<fs::Permissions>) -> io::Result<()> {
    replace_staged(file, &staging(file), bytes, permissions)
}

fn replace_staged(
    file: &Path,
    staged: &Path,
    bytes: &[u8],
    permissions: Option<fs::Permissions>,
) -> io::Result<()> {
    let created = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(staged)?;
    let result = fill(created, bytes, permissions).and_then(|()| fs::rename(staged, file));
    if result.is_err() {
        let _ = fs::remove_file(staged);
    }
    result
}

/// Write and close the staging file: Windows renames no file that is still open.
fn fill(mut file: File, bytes: &[u8], permissions: Option<fs::Permissions>) -> io::Result<()> {
    file.write_all(bytes)?;
    match permissions {
        Some(permissions) => file.set_permissions(permissions),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn temporary_directories_are_named_as_given_and_as_resolved() {
        let directories = temporary_directories();
        let temp = std::env::temp_dir();
        for spelling in spellings(&temp) {
            assert!(
                directories.contains(&spelling.trim_end_matches('/').to_string()),
                "{spelling} in {directories:?}"
            );
        }
        assert!(
            directories
                .iter()
                .all(|d| !d.is_empty() && !d.ends_with('/'))
        );
        if cfg!(unix) {
            assert!(directories.contains(&"/tmp".to_string()));
        }
    }

    #[test]
    fn a_stamp_waits_for_the_file_to_settle_and_follows_every_write() {
        let directory = std::env::temp_dir().join(format!("craft-stamp-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir(&directory).unwrap();
        let file = directory.join("a.js");
        assert!(
            stamp(&file).unwrap().is_none(),
            "a missing file has no stamp"
        );
        fs::write(&file, "const a = 1;").unwrap();
        assert_eq!(
            stamp(&file).unwrap(),
            Some((12, None)),
            "just written: read it"
        );
        let hour = std::time::Duration::from_secs(3600);
        assert_eq!(stamp_settled(&file, hour).unwrap(), Some((12, None)));
        let zero = std::time::Duration::ZERO;
        let (_, first) = stamp_settled(&file, zero).unwrap().unwrap();
        let first = first.unwrap();
        assert_eq!(
            stamp_settled(&file, zero).unwrap().unwrap().1.as_deref(),
            Some(first.as_str())
        );
        // Same size, modification time put back: the status-change time still moves on Unix.
        let modified = fs::metadata(&file).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(&file, "const b = 1;").unwrap();
        File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        let (size, second) = stamp_settled(&file, zero).unwrap().unwrap();
        assert_eq!(size, 12);
        #[cfg(unix)]
        assert_ne!(second.unwrap(), first);
        #[cfg(not(unix))]
        drop(second);
        fs::remove_dir_all(&directory).unwrap();
    }
    #[test]
    fn stamps_of_many_paths_keep_their_order_and_missing_files() {
        let fixture = Fixture::new();
        let names: Vec<String> = (0..STAMPS_PER_THREAD * 2 + 7)
            .map(|n| format!("f{n}"))
            .collect();
        for (n, name) in names.iter().enumerate().filter(|(n, _)| n % 100 != 0) {
            fs::write(fixture.0.join(name), "x".repeat(n % 50)).unwrap();
        }
        let paths: Vec<&str> = names.iter().map(String::as_str).collect();
        let sizes: Vec<Option<u64>> = stamps(&fixture.0, &paths)
            .into_iter()
            .map(|stamp| stamp.unwrap().map(|(size, _)| size))
            .collect();
        let expected: Vec<Option<u64>> = (0..names.len())
            .map(|n| (n % 100 != 0).then_some(n as u64 % 50))
            .collect();
        assert_eq!(sizes, expected);
        assert!(stamps(&fixture.0, &[]).is_empty());
    }
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);

    struct Fixture(std::path::PathBuf);
    impl Fixture {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "craft-files-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn bounded_regular_files_and_missing_paths() {
        let fixture = Fixture::new();
        let file = fixture.0.join("source.mjs");
        fs::write(&file, b"abcd").unwrap();
        assert_eq!(read_bounded(&file, 4).unwrap(), b"abcd");
        assert!(matches!(read_bounded(&file, 3), Err(ReadError::Bounds)));
        assert!(matches!(
            read_bounded(&fixture.0, 4),
            Err(ReadError::Bounds)
        ));
        assert!(matches!(
            read_bounded(&fixture.0.join("missing"), 4),
            Err(ReadError::Io(error)) if error.kind() == io::ErrorKind::NotFound
        ));
        fs::write(&file, b"").unwrap();
        assert_eq!(read_bounded(&file, 0).unwrap(), b"");
    }

    #[cfg(unix)]
    #[test]
    fn special_files_are_rejected_before_open() {
        let fixture = Fixture::new();
        let fifo = fixture.0.join("pipe.mjs");
        assert!(
            std::process::Command::new("mkfifo")
                .arg(&fifo)
                .status()
                .unwrap()
                .success()
        );
        // The old reader blocks on this FIFO.
        assert!(matches!(read_bounded(&fifo, 100), Err(ReadError::Bounds)));
    }

    #[test]
    fn a_tail_read_keeps_the_end_of_a_large_file() {
        let fixture = Fixture::new();
        let path = fixture.0.join("out.txt");
        fs::write(&path, format!("{}summary line\n", "x".repeat(10_000))).unwrap();
        assert_eq!(read_tail(&path, 13).unwrap(), b"summary line\n");
        assert_eq!(read_tail(&path, 1 << 20).unwrap().len(), 10_013);
        assert!(matches!(read_tail(&fixture.0, 10), Err(ReadError::Bounds)));
    }

    #[test]
    fn a_replacement_writes_the_whole_file_and_leaves_no_staging_file() {
        let fixture = Fixture::new();
        let file = fixture.0.join("project.json");
        replace(&file, b"first\n", None).unwrap();
        replace(&file, b"second\n", None).unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"second\n");
        assert_eq!(
            fs::read_dir(&fixture.0).unwrap().count(),
            1,
            "only the file remains"
        );
    }

    #[test]
    fn a_failed_replacement_keeps_the_previous_file_and_removes_its_staging_file() {
        let fixture = Fixture::new();
        // A directory cannot be replaced by a file: the rename fails after staging.
        let directory = fixture.0.join("occupied");
        fs::create_dir(&directory).unwrap();
        fs::write(directory.join("kept"), "kept").unwrap();
        assert!(replace(&directory, b"new", None).is_err());
        assert_eq!(fs::read(directory.join("kept")).unwrap(), b"kept");
        assert_eq!(
            fs::read_dir(&fixture.0).unwrap().count(),
            1,
            "no staging file left"
        );
    }

    #[test]
    fn an_entry_already_at_the_staging_path_is_refused_not_written_through() {
        let fixture = Fixture::new();
        let file = fixture.0.join("organization.json");
        let staged = fixture.0.join(".organization.json.craft");
        let outside = fixture.0.join("outside.txt");
        fs::write(&outside, "outside").unwrap();
        fs::write(&file, "previous").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, &staged).unwrap();
        #[cfg(not(unix))]
        fs::write(&staged, "planted").unwrap();
        let error = replace_staged(&file, &staged, b"new", None).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&outside).unwrap(), b"outside");
        assert_eq!(fs::read(&file).unwrap(), b"previous");
        assert!(
            fs::symlink_metadata(&staged).is_ok(),
            "a planted entry is not removed"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_link_at_the_file_is_replaced_and_its_target_is_left_alone() {
        let fixture = Fixture::new();
        let file = fixture.0.join("pre-commit");
        let outside = fixture.0.join("outside.txt");
        fs::write(&outside, "outside").unwrap();
        std::os::unix::fs::symlink(&outside, &file).unwrap();
        replace(&file, b"hook", None).unwrap();
        assert_eq!(fs::read(&outside).unwrap(), b"outside");
        assert!(fs::symlink_metadata(&file).unwrap().file_type().is_file());
        assert_eq!(fs::read(&file).unwrap(), b"hook");
    }

    #[cfg(unix)]
    #[test]
    fn a_replacement_takes_the_given_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let fixture = Fixture::new();
        let file = fixture.0.join("pre-commit");
        replace(&file, b"hook", Some(fs::Permissions::from_mode(0o755))).unwrap();
        let mode = fs::metadata(&file).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o755);
    }

    #[test]
    fn staging_names_differ_within_a_process() {
        let file = Path::new("/project/.craft/project.json");
        assert_ne!(staging(file), staging(file));
        assert_eq!(staging(file).parent(), file.parent());
    }
}
