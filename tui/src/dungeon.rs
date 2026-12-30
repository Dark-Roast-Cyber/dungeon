//! Everything this program knows about Dungeon: `dungeon list --json` to read,
//! and running `dungeon` commands in the terminal to act.

use serde::Deserialize;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};

/// The parts of `list --json` that are used; other fields are ignored.
#[derive(Debug, Clone, Deserialize)]
pub struct Dungeon {
    pub name: String,
    /// None when it could not be found out; `error` says why.
    pub state: Option<String>,
    pub restart_needed: Option<bool>,
    pub folders: Vec<Folder>,
    pub agents: Vec<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Folder {
    pub path: PathBuf,
    pub name: String,
    pub mode: String,
}

impl Folder {
    pub fn is_copy(&self) -> bool {
        self.mode == "copy"
    }

    /// As `dungeon list` says it.
    pub fn access(&self) -> &str {
        match self.mode.as_str() {
            "live" => "read/write",
            "readonly" => "read-only",
            "copy" => "safe copy",
            other => other,
        }
    }
}

pub fn list() -> Result<Vec<Dungeon>, String> {
    let out = Command::new("dungeon")
        .args(["list", "--json"])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| match e.kind() {
            io::ErrorKind::NotFound => {
                "The dungeon command is not on your PATH. Install Dungeon first.".into()
            }
            _ => format!("The dungeon command does not start: {e}"),
        })?;
    if out.status.success() {
        return serde_json::from_slice(&out.stdout).map_err(|_| {
            "This Dungeon is too old or too new for dungeon-tui. Update both.".to_string()
        });
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    Err(if stderr.contains("'--json'") {
        "This Dungeon is too old for dungeon-tui. Update it.".into()
    } else {
        stderr.trim().trim_start_matches("dungeon: ").to_string()
    })
}

/// Run a command with this terminal, so its questions and progress are its own.
/// Dungeon opens the agent in the folder it is run from.
pub fn run(args: &[String], dir: Option<&Path>) -> io::Result<ExitStatus> {
    let mut command = Command::new("dungeon");
    if let Some(dir) = dir {
        command.current_dir(dir);
    }
    command.args(args).status()
}
