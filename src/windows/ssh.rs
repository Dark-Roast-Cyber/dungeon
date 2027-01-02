//! SSH names for Windows programs. They use Windows' own OpenSSH, which cannot read
//! Dungeon's files in Linux (it refuses keys on a network path), so those files are
//! copied to `~/.ssh/dungeon` in the Windows home. The key opens only its dungeon, and
//! only from this computer.

use crate::env::Env;
use crate::{Result, ssh};
use std::fs;
use std::path::{Path, PathBuf};

const INCLUDE: &str = "Include dungeon/config";

fn folder(home: &Path) -> PathBuf {
    home.join(".ssh/dungeon")
}

/// The copy of a dungeon's key that Windows programs use, once `set_up` has run.
pub(crate) fn key_path(home: &Path, dungeon: &str) -> PathBuf {
    folder(home).join(dungeon)
}

/// Give Windows programs the SSH name of every started dungeon.
pub(crate) fn set_up(home: &Path) -> Result<()> {
    fs::create_dir_all(folder(home))?;
    write(home)?;
    let config = home.join(".ssh/config");
    let current = match fs::read(&config) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        result => result?,
    };
    let included = String::from_utf8_lossy(&current)
        .lines()
        .any(|line| line.trim() == INCLUDE);
    if !included {
        // First, because an earlier `Host *` block would win or swallow it.
        let mut text = format!("{INCLUDE}\n\n").into_bytes();
        text.extend(current);
        fs::write(&config, text)?;
    }
    Ok(())
}

/// Bring the copies up to date once `set_up` has made them. Dungeon's keys, ports and
/// host keys change with `key --rotate`, a new dungeon or `destroy`.
pub(crate) fn refresh() {
    let Some(home) = super::home() else { return };
    if folder(&home).is_dir()
        && let Err(e) = write(&home)
    {
        crate::ui::warn(&format!(
            "Windows apps may not connect: could not update {}: {e}",
            crate::paths::tilde(&folder(&home))
        ));
    }
}

fn write(home: &Path) -> Result<()> {
    let folder = folder(home);
    let mut config = String::from("# Written by Dungeon; changes here are lost.\n");
    let mut kept = vec!["config".to_string()];
    for name in crate::env::list()? {
        let Ok(env) = Env::load(&name) else { continue };
        // Known once the dungeon has started.
        let Ok(host_key) = fs::read(ssh::known_hosts(&env)) else {
            continue;
        };
        let known = format!("{name}.known_hosts");
        replace(&folder.join(&known), &host_key)?;
        replace(&folder.join(&name), &fs::read(ssh::key_path(&env))?)?;
        config.push_str(&ssh::render_host(
            &env,
            &format!("~/.ssh/dungeon/{name}"),
            &format!("~/.ssh/dungeon/{known}"),
        ));
        kept.extend([name, known]);
    }
    replace(&folder.join("config"), config.as_bytes())?;
    // The folder is Dungeon's own; what is left belongs to deleted dungeons.
    for entry in fs::read_dir(&folder)?.flatten() {
        if !kept.iter().any(|name| entry.file_name() == **name) {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

/// Written only when different: an open SSH connection may hold the file on Windows.
fn replace(path: &Path, bytes: &[u8]) -> Result<()> {
    if fs::read(path).is_ok_and(|current| current == bytes) {
        return Ok(());
    }
    Ok(fs::write(path, bytes)?)
}
