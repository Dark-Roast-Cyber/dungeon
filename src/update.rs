//! Source installs update only from the checkout recorded by install-local.
use crate::{Error, Result};
use std::process::Command;

pub(crate) fn run() -> Result<i32> {
    let binary = std::env::current_exe()?;
    let receipt = binary.with_extension("source");
    let source = std::fs::read_to_string(&receipt).map_err(|_| {
        Error::new("Dungeon was not installed from source here. To install the newest release, run: curl -fsSL https://raw.githubusercontent.com/Dark-Roast-Cyber/dungeon/main/scripts/install.sh | sh")
    })?;
    let root = std::path::Path::new(&source);
    if !root.is_absolute() || root.canonicalize()? != root || !root.join("Cargo.lock").is_file() {
        return Err(Error::new(
            "invalid Dungeon source checkout; reinstall from source",
        ));
    }
    crate::ui::say(&format!(
        "Rebuilding Dungeon from {} (current checkout).",
        root.display()
    ));
    let status = Command::new("sh")
        .current_dir(root)
        .args(["./scripts/install-local.sh", "--replace", "--bin-dir"])
        .arg(binary.parent().expect("executable has a parent"))
        .status()?;
    Ok(crate::engine::exit_code(status))
}
