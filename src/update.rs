//! `dungeon update self`. A source install is rebuilt from the checkout that install-local
//! recorded; a release is replaced by the newest one with the install script kept in the program.
use crate::{Error, Result};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

const INSTALLER: &str = include_str!("../scripts/install.sh");
const RELEASES: &str = "https://github.com/Dark-Roast-Cyber/dungeon/releases";

pub(crate) fn run() -> Result<i32> {
    let binary = std::env::current_exe()?;
    match std::fs::read_to_string(binary.with_extension("source")) {
        Ok(source) => rebuild(&binary, Path::new(&source)),
        Err(_) => install(&binary),
    }
}

fn rebuild(binary: &Path, root: &Path) -> Result<i32> {
    if !root.is_absolute() || root.canonicalize()? != root || !root.join("Cargo.lock").is_file() {
        return Err(Error::new(
            "invalid Dungeon source checkout; reinstall from source",
        ));
    }
    crate::ui::say(&format!(
        "Rebuilding Dungeon from {} (current checkout).",
        root.display()
    ));
    let mut script = Command::new("sh");
    script
        .current_dir(root)
        .args(["./scripts/install-local.sh", "--replace", "--bin-dir"])
        .arg(binary.parent().expect("executable has a parent"));
    let status = crate::question::keep_answers(&mut script).status()?;
    Ok(crate::engine::exit_code(status))
}

fn install(binary: &Path) -> Result<i32> {
    if crate::windows::home().is_some() {
        return Err(Error::new(format!(
            "on Windows, download the newest Windows archive from {RELEASES} and unpack it over the folder with dungeon.exe. If you use the desktop app, replace it with the one from the same release"
        )));
    }
    if !cfg!(target_os = "linux") {
        return Err(Error::new(format!(
            "on this system, download the newest files from {RELEASES} and replace {} and, if you use it, the desktop app",
            binary.display()
        )));
    }
    // The script writes only there. Anything else would leave this program old.
    let managed = std::env::var_os("HOME")
        .map(|home| Path::new(&home).join(".local/bin/dungeon"))
        .and_then(|path| path.canonicalize().ok());
    if managed.as_deref() != Some(binary) {
        return Err(Error::new(format!(
            "only an install in ~/.local/bin can update itself, and this is {}. Update it the way you installed it, or install the newest release with: curl -fsSL https://raw.githubusercontent.com/Dark-Roast-Cyber/dungeon/main/scripts/install.sh | sh",
            binary.display()
        )));
    }
    let mut shell = Command::new("sh").arg("-s").stdin(Stdio::piped()).spawn()?;
    let sent = shell
        .stdin
        .take()
        .expect("stdin is piped")
        .write_all(INSTALLER.as_bytes());
    let status = shell.wait()?;
    // A script that stopped early has said why.
    if status.success() {
        sent?;
    }
    Ok(crate::engine::exit_code(status))
}
