//! Windows paths as the Linux program sees them. Only typed folder and file arguments
//! and the working directory are translated, never arguments passed on to an agent.

use super::DISTRO;
use std::path::{Path, PathBuf};

/// What `text`, typed on Windows, names in Linux. `home` is the Windows home there.
pub(crate) fn to_linux(text: &str, home: &Path, drives: &Path) -> Result<PathBuf, String> {
    let unix = text.replace('\\', "/");
    if let Some(share) = unix.strip_prefix("//") {
        let mut parts = share.splitn(3, '/');
        let (server, name) = (parts.next(), parts.next());
        let own = server.is_some_and(|s| {
            s.eq_ignore_ascii_case("wsl.localhost") || s.eq_ignore_ascii_case("wsl$")
        }) && name.is_some_and(|n| n.eq_ignore_ascii_case(DISTRO));
        return if own {
            Ok(Path::new("/").join(parts.next().unwrap_or_default()))
        } else {
            Err(format!(
                "{text} is on the network or in another WSL distribution, which dungeons cannot reach. Use a folder on a drive such as C:"
            ))
        };
    }
    let mut chars = unix.chars();
    if let (Some(drive), Some(':')) = (chars.next(), chars.next())
        && drive.is_ascii_alphabetic()
    {
        let rest = match chars.as_str() {
            "" => "",
            rest if rest.starts_with('/') => rest.trim_start_matches('/'),
            // `C:app` depends on a folder that Windows keeps per drive.
            _ => return Err(format!("{text} needs a \\ after the drive letter")),
        };
        let root = drives.join(drive.to_ascii_lowercase().to_string());
        return real_case(&root, Path::new(rest));
    }
    match unix.strip_prefix('~') {
        Some("") => Ok(home.into()),
        Some(rest) if rest.starts_with('/') => real_case(home, Path::new(&rest[1..])),
        _ => Ok(unix.into()),
    }
}

/// The Windows spelling of a folder on a Windows drive, for messages.
pub(crate) fn from_linux(path: &Path) -> Option<String> {
    spell(path, &super::inside::drives()?)
}

/// A path as other programs on this computer spell it: behind `dungeon.exe` the Windows
/// way, also for folders in WSL.
pub(crate) fn local(path: &Path) -> String {
    let plain = path.display().to_string();
    if super::home().is_none() {
        return plain;
    }
    from_linux(path).unwrap_or_else(|| {
        let rest = plain.replace('/', "\\");
        format!("\\\\wsl.localhost\\{DISTRO}{rest}")
    })
}

fn spell(path: &Path, drives: &Path) -> Option<String> {
    let rest = path.strip_prefix(drives).ok()?.to_str()?;
    let (drive, rest) = rest.split_once('/').unwrap_or((rest, ""));
    (drive.len() == 1).then(|| {
        let rest = rest.replace('/', "\\");
        format!("{}:\\{rest}", drive.to_ascii_uppercase())
    })
}

/// `root/rel` spelled as it is on disk. Windows finds `c:\SRC` and `C:\src` alike, but
/// Dungeon compares paths, for example to recognize shared and private folders.
fn real_case(root: &Path, rel: &Path) -> Result<PathBuf, String> {
    let mut path = root.to_path_buf();
    for part in rel.components() {
        let std::path::Component::Normal(part) = part else {
            path.push(part);
            continue;
        };
        let names: Vec<_> = std::fs::read_dir(&path)
            .map(|dir| dir.flatten().map(|entry| entry.file_name()).collect())
            .unwrap_or_default();
        if names.is_empty() || names.iter().any(|name| name == part) {
            path.push(part);
            continue;
        }
        let wanted = part.to_string_lossy().to_lowercase();
        let same = |name: &&std::ffi::OsString| name.to_string_lossy().to_lowercase() == wanted;
        match names.iter().find(same) {
            Some(name) => path.push(name),
            // Such as the short name `PROGRA~1`.
            None if path.join(part).exists() => {
                return Err(format!(
                    "use the full name of the folder {}",
                    part.display()
                ));
            }
            None => path.push(part),
        }
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_paths_become_the_linux_ones() {
        let at = |text: &str| to_linux(text, Path::new("/mnt/c/Users/me"), Path::new("/mnt"));
        for (typed, linux) in [
            (r"C:\src\my app", "/mnt/c/src/my app"),
            ("d:/src", "/mnt/d/src"),
            ("C:", "/mnt/c"),
            (r"C:\", "/mnt/c"),
            ("~", "/mnt/c/Users/me"),
            (r"~\src", "/mnt/c/Users/me/src"),
            ("~/src", "/mnt/c/Users/me/src"),
            (r".\app\web", "./app/web"),
            (".", "."),
            ("app", "app"),
            ("/home/dungeon/src", "/home/dungeon/src"),
            (
                r"\\wsl.localhost\dungeon\home\dungeon\src",
                "/home/dungeon/src",
            ),
            (r"\\wsl$\Dungeon", "/"),
        ] {
            assert_eq!(at(typed).unwrap(), Path::new(linux), "{typed}");
        }
        for refused in [r"\\server\share", r"\\wsl.localhost\Ubuntu\home", "C:app"] {
            assert!(at(refused).is_err(), "{refused}");
        }
    }

    #[test]
    fn messages_show_the_windows_spelling() {
        let at = |path: &str| spell(Path::new(path), Path::new("/mnt"));
        assert_eq!(at("/mnt/c/src/my app").unwrap(), r"C:\src\my app");
        assert_eq!(at("/mnt/d").unwrap(), r"D:\");
        for linux in ["/home/dungeon/src", "/mnt", "/mnt/wsl/x"] {
            assert_eq!(at(linux), None, "{linux}");
        }
    }

    #[test]
    fn letter_case_follows_the_disk() {
        let root = tempfile::tempdir().unwrap();
        let drive = root.path().join("c");
        std::fs::create_dir_all(drive.join("Users/Me/.ssh")).unwrap();
        let at = |text: &str| to_linux(text, &drive.join("Users/Me"), root.path()).unwrap();
        assert_eq!(at(r"C:\users\ME\.SSH"), drive.join("Users/Me/.ssh"));
        assert_eq!(at(r"~\.SSH"), drive.join("Users/Me/.ssh"));
        assert_eq!(at(r"C:\users\new\Dir"), drive.join("Users/new/Dir"));
        assert_eq!(at(r"C:\users\ME\..\me"), drive.join("Users/Me/../Me"));
    }
}
