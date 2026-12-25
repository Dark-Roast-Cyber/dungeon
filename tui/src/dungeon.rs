//! Everything this program knows about Dungeon: `dungeon list --json` to read,
//! and running `dungeon` commands in the terminal to act.

use serde::Deserialize;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};

#[derive(Debug, Clone, Deserialize)]
pub struct Dungeon {
    pub name: String,
    pub state: Option<String>,
    #[serde(default)]
    pub needs_recreate: bool,
    pub error: Option<String>,
    pub config: Option<Config>,
}

/// The parts of `config.json` that are shown; other fields are ignored.
#[derive(Debug, Clone, Deserialize)]
pub struct Config {
    pub engine: String,
    pub ssh_port: u16,
    pub image: Option<String>,
    #[serde(default)]
    pub harnesses: Vec<String>,
    pub projects: Vec<Project>,
    pub pids_limit: Option<u32>,
    #[serde(default)]
    pub git_guard: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Project {
    pub name: String,
    pub mode: String,
    pub path: PathBuf,
}

pub fn list() -> Result<Vec<Dungeon>, String> {
    let out = Command::new("dungeon")
        .args(["list", "--json"])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| match e.kind() {
            io::ErrorKind::NotFound => "`dungeon` is not on PATH".into(),
            _ => format!("could not run `dungeon`: {e}"),
        })?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let reason = stderr.lines().next().unwrap_or("no message");
        return Err(format!(
            "`dungeon list --json` failed. Is `dungeon` up to date?\n{reason}"
        ));
    }
    serde_json::from_slice(&out.stdout).map_err(|e| format!("unexpected `dungeon` output: {e}"))
}

/// Run a command with this terminal, so its prompts and progress are its own.
/// Dungeon maps the host directory it runs in to the guest, so `dir` picks the project.
pub fn run(args: &[String], dir: Option<&Path>) -> io::Result<ExitStatus> {
    let mut command = Command::new("dungeon");
    if let Some(dir) = dir {
        command.current_dir(dir);
    }
    command.args(args).status()
}
