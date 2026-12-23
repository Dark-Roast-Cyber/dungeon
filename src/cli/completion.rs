//! Shell completion for commands, dungeon names and folders.

use super::*;

/// Set by the shell script; a general name could turn a command into a silent no-op.
pub(super) const COMPLETE: &str = "_DUNGEON_COMPLETE";

pub(super) fn completion(shell: &str) -> Result<i32> {
    let shells = clap_complete::env::Shells::builtins();
    let shell = shells
        .completer(shell)
        .ok_or_else(|| Error::new(format!("no completion for {shell:?}")))?;
    let mut script = Vec::new();
    shell.write_registration(COMPLETE, "dungeon", "dungeon", "dungeon", &mut script)?;
    print!("{}", String::from_utf8_lossy(&script));
    Ok(0)
}

pub(super) fn dungeon_names() -> Vec<CompletionCandidate> {
    let names = crate::env::list().unwrap_or_default();
    names.into_iter().map(CompletionCandidate::new).collect()
}

/// Projects of the dungeon the typed line selects.
pub(super) fn projects_here(copies: bool) -> Vec<crate::env::Project> {
    // The shell passes the words typed so far as this process's arguments.
    let words: Vec<String> = std::env::args().collect();
    let typed = words
        .windows(2)
        .find(|pair| ["-d", "-e", "--dungeon", "--env"].contains(&pair[0].as_str()))
        .map(|pair| pair[1].clone());
    let env = typed
        .map_or_else(|| implicit_name(None), Ok)
        .and_then(|name| Env::load(&name));
    let projects = env.map(|env| env.config.projects).unwrap_or_default();
    projects
        .into_iter()
        .filter(|p| (p.mode == Mode::Copy) == copies)
        .collect()
}

pub(super) fn shared_folders() -> Vec<CompletionCandidate> {
    projects_here(false)
        .into_iter()
        .map(|p| CompletionCandidate::new(p.path))
        .collect()
}

pub(super) fn copies() -> Vec<CompletionCandidate> {
    projects_here(true)
        .into_iter()
        .map(|p| CompletionCandidate::new(p.name))
        .collect()
}
