//! A stable launcher for a host setting that must run an installed package: a small POSIX
//! script at a path no update removes, which runs the package's own versioned launcher. Hosts
//! remove an older package's folder on update; a setting naming this file keeps working once
//! the launcher points at the current package.
use crate::files;
use std::{
    fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
};

const HEADER: &str = "#!/bin/sh\n# Written by Craft: runs the installed package's launcher. `craft host-setup --apply` and\n# a Craft session start or prompt that finds the package gone point it at the installed one.\n";
const BYTES: usize = 4096;

/// A shell word in single quotes.
pub fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\"'\"'"))
}

/// The value of a shell word exactly as `quote` writes it; `None` for any other word.
pub fn unquote(word: &str) -> Option<String> {
    let inner = word.strip_prefix('\'')?.strip_suffix('\'')?;
    let value = inner.replace("'\"'\"'", "'");
    (quote(&value) == word).then_some(value)
}

/// Where the stable launcher of `package`'s Claude status line lives: under
/// `$XDG_DATA_HOME/craft`, else `~/.local/share/craft`. `None` without either.
pub fn status_line(package: &str) -> Option<PathBuf> {
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| std::env::home_dir().map(|home| home.join(".local/share")))?;
    Some(
        data.join("craft/launchers/claude")
            .join(package)
            .join("statusline"),
    )
}

fn script(launcher: &Path) -> Option<String> {
    let path = launcher
        .to_str()
        .filter(|p| !p.chars().any(char::is_control))?;
    Some(format!("{HEADER}exec {} \"$@\"\n", quote(path)))
}

/// The launcher `file` runs when it is a stable launcher Craft wrote; `None` when it is
/// missing, unreadable or any other file.
pub fn target(file: &Path) -> Option<PathBuf> {
    let bytes = files::read_bounded(file, BYTES).ok()?;
    let text = std::str::from_utf8(&bytes).ok()?;
    let word = text
        .strip_prefix(HEADER)?
        .strip_prefix("exec ")?
        .strip_suffix(" \"$@\"\n")?;
    let target = PathBuf::from(unquote(word)?);
    (script(&target).as_deref() == Some(text)).then_some(target)
}

/// Point the stable launcher `file` at `launcher`, creating it and its folders private to
/// the user. A file there that Craft did not write is refused unchanged. `Ok(true)` when the
/// file changed, `Ok(false)` when it already ran `launcher`.
pub fn point(file: &Path, launcher: &Path) -> io::Result<bool> {
    let text = script(launcher).ok_or_else(|| {
        io::Error::new(
            ErrorKind::InvalidInput,
            "launcher path is not one line of UTF-8",
        )
    })?;
    match fs::symlink_metadata(file) {
        Ok(meta) if !meta.is_file() || target(file).is_none() => {
            return Err(io::Error::new(
                ErrorKind::AlreadyExists,
                format!(
                    "{} is not a launcher Craft wrote; move it away and run setup again",
                    file.display()
                ),
            ));
        }
        Ok(_) if target(file).as_deref() == Some(launcher) => return Ok(false),
        Ok(_) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let directory = file.parent().expect("launcher folder");
    let mut folders: Vec<&Path> = directory
        .ancestors()
        .take_while(|path| !path.exists())
        .collect();
    folders.reverse();
    for folder in folders {
        files::create_private_directory(folder)?;
    }
    files::replace(file, text.as_bytes(), executable())?;
    Ok(true)
}

/// Point `file` at `launcher` only when the launcher it runs is gone: a host update removed
/// the package it named. A file that runs a launcher that still exists is left alone, as is
/// one Craft did not write. `Ok(true)` when it was repointed.
pub fn repoint_if_gone(file: &Path, launcher: &Path) -> io::Result<bool> {
    match target(file) {
        Some(current) if !current.exists() && launcher.is_file() => point(file, launcher),
        _ => Ok(false),
    }
}

/// Runnable and readable by its owner only; elsewhere the defaults of a new file.
fn executable() -> Option<fs::Permissions> {
    #[cfg(unix)]
    return Some(std::os::unix::fs::PermissionsExt::from_mode(0o700));
    #[cfg(not(unix))]
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "craft-host-launcher-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
        fn launcher(&self, name: &str) -> PathBuf {
            let file = self.0.join(name).join("support/craft");
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(&file, "#!/bin/sh\n").unwrap();
            file
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_launcher_is_written_once_read_back_and_repointed_only_when_its_package_is_gone() {
        let f = Fixture::new();
        let file =
            f.0.join("data/craft/launchers/claude/craft-delivery/statusline");
        let old = f.launcher("0.0.12");
        assert!(point(&file, &old).unwrap());
        assert!(
            !point(&file, &old).unwrap(),
            "pointing again changes nothing"
        );
        assert_eq!(target(&file), Some(old.clone()));
        #[cfg(unix)]
        assert_eq!(
            std::os::unix::fs::PermissionsExt::mode(&fs::metadata(&file).unwrap().permissions())
                & 0o777,
            0o700
        );

        let new = f.launcher("0.0.13");
        assert!(
            !repoint_if_gone(&file, &new).unwrap(),
            "a live launcher stays"
        );
        assert_eq!(target(&file), Some(old.clone()));
        fs::remove_dir_all(f.0.join("0.0.12")).unwrap();
        assert!(repoint_if_gone(&file, &new).unwrap());
        assert_eq!(target(&file), Some(new));
    }

    #[test]
    fn a_quote_in_the_path_survives_and_a_foreign_file_is_never_overwritten() {
        let f = Fixture::new();
        let launcher = f.launcher("it's");
        let file = f.0.join("statusline");
        point(&file, &launcher).unwrap();
        assert_eq!(target(&file), Some(launcher.clone()));

        fs::write(&file, "#!/bin/sh\nexec something-else \"$@\"\n").unwrap();
        assert_eq!(target(&file), None);
        assert!(point(&file, &launcher).is_err());
        assert!(!repoint_if_gone(&file, &launcher).unwrap());
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            "#!/bin/sh\nexec something-else \"$@\"\n"
        );
    }
}
