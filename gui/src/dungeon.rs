//! What `dungeon list --json` says. Names and paths are untrusted: clean them with
//! `ui::line` before they are shown.

use std::path::{Path, PathBuf};

use serde::Deserialize;

/// Other fields are ignored.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Dungeon {
    pub name: String,
    /// None when it could not be found out; `error` says why.
    pub state: Option<String>,
    pub restart_needed: Option<bool>,
    pub folders: Vec<Folder>,
    pub agents: Vec<String>,
    pub ssh_port: Option<u16>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Folder {
    pub path: PathBuf,
    pub name: String,
    pub mode: String,
}

impl Dungeon {
    pub fn is_running(&self) -> bool {
        self.state.as_deref() == Some("running")
    }

    pub fn needs_restart(&self) -> bool {
        self.restart_needed == Some(true)
    }

    /// Its state in words.
    pub fn status(&self) -> String {
        match self.state.as_deref() {
            Some(state) => crate::ui::sentence(state),
            None => "Not usable".into(),
        }
    }
}

impl Folder {
    pub fn is_copy(&self) -> bool {
        self.mode == "copy"
    }

    /// What agents can do there.
    pub fn about(&self) -> &str {
        match self.mode.as_str() {
            "live" => "Shared folder. Agents edit your real files.",
            "readonly" => "Shared folder. Agents can read your files, not change them.",
            "copy" => "Safe copy. Agents work on a copy; your files stay as they are.",
            other => other,
        }
    }

    /// Where a terminal on this computer has to start. On Windows, Dungeon runs in WSL and
    /// can name folders as Linux does.
    pub fn place(&self, remote: bool) -> PathBuf {
        if cfg!(windows) && !remote {
            windows_path(&self.path)
        } else {
            self.path.clone()
        }
    }
}

/// `/mnt/c/work` as `C:\work`; anything else unchanged.
fn windows_path(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    let drive = text.strip_prefix("/mnt/").and_then(|rest| {
        let (drive, below) = rest.split_once('/').unwrap_or((rest, ""));
        let is_drive = drive.len() == 1 && drive.as_bytes()[0].is_ascii_alphabetic();
        is_drive.then(|| format!("{}:\\{}", drive.to_uppercase(), below.replace('/', "\\")))
    });
    drive.map_or_else(|| path.to_path_buf(), PathBuf::from)
}

/// A path with `~` for the home, as Dungeon shows it.
pub fn tilde(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(below) if below.as_os_str().is_empty() => "~".into(),
        Ok(below) if !home.as_os_str().is_empty() => {
            // As the path itself is written: Windows takes both.
            let path = path.to_string_lossy();
            let separator = if path.contains('\\') { '\\' } else { '/' };
            format!("~{separator}{}", below.display())
        }
        _ => path.display().to_string(),
    }
}

/// An agent's own name.
pub fn agent(command: &str) -> String {
    match command {
        "opencode" => "OpenCode".into(),
        "claude" => "Claude Code".into(),
        "codex" => "Codex".into(),
        other => crate::ui::line(other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_names_of_windows_folders_are_translated() {
        for (linux, windows) in [
            ("/mnt/c/Users/me/my app", r"C:\Users\me\my app"),
            ("/mnt/d", r"D:\"),
            ("/mnt/data/app", "/mnt/data/app"),
            ("/home/me", "/home/me"),
        ] {
            assert_eq!(windows_path(linux.as_ref()), PathBuf::from(windows));
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_home_is_a_tilde() {
        let short = |path: &str| tilde(path.as_ref(), "/home/me".as_ref());
        assert_eq!(short("/home/me"), "~");
        assert_eq!(short("/home/me/src/app"), "~/src/app");
        assert_eq!(short("/home/meow"), "/home/meow");
        assert_eq!(tilde("/srv".as_ref(), "".as_ref()), "/srv");
    }
}
