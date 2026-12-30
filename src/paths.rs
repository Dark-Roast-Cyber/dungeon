//! Folders on the host and where they appear in the container: the homes, Dungeon's own
//! private files, which folders may be shared, and which paths the container can use.

use crate::{Error, Result};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Guest home in older dungeons, and wherever the host path cannot be used.
const PLAIN_HOME: &str = "/home/dungeon";

pub(crate) fn home() -> Result<PathBuf> {
    match std::env::var_os("HOME").map(PathBuf::from) {
        Some(home) if home.is_absolute() => Ok(home),
        _ => Err(Error::new("HOME must be an absolute path")),
    }
}

pub(crate) fn config_home() -> Result<PathBuf> {
    match std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from) {
        Some(path) if path.is_absolute() => Ok(path),
        _ => Ok(home()?.join(".config")),
    }
}

pub(crate) fn root() -> Result<PathBuf> {
    Ok(config_home()?.join("dungeon"))
}

/// The home the user knows as `~`: the Windows one behind `dungeon.exe`, where
/// Dungeon itself lives in another home in Linux.
pub(crate) fn user_home() -> PathBuf {
    crate::windows::home()
        .map(|home| fs::canonicalize(&home).unwrap_or(home))
        .unwrap_or_else(host_home)
}

/// The host home as project paths spell it (they are canonical).
pub(crate) fn host_home() -> PathBuf {
    let home = home().unwrap_or_default();
    fs::canonicalize(&home).unwrap_or(home)
}

/// A host path for display, with `~` for the home.
pub(crate) fn tilde(path: &Path) -> String {
    let text = match path.strip_prefix(user_home()) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".into(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => {
            crate::windows::paths::from_linux(path).unwrap_or_else(|| path.display().to_string())
        }
    };
    crate::ui::clean(&text)
}

/// An existing folder without links in its path.
pub(crate) fn real_folder(path: &Path) -> Result<PathBuf> {
    let real = fs::canonicalize(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => Error::new(format!("there is no folder {}", tilde(path))),
        _ => Error::new(format!("{}: {e}", tilde(path))),
    })?;
    if real.is_dir() {
        Ok(real)
    } else {
        Err(Error::new(format!("{} is not a folder", tilde(&real))))
    }
}

/// True for a directory of settings, such as `~/.config/opencode`, that programs
/// on the host load.
pub(crate) fn is_settings(path: &Path) -> bool {
    path.strip_prefix(user_home())
        .ok()
        .and_then(|rest| rest.to_str())
        .is_some_and(|rest| rest.starts_with('.'))
}

/// Projects are explicit live directories. Refuse the host home, its ancestors,
/// and Dungeon's own private state so a project cannot become host-home sharing.
pub(crate) fn check_project_path(path: &Path) -> Result<()> {
    let text = path.to_str().filter(|t| safe_path_text(t)).ok_or_else(|| {
        Error::new(format!(
            "{} cannot be shared: its path has a comma, quote or unusual character",
            path.display()
        ))
    })?;
    let shown = tilde(path);
    if !path.is_absolute() || text == "/" {
        return Err(Error::new(format!(
            "{shown} cannot be shared; name a folder inside it"
        )));
    }
    let home = home()?;
    if home.starts_with(path) || user_home().starts_with(path) {
        return Err(Error::new(format!(
            "{shown} cannot be shared: that would give agents your whole home. Share a folder inside it"
        )));
    }
    // Project paths are canonical, so a login directory that is a link, as with
    // dotfiles kept elsewhere, is compared at its real place too.
    let places = |dir: PathBuf| fs::canonicalize(&dir).into_iter().chain([dir]);
    if places(root()?).any(|root| path.starts_with(&root) || root.starts_with(path)) {
        return Err(Error::new(format!(
            "{shown} cannot be shared: it holds Dungeon's own settings and keys"
        )));
    }
    // Refused with everything below and above them: logins, keys and databases.
    const PRIVATE: &[&str] = &[
        ".ssh",
        ".gnupg",
        ".aws",
        ".azure",
        ".docker",
        ".kube",
        ".cache",
        ".config/gh",
        ".config/gcloud",
        ".config/containers",
        ".local/bin",
        ".local/lib",
        ".local/share/opencode",
        ".local/share/containers",
        ".local/share/keyrings",
        ".local/state/opencode",
        // Program data and logins on Windows.
        "AppData",
    ];
    // These hold logins themselves; directories below them can be shared.
    const LOGINS: &[&str] = &[".claude", ".codex"];
    let homes = [home.clone(), host_home(), user_home()];
    let refused = homes.iter().any(|home| {
        PRIVATE
            .iter()
            .flat_map(|dir| places(home.join(dir)))
            .any(|dir| path.starts_with(&dir) || dir.starts_with(path))
            || LOGINS
                .iter()
                .flat_map(|dir| places(home.join(dir)))
                .any(|dir| dir.starts_with(path))
    });
    if refused {
        return Err(Error::new(format!(
            "{shown} cannot be shared: it holds logins, keys or program data. Share only the settings folder you need, such as ~/.config/opencode"
        )));
    }
    Ok(())
}

/// Text that can be passed safely inside an engine `--mount` value.
pub(crate) fn safe_path_text(text: &str) -> bool {
    !text.is_empty() && !text.chars().any(|c| c.is_control() || c == ',' || c == '"')
}

/// The guest's home directory: the same path as the host's, so `~` means the
/// same on both sides. Only the path is shared; the content is the guest's own.
pub(crate) fn guest_home() -> &'static str {
    static HOME: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    HOME.get_or_init(|| home_in_guest(&host_home()))
}

fn home_in_guest(host_home: &Path) -> String {
    let usable = |text: &&str| {
        // It becomes part of the image recipe and of PATH.
        text.chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-@+".contains(c))
            && host_home.components().count() > 2
            && ![
                "/root",
                "/workspace",
                "/etc",
                "/usr",
                "/proc",
                "/sys",
                "/dev",
                "/run",
            ]
            .iter()
            .any(|system| host_home.starts_with(system))
    };
    host_home
        .to_str()
        .filter(usable)
        .unwrap_or(PLAIN_HOME)
        .to_string()
}

/// True when mounting at `path` hides nothing the guest system needs. In the
/// guest home a named directory replaces the guest's own, except Dungeon's.
pub(crate) fn free_in_guest(path: &Path, host_home: &Path) -> bool {
    const SYSTEM: &[&str] = &[
        "bin",
        "boot",
        "dev",
        "etc",
        "lib",
        "lib32",
        "lib64",
        "libx32",
        "proc",
        "root",
        "run",
        "sbin",
        "sys",
        "tmp",
        "usr",
        "var",
        "workspace",
    ];
    let guest_home = home_in_guest(host_home);
    let guest_home = Path::new(&guest_home);
    if guest_home.starts_with(path) {
        return false;
    }
    if path.starts_with(guest_home) {
        return guest_home == host_home && !path.starts_with(guest_home.join(".dungeon"));
    }
    if path.starts_with(PLAIN_HOME) {
        return false;
    }
    let top = path.components().nth(1).map(|c| c.as_os_str());
    let system = top.is_none_or(|top| SYSTEM.iter().any(|name| top == *name));
    let in_home = host_home.components().count() > 1 && path.starts_with(host_home);
    // Some hosts keep homes in /var/home; /root is the guest's own.
    !system || (in_home && !path.starts_with("/root"))
}

pub(crate) fn private_dir(path: &Path) -> Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)?;
    Ok(())
}

/// Write a private file atomically within its directory.
pub(crate) fn write_private(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| Error::new("private file has no parent"))?;
    private_dir(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|e| Error::new(e.to_string()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_paths_are_kept_unless_they_hide_guest_files() {
        let free = |path: &str, home: &str| free_in_guest(Path::new(path), Path::new(home));
        assert!(free("/home/me/src/app", "/home/me"));
        assert!(free("/srv/app", "/home/me"));
        assert!(free("/var/home/me/app", "/var/home/me"));
        for path in ["/usr/src/app", "/etc/app", "/tmp/app", "/var/lib/app"] {
            assert!(!free(path, "/home/me"), "{path}");
        }
        assert!(!free("/root/app", "/root"));
        assert!(!free("/home/dungeon/app", "/home/me"));
        // In the guest home a named directory wins, except over Dungeon's own.
        assert!(free("/home/me/.config/opencode", "/home/me"));
        assert!(!free("/home/me/.dungeon", "/home/me"));
        assert!(!free("/home/me", "/home/me"));
    }

    #[test]
    fn guest_home_has_the_host_path_when_an_image_can_use_it() {
        let at = |home: &str| home_in_guest(Path::new(home));
        for home in ["/home/me", "/var/home/me", "/Users/me.x"] {
            assert_eq!(at(home), home);
        }
        for home in [
            "/",
            "/data",
            "/root",
            "/root/x",
            "/usr/me",
            "/home/a b",
            "/home/$x",
        ] {
            assert_eq!(at(home), PLAIN_HOME, "{home}");
        }
    }

    #[test]
    fn text_that_breaks_a_mount_option_is_refused() {
        assert!(!safe_path_text("/a,b"));
        assert!(!safe_path_text("/a\nb"));
        assert!(!safe_path_text("/a\"b"));
        assert!(safe_path_text("/a b/c:d"));
    }
}
