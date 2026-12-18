//! One-time copy of a host project into Dungeon's private environment
//! directory. The copy is mounted read/write instead of the source, is never
//! refreshed, and nothing is written back to the source.

use crate::{Error, Result};
use std::fs::{self, File, OpenOptions};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

const MAX_DEPTH: usize = 64;

#[derive(Default, Debug)]
pub(crate) struct Report {
    pub(crate) files: u64,
    pub(crate) bytes: u64,
    pub(crate) skipped: Vec<String>,
}

/// Names that look like credentials or secrets. They are never copied.
pub(crate) fn credential_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let key = lower.strip_prefix("id_").is_some_and(|rest| {
        ["rsa", "dsa", "ecdsa", "ed25519"]
            .iter()
            .any(|k| rest.starts_with(k))
    });
    key || lower.starts_with(".env")
        || lower.ends_with(".env")
        || lower.starts_with("credentials")
        || [
            "auth.json",
            "service.json",
            ".codex",
            ".claude",
            ".docker",
            ".kube",
            ".npmrc",
            ".netrc",
            ".pypirc",
            ".git-credentials",
            ".ssh",
            ".gnupg",
            ".aws",
        ]
        .contains(&lower.as_str())
        || [".pem", ".key", ".p12", ".pfx"]
            .iter()
            .any(|suffix| lower.ends_with(suffix))
}

/// Copy `source` into a new directory `target`. Symlinks, special files,
/// credential names and names with control characters are skipped. Directories
/// are opened without following symlinks and walked through their descriptors,
/// so a path swapped for a symlink during the copy is not followed.
pub(crate) fn copy_project(source: &Path, target: &Path) -> Result<Report> {
    let parent = target
        .parent()
        .ok_or_else(|| Error::new("copy target has no parent"))?;
    if fs::symlink_metadata(target).is_ok() {
        return Err(Error::new(format!(
            "{} already exists; choose another --name or remove it",
            target.display()
        )));
    }
    crate::env::private_dir(parent)?;
    let staging = tempfile::Builder::new()
        .prefix(".staging-")
        .tempdir_in(parent)?;
    let root = open_dir(source).map_err(|e| Error::new(format!("{}: {e}", source.display())))?;
    let mut report = Report::default();
    walk(&root, Path::new(""), staging.path(), 0, &mut report)?;
    fs::rename(staging.keep(), target)?;
    Ok(report)
}

#[cfg(unix)]
pub(crate) fn open_dir(path: &Path) -> std::io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(path)
}

#[cfg(unix)]
pub(crate) fn open_file(path: &Path) -> std::io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
}

#[cfg(not(unix))]
pub(crate) fn open_dir(_: &Path) -> std::io::Result<File> {
    Err(std::io::Error::other("project copies need a Linux host"))
}

#[cfg(not(unix))]
pub(crate) fn open_file(_: &Path) -> std::io::Result<File> {
    Err(std::io::Error::other("project copies need a Linux host"))
}

/// Resolve names relative to an open directory rather than a racy path.
pub(crate) fn fd_path(dir: &File) -> PathBuf {
    #[cfg(unix)]
    let fd = std::os::fd::AsRawFd::as_raw_fd(dir);
    #[cfg(not(unix))]
    let fd = {
        let _ = dir;
        -1
    };
    PathBuf::from(format!("/proc/self/fd/{fd}"))
}

fn walk(dir: &File, rel: &Path, out: &Path, depth: usize, report: &mut Report) -> Result<()> {
    if depth >= MAX_DEPTH {
        return Err(Error::new(format!(
            "{}: directory nesting exceeds {MAX_DEPTH}",
            rel.display()
        )));
    }
    let base = fd_path(dir);
    let mut names: Vec<_> = fs::read_dir(&base)?
        .map(|e| e.map(|e| e.file_name()))
        .collect::<std::io::Result<_>>()?;
    names.sort();
    for name in names {
        let shown = rel.join(&name).display().to_string();
        let Some(text) = name.to_str().filter(|t| !t.chars().any(char::is_control)) else {
            report.skipped.push(format!("{shown:?} (unsafe name)"));
            continue;
        };
        if credential_name(text) {
            report.skipped.push(format!("{shown} (credential name)"));
            continue;
        }
        let path = base.join(&name);
        let kind = fs::symlink_metadata(&path)?.file_type();
        if kind.is_dir() {
            let child = match open_dir(&path) {
                Ok(child) => child,
                Err(e) if e.kind() == ErrorKind::PermissionDenied => {
                    report.skipped.push(format!("{shown} (unreadable)"));
                    continue;
                }
                Err(_) => {
                    report
                        .skipped
                        .push(format!("{shown} (changed during copy)"));
                    continue;
                }
            };
            fs::create_dir(out.join(&name))?;
            walk(
                &child,
                &rel.join(&name),
                &out.join(&name),
                depth + 1,
                report,
            )?;
        } else if kind.is_file() {
            let mut file = match open_file(&path) {
                Ok(file) if file.metadata()?.is_file() => file,
                Ok(_) => {
                    report
                        .skipped
                        .push(format!("{shown} (changed during copy)"));
                    continue;
                }
                Err(e) if e.kind() == ErrorKind::PermissionDenied => {
                    report.skipped.push(format!("{shown} (unreadable)"));
                    continue;
                }
                Err(_) => {
                    report
                        .skipped
                        .push(format!("{shown} (changed during copy)"));
                    continue;
                }
            };
            let mut target = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(out.join(&name))?;
            report.bytes += std::io::copy(&mut file, &mut target)?;
            report.files += 1;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = file.metadata()?.permissions().mode() & 0o755;
                target.set_permissions(fs::Permissions::from_mode(mode | 0o600))?;
            }
        } else if kind.is_symlink() {
            report.skipped.push(format!("{shown} (symlink)"));
        } else {
            report.skipped.push(format!("{shown} (special file)"));
        }
    }
    Ok(())
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn copies_regular_files_and_skips_links_specials_and_credentials() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        fs::create_dir_all(src.join("nested/deeper")).unwrap();
        fs::write(src.join("README.md"), "synthetic").unwrap();
        fs::write(src.join("nested/deeper/x.txt"), "x").unwrap();
        fs::write(src.join("run.sh"), "#!/bin/sh\n").unwrap();
        fs::set_permissions(src.join("run.sh"), fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(src.join("id_map.rs"), "synthetic").unwrap();
        for secret in [
            ".env",
            ".env.local",
            "prod.env",
            "id_ed25519",
            "credentials.json",
            ".npmrc",
            "server.pem",
        ] {
            fs::write(src.join(secret), "synthetic").unwrap();
        }
        fs::create_dir(src.join(".ssh")).unwrap();
        fs::write(src.join(".ssh/config"), "synthetic").unwrap();
        fs::write(src.join("bad\nname"), "synthetic").unwrap();
        std::os::unix::fs::symlink("/etc/hostname", src.join("link")).unwrap();
        std::os::unix::fs::symlink("/etc", src.join("nested/dirlink")).unwrap();
        let fifo = std::ffi::CString::new(src.join("pipe").to_str().unwrap()).unwrap();
        // SAFETY: a valid NUL-terminated path in a private temporary directory.
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);

        let target = dir.path().join("copies/app");
        let report = copy_project(&src, &target).unwrap();
        let mut copied = Vec::new();
        let mut stack = vec![target.clone()];
        while let Some(d) = stack.pop() {
            for e in fs::read_dir(d).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() {
                    stack.push(p);
                } else {
                    copied.push(p.strip_prefix(&target).unwrap().display().to_string());
                }
            }
        }
        copied.sort();
        assert_eq!(
            copied,
            ["README.md", "id_map.rs", "nested/deeper/x.txt", "run.sh"]
        );
        assert_eq!(report.files, 4);
        let mode = fs::metadata(target.join("run.sh"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o755);
        let skipped = report.skipped.join("\n");
        for name in [
            ".env",
            "prod.env",
            ".ssh",
            "link",
            "nested/dirlink",
            "pipe",
            "bad\\nname",
        ] {
            assert!(skipped.contains(name), "{name}: {skipped}");
        }
        assert!(
            copy_project(&src, &target).is_err(),
            "existing copy is never replaced"
        );
        assert!(fs::read_dir(dir.path().join("copies")).unwrap().count() == 1);
    }

    #[test]
    fn a_symlinked_source_root_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink("/etc", dir.path().join("link")).unwrap();
        assert!(copy_project(&dir.path().join("link"), &dir.path().join("out")).is_err());
    }
}
