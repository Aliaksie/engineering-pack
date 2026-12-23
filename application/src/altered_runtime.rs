//! Whether the executable answering this hook is the one its package's manifest names: damage,
//! or an update that mixed the files of two versions. An executable that lies about itself is
//! beyond this check; `craft doctor` run from another install compares it from outside.
use craft_platform::host_install;
use serde_json::{Value, json};

/// `{version, runs}` when the running executable is a package's bundled runtime and
/// its digest is not the manifest's. `None` for a match, a development build and anything else
/// that cannot be compared. Reads the whole executable: for a session start only.
pub(crate) fn found() -> Option<Value> {
    let executable = std::env::current_exe().ok()?;
    // `<package>/support/native-bin/<target>/native-bin/craft`.
    let package = executable.ancestors().nth(5)?;
    if !host_install::is_bundle(package) {
        return None;
    }
    let bundle = host_install::bundle(package);
    (bundle["sha256"] == "mismatch").then(|| {
        json!({
            "version": bundle["packVersion"],
            "runs": env!("CARGO_PKG_VERSION"),
        })
    })
}
