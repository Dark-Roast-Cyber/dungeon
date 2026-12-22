//! Reviewed, selective copy of static OpenCode configuration. Bytes are copied
//! into a private host snapshot after review and mounted read-only in the guest.
//! Credentials, native databases and session state are never selected; guest
//! login and preferences stay guest-owned. Nothing is written back to the host.

use crate::env::{Env, config_home, private_dir};
use crate::{Error, Result, ui};
use std::fs;
use std::io::BufRead;
use std::path::{Path, PathBuf};

const FILES: &[&str] = &["AGENTS.md", "opencode.json", "opencode.jsonc"];
const DIRS: &[&str] = &[
    "agent", "agents", "command", "commands", "skill", "skills", "plugin", "plugins", "tool",
    "tools", "theme", "themes",
];
/// Files that may embed provider keys are only copied when named explicitly.
const EXPLICIT_ONLY: &[&str] = &["opencode.json", "opencode.jsonc"];
const EXTENSIONS: &[&str] = &["plugin", "plugins", "tool", "tools"];
const OMITTED: &str = "Skipped OpenCode directories:";
const MAX_FILE: u64 = 4 << 20;
const MAX_TOTAL: u64 = 32 << 20;
const MAX_FILES: usize = 4096;
const MAX_DEPTH: usize = 16;

pub(crate) fn validate_entry(entry: &str) -> Result<()> {
    if FILES.contains(&entry) || DIRS.contains(&entry) {
        Ok(())
    } else {
        Err(Error::new(format!(
            "{entry:?} is not a reviewed OpenCode static entry; choose from {}",
            FILES
                .iter()
                .chain(DIRS)
                .copied()
                .collect::<Vec<_>>()
                .join(", ")
        )))
    }
}

pub(crate) fn snapshot_dir(env: &Env) -> PathBuf {
    env.dir.join("import").join("opencode")
}

pub(crate) fn source_dir() -> Result<PathBuf> {
    Ok(config_home()?.join("opencode"))
}

/// Names that are never copied, wherever they appear.
fn excluded(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    crate::copy::credential_name(name)
        || [".git", "node_modules"].contains(&lower.as_str())
        || lower.starts_with("id_")
        || [".db", ".sqlite", ".sqlite3", ".db-wal", ".db-shm"]
            .iter()
            .any(|suffix| lower.ends_with(suffix))
}

/// Editor, linter and repository state inside a selected directory is not
/// OpenCode configuration.
fn tooling_dir(rel: &Path) -> bool {
    rel.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|name| name.starts_with('.') || name == "__pycache__")
}

#[derive(Default, Debug)]
pub(crate) struct Selection {
    omitted_extensions: Vec<String>,
    pub(crate) entries: Vec<String>,
    pub(crate) files: Vec<(PathBuf, u64)>,
    pub(crate) skipped: Vec<String>,
    total: u64,
}

impl Selection {
    fn warn_extensions(&self, env: &Env) {
        ui::omitted(
            OMITTED,
            &self.omitted_extensions,
            &opt_in(env, &self.omitted_extensions),
        );
    }

    fn walk(&mut self, root: &Path, rel: &Path, depth: usize) -> Result<()> {
        let path = root.join(rel);
        let meta = fs::symlink_metadata(&path)?;
        let shown = rel.display().to_string();
        if rel
            .file_name()
            .and_then(|n| n.to_str())
            .is_none_or(excluded)
        {
            self.skipped.push(format!("{shown} (excluded name)"));
        } else if meta.file_type().is_symlink() {
            self.skipped.push(format!("{shown} (symlink)"));
        } else if meta.is_dir() && depth > 0 && tooling_dir(rel) {
            self.skipped
                .push(format!("{shown} (hidden or cache directory)"));
        } else if meta.is_dir() {
            if depth >= MAX_DEPTH {
                return Err(Error::new(format!(
                    "{shown}: directory nesting exceeds {MAX_DEPTH}"
                )));
            }
            let mut children: Vec<_> = fs::read_dir(&path)?
                .map(|e| e.map(|e| e.file_name()))
                .collect::<std::io::Result<_>>()?;
            children.sort();
            for child in children {
                self.walk(root, &rel.join(child), depth + 1)?;
            }
        } else if meta.is_file() {
            if meta.len() > MAX_FILE {
                self.skipped.push(format!("{shown} (larger than 4 MiB)"));
                return Ok(());
            }
            self.total += meta.len();
            if self.total > MAX_TOTAL || self.files.len() >= MAX_FILES {
                return Err(Error::new(
                    "selection exceeds 32 MiB or 4096 files; select fewer entries",
                ));
            }
            self.files.push((rel.to_path_buf(), meta.len()));
        } else {
            self.skipped.push(format!("{shown} (not a regular file)"));
        }
        Ok(())
    }
}

/// Select entries from the host OpenCode configuration directory.
pub(crate) fn select(source: &Path, requested: &[String]) -> Result<Selection> {
    let entries: Vec<String> = if requested.is_empty() {
        FILES
            .iter()
            .chain(DIRS)
            .filter(|e| !EXPLICIT_ONLY.contains(e))
            .map(|e| e.to_string())
            .collect()
    } else {
        for entry in requested {
            validate_entry(entry)?;
        }
        requested.to_vec()
    };
    let mut selection = Selection::default();
    for entry in entries {
        let path = source.join(&entry);
        if requested.is_empty() && EXTENSIONS.contains(&entry.as_str()) {
            if path.is_dir() {
                selection.omitted_extensions.push(entry);
            }
            continue;
        }
        match fs::symlink_metadata(&path) {
            Ok(meta) => {
                let expected_dir = DIRS.contains(&entry.as_str());
                if meta.file_type().is_symlink() || meta.is_dir() != expected_dir {
                    selection
                        .skipped
                        .push(format!("{entry} (unexpected type or symlink)"));
                    continue;
                }
                let before = selection.files.len();
                selection.walk(source, Path::new(&entry), 0)?;
                if selection.files.len() > before || expected_dir {
                    selection.entries.push(entry);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if !requested.is_empty() {
                    return Err(Error::new(format!("{} does not exist", path.display())));
                }
            }
            Err(e) => return Err(e.into()),
        }
    }
    Ok(selection)
}

fn copy(source: &Path, selection: &Selection, staging: &Path) -> Result<()> {
    for entry in &selection.entries {
        if DIRS.contains(&entry.as_str()) {
            private_dir(&staging.join(entry))?;
        }
    }
    for (rel, size) in &selection.files {
        let target = staging.join(rel);
        private_dir(target.parent().expect("relative file has a parent"))?;
        let bytes = read_no_follow(source, rel)?;
        if bytes.len() as u64 != *size {
            return Err(Error::new(format!(
                "{} changed during review; rerun the import",
                rel.display()
            )));
        }
        crate::env::write_private(&target, &bytes)?;
    }
    Ok(())
}

/// Read a reviewed file without following a symlink swapped in after review.
fn read_no_follow(root: &Path, rel: &Path) -> Result<Vec<u8>> {
    use crate::copy::{fd_path, open_dir, open_file};
    use std::io::Read;
    let mut parent = open_dir(root)?;
    for part in rel.parent().expect("selected relative file").iter() {
        parent = open_dir(&fd_path(&parent).join(part))?;
    }
    let file = open_file(&fd_path(&parent).join(rel.file_name().expect("selected file")))?;
    if !file.metadata()?.is_file() {
        return Err(Error::new(
            "configuration entry is no longer a regular file",
        ));
    }
    let mut bytes = Vec::new();
    file.take(MAX_FILE + 1).read_to_end(&mut bytes)?;
    Ok(bytes)
}

pub(crate) fn confirm(prompt: &str) -> Result<bool> {
    use std::io::IsTerminal;
    if !std::io::stdin().is_terminal() {
        return Err(Error::new("approval required: rerun with --yes"));
    }
    ui::prompt(prompt)?;
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line)?;
    Ok(line.trim() == "yes")
}

/// Compare actual bytes, including same-size edits and files removed on the host.
fn matches_snapshot(source: &Path, selection: &Selection, snapshot: &Path) -> Result<bool> {
    if !snapshot.is_dir() {
        return Ok(false);
    }
    let saved = select(snapshot, &[])?;
    if saved.entries != selection.entries || saved.files != selection.files {
        return Ok(false);
    }
    for (rel, _) in &selection.files {
        if read_no_follow(source, rel)? != read_no_follow(snapshot, rel)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// During interactive launch offer to refresh reviewed static entries only.
/// JSON settings are never implicitly read from the host.
pub(crate) fn refresh(env: &mut Env) -> Result<bool> {
    use std::io::IsTerminal;
    if !std::io::stdin().is_terminal()
        || env
            .config
            .opencode_import
            .iter()
            .any(|s| EXPLICIT_ONLY.contains(&s.as_str()))
    {
        return Ok(false);
    }
    let source = source_dir()?;
    let selection = select(&source, &[])?;
    if selection.entries.is_empty() {
        selection.warn_extensions(env);
        if !env.config.opencode_import.is_empty()
            && confirm(
                "No static OpenCode entries remain. Type yes to remove the snapshot and recreate the guest: ",
            )?
        {
            remove(env)?;
            return Ok(true);
        }
        return Ok(false);
    }
    if env.config.opencode_import == selection.entries
        && matches_snapshot(&source, &selection, &snapshot_dir(env))?
    {
        return Ok(false);
    }
    let changed = publish(
        env,
        &source,
        selection,
        false,
        "Approval replaces the private snapshot and recreates an existing guest.\nDecline to keep current settings.",
    )?;
    if changed {
        env.config.opencode_config = Some(crate::env::ConfigMode::Follow);
    } else if env.config.opencode_import.is_empty() {
        env.config.opencode_config = Some(crate::env::ConfigMode::None);
        eprintln!(
            "Skipping imports. To enable them, run {}.",
            ui::command(&crate::cli::hint(&env.name, "--config follow"))
        );
    }
    Ok(changed)
}

/// Review, approve and publish a new snapshot. Takes effect on `dungeon recreate`.
pub(crate) fn import(env: &mut Env, requested: &[String], yes: bool, add: bool) -> Result<()> {
    let source = source_dir()?;
    let requested = if add {
        merged(&source, &env.config.opencode_import, requested)?
    } else {
        requested.to_vec()
    };
    let selection = select(&source, &requested)?;
    if !publish(
        env,
        &source,
        selection,
        yes,
        "Approval replaces the private snapshot.",
    )? {
        return Err(Error::new("import not approved; nothing changed"));
    }
    Ok(())
}

/// `--add`: the current snapshot's entries that still exist on the host (the
/// defaults when there is no snapshot), followed by the new ones.
fn merged(source: &Path, current: &[String], added: &[String]) -> Result<Vec<String>> {
    let mut entries = if current.is_empty() {
        select(source, &[])?.entries
    } else {
        current
            .iter()
            .filter(|e| fs::symlink_metadata(source.join(e)).is_ok())
            .cloned()
            .collect()
    };
    for entry in added {
        validate_entry(entry)?;
        if !entries.contains(entry) {
            entries.push(entry.clone());
        }
    }
    Ok(entries)
}

fn opt_in(env: &Env, names: &[String]) -> String {
    format!(
        "Plugins and tools may depend on unavailable host paths or packages.\n\
         To opt in, add them to the reviewed entries:\n  {}",
        ui::command(&crate::cli::hint(
            &env.name,
            &format!("import opencode --add {}", names.join(" "))
        ))
    )
}

fn publish(
    env: &mut Env,
    source: &Path,
    selection: Selection,
    yes: bool,
    approval: &str,
) -> Result<bool> {
    if selection.entries.is_empty() {
        selection.warn_extensions(env);
        return Err(Error::new("nothing to import: no reviewed entries exist"));
    }
    let mut warnings = vec!["Check for embedded secrets, host paths and commands.".to_string()];
    if selection
        .entries
        .iter()
        .any(|e| EXTENSIONS.contains(&e.as_str()))
    {
        warnings.push(
            "Imported plugins and custom tools execute in the guest.\n\
             Host dependencies and node_modules are not copied."
                .into(),
        );
    }
    for entry in selection
        .entries
        .iter()
        .filter(|e| EXPLICIT_ONLY.contains(&e.as_str()))
    {
        warnings.push(format!(
            "{entry} may embed provider API keys.\nReview it before approving."
        ));
    }
    let warnings: Vec<&str> = warnings.iter().map(String::as_str).collect();
    ui::review(&ui::Review {
        title: "OpenCode static configuration",
        source,
        destination: "~/.config/opencode in the guest (read-only)",
        entries: &selection.entries,
        files: &selection.files,
        skipped: &selection.skipped,
        listed: EXTENSIONS,
        omitted: (
            OMITTED,
            &selection.omitted_extensions,
            &opt_in(env, &selection.omitted_extensions),
        ),
        notes: &[approval, "Log in inside the guest."],
        warnings: &warnings,
    });
    if !yes && !confirm("Type yes to approve this snapshot: ")? {
        return Ok(false);
    }
    let parent = env.dir.join("import");
    private_dir(&parent)?;
    let staging = tempfile::Builder::new()
        .prefix(".staging-")
        .tempdir_in(&parent)?;
    copy(source, &selection, staging.path())?;
    let target = snapshot_dir(env);
    let old = parent.join(".previous");
    let _ = fs::remove_dir_all(&old);
    if target.exists() {
        fs::rename(&target, &old)?;
    }
    fs::rename(staging.keep(), &target)?;
    let _ = fs::remove_dir_all(&old);
    env.config.opencode_import = selection.entries;
    ui::ok("OpenCode snapshot approved.");
    Ok(true)
}

pub(crate) fn remove(env: &mut Env) -> Result<()> {
    env.config.opencode_import.clear();
    match fs::remove_dir_all(snapshot_dir(env)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    ui::ok("OpenCode snapshot removed.");
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn fixture() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("AGENTS.md"), "synthetic rules").unwrap();
        fs::write(root.join("opencode.json"), "{\"synthetic\":true}").unwrap();
        fs::write(root.join("auth.json"), "synthetic").unwrap();
        fs::create_dir_all(root.join("agents/nested")).unwrap();
        fs::write(root.join("agents/review.md"), "synthetic agent").unwrap();
        fs::write(root.join("agents/nested/x.md"), "x").unwrap();
        fs::write(root.join("agents/auth.json"), "synthetic").unwrap();
        fs::write(root.join("agents/local.env"), "synthetic").unwrap();
        fs::write(root.join("agents/state.sqlite"), "synthetic").unwrap();
        fs::write(root.join("agents/.hidden.md"), "kept").unwrap();
        for dir in ["agents/.ruff_cache/0.1", "agents/nested/__pycache__"] {
            fs::create_dir_all(root.join(dir)).unwrap();
            fs::write(root.join(dir).join("cached"), "synthetic").unwrap();
        }
        fs::create_dir_all(root.join("plugins/node_modules/x")).unwrap();
        fs::write(root.join("plugins/p.ts"), "export {}").unwrap();
        std::os::unix::fs::symlink("/etc/hostname", root.join("plugins/link")).unwrap();
        fs::create_dir_all(root.join("sessions")).unwrap();
        fs::write(root.join("sessions/s.json"), "synthetic").unwrap();
        dir
    }

    #[test]
    fn default_selection_is_static_and_excludes_credentials_and_state() {
        let dir = fixture();
        let s = select(dir.path(), &[]).unwrap();
        assert_eq!(s.entries, ["AGENTS.md", "agents"]);
        assert_eq!(s.omitted_extensions, ["plugins"]);
        let files: Vec<String> = s
            .files
            .iter()
            .map(|(p, _)| p.display().to_string())
            .collect();
        assert_eq!(
            files,
            [
                "AGENTS.md",
                "agents/.hidden.md",
                "agents/nested/x.md",
                "agents/review.md"
            ]
        );
        let skipped = s.skipped.join("\n");
        for name in [
            "agents/auth.json",
            "agents/local.env",
            "agents/state.sqlite",
            "agents/.ruff_cache (hidden or cache directory)",
            "agents/nested/__pycache__ (hidden or cache directory)",
        ] {
            assert!(skipped.contains(name), "{name}");
        }
        let plugins = select(dir.path(), &["plugins".into()]).unwrap();
        assert_eq!(plugins.files.len(), 1);
        assert_eq!(plugins.files[0].0, Path::new("plugins/p.ts"));
        for name in ["plugins/link", "plugins/node_modules"] {
            assert!(plugins.skipped.iter().any(|s| s.contains(name)));
        }
    }

    #[test]
    fn json_config_requires_explicit_selection_and_unknown_entries_refuse() {
        let dir = fixture();
        let s = select(dir.path(), &["opencode.json".into()]).unwrap();
        assert_eq!(s.entries, ["opencode.json"]);
        assert!(select(dir.path(), &["auth.json".into()]).is_err());
        assert!(select(dir.path(), &["sessions".into()]).is_err());
        assert!(select(dir.path(), &["../x".into()]).is_err());
    }

    #[test]
    fn copy_refuses_a_symlink_swapped_in_after_review() {
        let dir = fixture();
        let s = select(dir.path(), &[]).unwrap();
        fs::remove_file(dir.path().join("AGENTS.md")).unwrap();
        std::os::unix::fs::symlink("/etc/hostname", dir.path().join("AGENTS.md")).unwrap();
        let out = tempfile::tempdir().unwrap();
        assert!(copy(dir.path(), &s, out.path()).is_err());
        fs::remove_file(dir.path().join("AGENTS.md")).unwrap();
        fs::write(dir.path().join("AGENTS.md"), "synthetic rules").unwrap();
        let nested = dir.path().join("agents/nested");
        let moved = dir.path().join("moved");
        fs::rename(&nested, &moved).unwrap();
        std::os::unix::fs::symlink(moved, nested).unwrap();
        assert!(copy(dir.path(), &s, out.path()).is_err());
    }

    #[test]
    fn refresh_detects_same_length_edits_and_removals() {
        let src = fixture();
        let out = tempfile::tempdir().unwrap();
        let current = || select(src.path(), &[]).unwrap();
        copy(src.path(), &current(), out.path()).unwrap();
        let matches = || matches_snapshot(src.path(), &current(), out.path()).unwrap();
        assert!(matches());
        let file = src.path().join("agents/nested/x.md");
        fs::write(&file, "y").unwrap();
        assert!(!matches());
        fs::remove_file(file).unwrap();
        assert!(!matches());
    }

    #[test]
    fn copy_reproduces_only_selected_bytes() {
        let dir = fixture();
        let s = select(dir.path(), &[]).unwrap();
        let out = tempfile::tempdir().unwrap();
        copy(dir.path(), &s, out.path()).unwrap();
        assert_eq!(
            fs::read_to_string(out.path().join("agents/review.md")).unwrap(),
            "synthetic agent"
        );
        assert!(!out.path().join("agents/auth.json").exists());
        assert!(!out.path().join("opencode.json").exists());
        assert!(!out.path().join("plugins/link").exists());
    }
}
