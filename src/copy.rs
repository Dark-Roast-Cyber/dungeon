//! One-time copy of a host project into Dungeon's private environment
//! directory. The copy is mounted read/write instead of the source and is
//! never refreshed. Guest changes reach the source only through a reviewed
//! write-back of working files against the baseline recorded at copy time.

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
    /// What was copied, as the starting point for a later write-back.
    pub(crate) baseline: Manifest,
}

/// Relative path -> SHA-256 of every regular file a write-back may touch.
pub(crate) type Manifest = std::collections::BTreeMap<String, String>;

#[derive(Default)]
pub(crate) struct Scan {
    pub(crate) files: Manifest,
    /// Entries that exist but are never written back: (relative path, reason).
    pub(crate) skipped: Vec<(String, &'static str)>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Kind {
    Added,
    Modified,
    Deleted,
}

#[derive(Debug)]
pub(crate) struct Change {
    pub(crate) rel: String,
    pub(crate) kind: Kind,
    /// The reviewed content of an added or modified file.
    hash: Option<String>,
    /// Why the host file cannot be replaced or removed safely.
    pub(crate) conflict: Option<&'static str>,
}

#[derive(Default)]
pub(crate) struct Applied {
    pub(crate) written: u64,
    pub(crate) deleted: u64,
    pub(crate) failed: Vec<String>,
}

fn hash(file: &mut File) -> std::io::Result<String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    Ok(data_encoding::HEXLOWER.encode(&hasher.finalize()))
}

/// Hash the regular files under `root` with the copy rules. `.git` is left
/// out as well: a write-back carries working files, never repository data
/// such as hooks or configuration.
pub(crate) fn scan(root: &Path) -> Result<Scan> {
    let dir = open_dir(root).map_err(|e| Error::new(format!("{}: {e}", root.display())))?;
    let mut scan = Scan::default();
    scan_dir(&dir, "", 0, &mut scan)?;
    Ok(scan)
}

fn scan_dir(dir: &File, rel: &str, depth: usize, scan: &mut Scan) -> Result<()> {
    if depth >= MAX_DEPTH {
        return Err(Error::new(format!(
            "{rel}: directory nesting exceeds {MAX_DEPTH}"
        )));
    }
    let base = fd_path(dir);
    let mut names: Vec<_> = fs::read_dir(&base)?
        .map(|e| e.map(|e| e.file_name()))
        .collect::<std::io::Result<_>>()?;
    names.sort();
    for name in names {
        let Some(text) = name.to_str().filter(|t| !t.chars().any(char::is_control)) else {
            scan.skipped
                .push((format!("{rel}{}", name.display()), "unsafe name"));
            continue;
        };
        let path_rel = format!("{rel}{text}");
        let path = base.join(&name);
        let kind = fs::symlink_metadata(&path)?.file_type();
        let reason = if text == ".git" {
            "repository data"
        } else if credential_name(text) {
            "may hold credentials"
        } else if kind.is_dir() {
            match open_dir(&path) {
                Ok(child) => {
                    scan_dir(&child, &format!("{path_rel}/"), depth + 1, scan)?;
                    continue;
                }
                Err(_) => "unreadable",
            }
        } else if kind.is_file() {
            match open_file(&path) {
                Ok(mut file) if file.metadata()?.is_file() => {
                    scan.files.insert(path_rel, hash(&mut file)?);
                    continue;
                }
                _ => "unreadable",
            }
        } else if kind.is_symlink() {
            "symlink"
        } else {
            "special file"
        };
        scan.skipped.push((path_rel, reason));
    }
    Ok(())
}

enum Host {
    Missing,
    NotAFile,
    File(String),
}

/// Open the directory holding `rel` under `root` without following symlinks.
fn open_parent(root: &Path, rel: &str, create: bool) -> std::io::Result<(File, String)> {
    let mut dir = open_dir(root)?;
    let mut parts: Vec<&str> = rel.split('/').collect();
    let name = parts.pop().unwrap_or_default().to_string();
    for part in parts {
        let path = fd_path(&dir).join(part);
        dir = match open_dir(&path) {
            Err(e) if create && e.kind() == ErrorKind::NotFound => {
                fs::create_dir(&path)?;
                open_dir(&path)?
            }
            other => other?,
        };
    }
    Ok((dir, name))
}

fn host_state(source: &Path, rel: &str) -> Result<Host> {
    let (dir, name) = match open_parent(source, rel, false) {
        Ok(found) => found,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Host::Missing),
        Err(_) => return Ok(Host::NotAFile),
    };
    let path = fd_path(&dir).join(name);
    match fs::symlink_metadata(&path) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Host::Missing),
        Err(e) => Err(e.into()),
        Ok(meta) if !meta.is_file() => Ok(Host::NotAFile),
        Ok(_) => Ok(Host::File(hash(&mut open_file(&path)?)?)),
    }
}

/// What the guest changed in `copy` since `baseline`, checked against the
/// current host `source`. A host file that also changed is a conflict.
pub(crate) fn changes(
    source: &Path,
    copy: &Path,
    baseline: &Manifest,
) -> Result<(Vec<Change>, Scan)> {
    let scan = scan(copy)?;
    let mut changes = Vec::new();
    for (rel, new) in &scan.files {
        let base = baseline.get(rel);
        let kind = match base {
            None => Kind::Added,
            Some(base) if base != new => Kind::Modified,
            Some(_) => continue,
        };
        let conflict = match (kind, host_state(source, rel)?) {
            (_, Host::File(host)) if &host == new => continue,
            (Kind::Added, Host::Missing) => None,
            (Kind::Added, _) => Some("also exists in your folder"),
            (_, Host::File(host)) if Some(&host) == base => None,
            (_, Host::Missing) => Some("deleted in your folder"),
            _ => Some("changed in your folder"),
        };
        changes.push(Change {
            rel: rel.clone(),
            kind,
            hash: Some(new.clone()),
            conflict,
        });
    }
    for (rel, base) in baseline {
        // A path the guest turned into a symlink or special file is not a deletion.
        if scan.files.contains_key(rel) || hidden(&scan, rel) {
            continue;
        }
        let conflict = match host_state(source, rel)? {
            Host::Missing => continue,
            Host::File(host) if &host == base => None,
            _ => Some("changed in your folder"),
        };
        changes.push(Change {
            rel: rel.clone(),
            kind: Kind::Deleted,
            hash: None,
            conflict,
        });
    }
    changes.sort_by(|a, b| a.rel.cmp(&b.rel));
    Ok((changes, scan))
}

/// Write reviewed, conflict-free changes to the host and advance the baseline.
pub(crate) fn apply(
    source: &Path,
    copy: &Path,
    changes: &[Change],
    baseline: &mut Manifest,
) -> Applied {
    let mut applied = Applied::default();
    for change in changes.iter().filter(|c| c.conflict.is_none()) {
        match apply_one(source, copy, change, baseline.get(&change.rel)) {
            Err(e) => applied.failed.push(format!("{}: {e}", change.rel)),
            Ok(()) => match &change.hash {
                Some(hash) => {
                    baseline.insert(change.rel.clone(), hash.clone());
                    applied.written += 1;
                }
                None => {
                    baseline.remove(&change.rel);
                    applied.deleted += 1;
                }
            },
        }
    }
    applied
}

fn apply_one(source: &Path, copy: &Path, change: &Change, base: Option<&String>) -> Result<()> {
    // The review can stay open for minutes while the host file changes.
    let unchanged = match host_state(source, &change.rel)? {
        Host::Missing => base.is_none(),
        Host::File(host) => Some(&host) == base,
        Host::NotAFile => false,
    };
    if !unchanged {
        return Err(Error::new(
            "changed in your folder meanwhile, so it was left alone; run the command again",
        ));
    }
    transfer(copy, source, &change.rel, change.hash.as_deref())
}

#[derive(Default)]
pub(crate) struct Refreshed {
    pub(crate) updated: u64,
    pub(crate) removed: u64,
    /// Files that differ on both sides and were left alone.
    pub(crate) differing: u64,
}

fn hidden(scan: &Scan, rel: &str) -> bool {
    scan.skipped
        .iter()
        .any(|(skipped, _)| rel == skipped || rel.starts_with(&format!("{skipped}/")))
}

/// Bring host changes into a copy for files the guest has not touched, so a
/// reopened copy is not stale. Files changed on both sides are left alone.
pub(crate) fn refresh(source: &Path, copy: &Path, baseline: &mut Manifest) -> Result<Refreshed> {
    let (host, guest) = (scan(source)?, scan(copy)?);
    let mut done = Refreshed::default();
    for (rel, new) in &host.files {
        let (base, theirs) = (baseline.get(rel), guest.files.get(rel));
        if base == Some(new) {
            continue;
        }
        if theirs == Some(new) {
            baseline.insert(rel.clone(), new.clone());
        } else if theirs == base && transfer(source, copy, rel, Some(new)).is_ok() {
            baseline.insert(rel.clone(), new.clone());
            done.updated += 1;
        } else {
            done.differing += 1;
        }
    }
    let gone: Vec<String> = baseline
        .keys()
        .filter(|rel| !host.files.contains_key(*rel) && !hidden(&host, rel))
        .cloned()
        .collect();
    for rel in gone {
        match guest.files.get(&rel) {
            None if !hidden(&guest, &rel) => {}
            Some(theirs)
                if Some(theirs) == baseline.get(&rel)
                    && transfer(source, copy, &rel, None).is_ok() =>
            {
                done.removed += 1;
            }
            _ => {
                done.differing += 1;
                continue;
            }
        }
        baseline.remove(&rel);
    }
    Ok(done)
}

/// Copy `rel` from one tree to the other, or remove it there when `expected`
/// is `None`. Neither side's symlinks are followed.
#[cfg(unix)]
fn transfer(from: &Path, to: &Path, rel: &str, expected: Option<&str>) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let (target_dir, name) = open_parent(to, rel, expected.is_some())?;
    let target = fd_path(&target_dir).join(&name);
    if expected.is_none() {
        return Ok(fs::remove_file(target)?);
    }
    let (from_dir, _) = open_parent(from, rel, false)?;
    let mut input = open_file(&fd_path(&from_dir).join(&name))?;
    let meta = input.metadata()?;
    if !meta.is_file() {
        return Err(Error::new("no longer a regular file"));
    }
    let mut temp = tempfile::Builder::new()
        .prefix(".dungeon-apply-")
        .tempfile_in(fd_path(&target_dir))?;
    std::io::copy(&mut input, temp.as_file_mut())?;
    // The guest can still write the copy. Only the reviewed bytes reach the host.
    if Some(hash(&mut temp.reopen()?)?.as_str()) != expected {
        return Err(Error::new(
            "changed in the copy meanwhile, so it was left alone; run the command again",
        ));
    }
    let mode = (meta.permissions().mode() & 0o755) | 0o600;
    temp.as_file()
        .set_permissions(fs::Permissions::from_mode(mode))?;
    temp.persist(&target).map_err(|e| e.error)?;
    Ok(())
}

#[cfg(not(unix))]
fn transfer(_: &Path, _: &Path, _: &str, _: Option<&str>) -> Result<()> {
    Err(Error::new("project write-back needs a Linux host"))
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
    report.baseline = scan(staging.path())?.files;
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
            report
                .skipped
                .push(format!("{shown} (may hold credentials)"));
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
    fn write_back_applies_reviewed_working_files_and_refuses_conflicts_and_guest_tricks() {
        let dir = tempfile::tempdir().unwrap();
        let (src, target) = (dir.path().join("src"), dir.path().join("copies/app"));
        fs::create_dir_all(src.join("sub")).unwrap();
        for (name, text) in [
            ("keep.txt", "same"),
            ("edit.txt", "old"),
            ("gone.txt", "old"),
            ("both.txt", "old"),
            ("sub/linked.txt", "old"),
        ] {
            fs::write(src.join(name), text).unwrap();
        }
        fs::create_dir(src.join(".git")).unwrap();
        fs::write(src.join(".git/config"), "host").unwrap();
        let mut baseline = copy_project(&src, &target).unwrap().baseline;
        assert!(baseline.contains_key("sub/linked.txt") && !baseline.contains_key(".git/config"));

        // Guest side.
        fs::write(target.join("edit.txt"), "new").unwrap();
        fs::remove_file(target.join("gone.txt")).unwrap();
        fs::write(target.join("both.txt"), "guest").unwrap();
        fs::create_dir(target.join("made")).unwrap();
        fs::write(target.join("made/run.sh"), "#!/bin/sh\n").unwrap();
        fs::set_permissions(
            target.join("made/run.sh"),
            fs::Permissions::from_mode(0o777),
        )
        .unwrap();
        fs::write(target.join(".git/config"), "guest").unwrap();
        fs::create_dir(target.join(".git/hooks")).unwrap();
        fs::write(target.join(".git/hooks/pre-commit"), "guest").unwrap();
        fs::write(target.join(".npmrc"), "guest").unwrap();
        fs::remove_dir_all(target.join("sub")).unwrap();
        std::os::unix::fs::symlink("/etc", target.join("sub")).unwrap();
        std::os::unix::fs::symlink("/etc/hostname", target.join("escape")).unwrap();
        // Host side.
        fs::write(src.join("both.txt"), "host").unwrap();

        let (found, scan) = changes(&src, &target, &baseline).unwrap();
        let shown: Vec<_> = found
            .iter()
            .map(|c| (c.rel.as_str(), c.kind, c.conflict.is_some()))
            .collect();
        assert_eq!(
            shown,
            [
                ("both.txt", Kind::Modified, true),
                ("edit.txt", Kind::Modified, false),
                ("gone.txt", Kind::Deleted, false),
                ("made/run.sh", Kind::Added, false),
            ]
        );
        for name in [".git", ".npmrc", "sub", "escape"] {
            assert!(scan.skipped.iter().any(|(rel, _)| rel == name), "{name}");
        }

        // A host file edited while the review was open is kept.
        fs::write(src.join("gone.txt"), "edited").unwrap();
        fs::write(src.join("made"), "in the way").unwrap();
        let late = apply(&src, &target, &found[2..], &mut baseline);
        assert_eq!((late.written, late.deleted, late.failed.len()), (0, 0, 2));
        assert_eq!(fs::read_to_string(src.join("gone.txt")).unwrap(), "edited");
        fs::write(src.join("gone.txt"), "old").unwrap();
        fs::remove_file(src.join("made")).unwrap();

        // Content swapped after review is not written.
        fs::write(target.join("edit.txt"), "swapped").unwrap();
        let applied = apply(&src, &target, &found, &mut baseline);
        assert_eq!((applied.written, applied.deleted), (1, 1));
        assert!(applied.failed[0].contains("changed in the copy"));
        assert_eq!(fs::read_to_string(src.join("edit.txt")).unwrap(), "old");
        assert_eq!(fs::read_to_string(src.join("both.txt")).unwrap(), "host");
        assert_eq!(
            fs::read_to_string(src.join("sub/linked.txt")).unwrap(),
            "old"
        );
        assert_eq!(fs::read_to_string(src.join(".git/config")).unwrap(), "host");
        assert!(!src.join("gone.txt").exists() && !src.join(".npmrc").exists());
        assert!(!src.join(".git/hooks").exists() && !src.join("escape").exists());
        let mode = fs::metadata(src.join("made/run.sh"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o755);
        assert_eq!(
            fs::read_dir(&src).unwrap().count(),
            6,
            "no temporary files remain"
        );

        // The baseline advanced: a second pass offers only what is left.
        let (again, _) = changes(&src, &target, &baseline).unwrap();
        let left: Vec<_> = again.iter().map(|c| c.rel.as_str()).collect();
        assert_eq!(left, ["both.txt", "edit.txt"]);
    }

    #[test]
    fn a_symlinked_source_root_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink("/etc", dir.path().join("link")).unwrap();
        assert!(copy_project(&dir.path().join("link"), &dir.path().join("out")).is_err());
    }
}
