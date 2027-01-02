//! Reviewed, selective copy of static OpenCode configuration. Bytes are copied
//! into a private host snapshot after review and mounted read-only in the guest.
//! Credentials, native databases and session state are never selected; guest
//! login and preferences stay guest-owned. Nothing is written back to the host.
//! Plugins that are npm packages are reviewed with it; see `packages`.

use crate::engine::{Guest, State};
use crate::env::{ConfigMode, Env};
use crate::packages::{self, Package, Packages};
use crate::paths::{config_home, private_dir};
use crate::{Error, Result, question, ui};
use std::fs;
use std::io::BufRead;
use std::path::{Path, PathBuf};

const FILES: &[&str] = &["AGENTS.md", "opencode.json", "opencode.jsonc"];
const DIRS: &[&str] = &[
    "agent", "agents", "command", "commands", "skill", "skills", "plugin", "plugins", "tool",
    "tools", "theme", "themes",
];
/// Files that may embed provider keys are only copied when named explicitly.
const EXPLICIT_ONLY: &[&str] = packages::CONFIGS;
const EXTENSIONS: &[&str] = &["plugin", "plugins", "tool", "tools"];
/// Source files checked for host-only imports.
const CODE: &[&str] = &["js", "mjs", "cjs", "jsx", "ts", "mts", "cts", "tsx"];
/// The entry that also brings the plugins that are npm packages.
const PLUGINS: &str = "plugins";
const OMITTED: &str = "Skipped OpenCode plugins and tools:";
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

/// OpenCode's configuration directory in the guest.
pub(crate) fn guest_dir() -> String {
    format!("{}/.config/opencode", crate::paths::guest_home())
}

/// The guest uses a shared host directory, so there is nothing to import.
pub(crate) fn shared(env: &Env) -> bool {
    env.supplier(&guest_dir()).is_some()
}

/// Plugins and tools in the host configuration that cannot load in the guest.
pub(crate) fn unloadable(env: &Env) -> Vec<String> {
    source_dir()
        .and_then(|source| {
            let entries: Vec<String> = EXTENSIONS
                .iter()
                .filter(|e| source.join(e).is_dir())
                .map(|e| e.to_string())
                .collect();
            if entries.is_empty() {
                return Ok(vec![]);
            }
            let mut selection = select(&source, &entries)?;
            selection.leave_out_broken(&source, env)?;
            Ok(selection.broken)
        })
        .unwrap_or_default()
}

pub(crate) fn source_dir() -> Result<PathBuf> {
    Ok(match crate::windows::home() {
        Some(home) => home.join(".config/opencode"),
        None => config_home()?.join("opencode"),
    })
}

/// The user's settings that `import` can copy, for a program that lets them choose.
pub(crate) fn available() -> Result<Vec<String>> {
    let source = source_dir()?;
    // Plugins from npm are only in the configuration files.
    let packages = !host_packages(&source, &[]).wanted.is_empty();
    let is_there = |entry: &str| {
        let meta = fs::symlink_metadata(source.join(entry));
        let dir = DIRS.contains(&entry);
        meta.is_ok_and(|meta| if dir { meta.is_dir() } else { meta.is_file() })
            || (packages && entry == PLUGINS)
    };
    let entries = FILES.iter().chain(DIRS).copied();
    Ok(entries.filter(|e| is_there(e)).map(String::from).collect())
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
    /// How many plugins from npm a default selection leaves out.
    omitted_packages: usize,
    pub(crate) entries: Vec<String>,
    pub(crate) files: Vec<(PathBuf, u64)>,
    pub(crate) skipped: Vec<String>,
    /// Plugins and tools left out because they import files the guest lacks.
    broken: Vec<String>,
    total: u64,
}

impl Selection {
    fn warn_extensions(&self, env: &Env) {
        let (names, guidance) = self.omitted(env);
        ui::omitted(OMITTED, &names, &guidance);
    }

    /// What a default selection leaves out, and how to include it.
    fn omitted(&self, env: &Env) -> (Vec<String>, String) {
        let mut entries = self.omitted_extensions.clone();
        let mut shown = entries.clone();
        if self.omitted_packages > 0 {
            shown.push(ui::count(self.omitted_packages, "npm package"));
            if !entries.iter().any(|e| e == PLUGINS) {
                entries.push(PLUGINS.into());
            }
        }
        let guidance = opt_in(env, &entries);
        (shown, guidance)
    }

    /// Leave out each plugin or tool that imports a file under the host home that
    /// is not shared with the guest. OpenCode would retry loading it forever.
    /// Only literal imports are found; nothing is executed.
    fn leave_out_broken(&mut self, source: &Path, env: &Env) -> Result<()> {
        let home = crate::paths::user_home();
        let mut broken = std::collections::BTreeMap::new();
        for (rel, _) in &self.files {
            let mut parts = rel.components();
            let extension = parts
                .next()
                .and_then(|p| p.as_os_str().to_str())
                .is_some_and(|entry| EXTENSIONS.contains(&entry));
            let code = rel
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| CODE.contains(&e));
            if !extension || !code {
                continue;
            }
            let text = read_no_follow(source, rel)?;
            let missing = host_imports(&String::from_utf8_lossy(&text), &home)
                .into_iter()
                .find(|path| env.mapped(Path::new(path)).as_deref() != Some(path));
            if let Some(path) = missing {
                let unit: PathBuf = rel.components().take(2).collect();
                broken.entry(unit).or_insert(path);
            }
        }
        self.files
            .retain(|(rel, _)| !broken.keys().any(|unit| rel.starts_with(unit)));
        for (unit, path) in broken {
            self.broken
                .push(format!("{} imports {path}", unit.display()));
        }
        Ok(())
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

/// Absolute paths under `home` in literal `import`, `from` and `require` forms.
fn host_imports(text: &str, home: &Path) -> Vec<String> {
    let Some(home) = home.to_str().filter(|home| *home != "/") else {
        return vec![];
    };
    let mut found = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if ["//", "*", "/*"].iter().any(|mark| line.starts_with(mark)) {
            continue;
        }
        for (start, quote) in line.match_indices(['"', '\'', '`']) {
            let before = line[..start].trim_end_matches(|c: char| c == '(' || c.is_whitespace());
            let loads = ["from", "import", "require"].iter().any(|word| {
                before.strip_suffix(word).is_some_and(|rest| {
                    !rest.ends_with(|c: char| c.is_alphanumeric() || "_$.".contains(c))
                })
            });
            let Some(end) = line[start + 1..].find(quote) else {
                continue;
            };
            let path = &line[start + 1..start + 1 + end];
            let path = path.strip_prefix("file://").unwrap_or(path);
            if loads && Path::new(path).starts_with(home) {
                found.push(path.to_string());
            }
        }
    }
    found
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
        let (bytes, executable) = read_with_mode(source, rel)?;
        if bytes.len() as u64 != *size {
            return Err(Error::new(format!(
                "{} changed during review; rerun the import",
                rel.display()
            )));
        }
        crate::paths::write_private(&target, &bytes)?;
        if executable {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&target, fs::Permissions::from_mode(0o700))?;
        }
    }
    Ok(())
}

fn read_no_follow(root: &Path, rel: &Path) -> Result<Vec<u8>> {
    Ok(read_with_mode(root, rel)?.0)
}

/// Read a reviewed file without following a symlink swapped in after review,
/// and whether its owner may execute it.
fn read_with_mode(root: &Path, rel: &Path) -> Result<(Vec<u8>, bool)> {
    use crate::copy::{fd_path, open_dir, open_file};
    use std::io::Read;
    use std::os::unix::fs::PermissionsExt;
    let mut parent = open_dir(root)?;
    for part in rel.parent().expect("selected relative file").iter() {
        parent = open_dir(&fd_path(&parent).join(part))?;
    }
    let file = open_file(&fd_path(&parent).join(rel.file_name().expect("selected file")))?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(Error::new(
            "configuration entry is no longer a regular file",
        ));
    }
    let mut bytes = Vec::new();
    file.take(MAX_FILE + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_FILE {
        return Err(Error::new("a configuration file is larger than 4 MiB"));
    }
    Ok((bytes, meta.permissions().mode() & 0o100 != 0))
}

/// Ask before going on. `y` or `yes` agrees; anything else does not.
pub(crate) fn confirm(prompt: &str) -> Result<bool> {
    if let Some(token) = question::token() {
        return question::ask(token, false, prompt);
    }
    let answer = answer(prompt)?;
    Ok(["y", "yes"].contains(&answer.as_str()))
}

/// Ask before work is stopped or something is deleted, which takes the whole word.
pub(crate) fn confirm_loss(prompt: &str) -> Result<bool> {
    if let Some(token) = question::token() {
        return question::ask(token, true, prompt);
    }
    loop {
        match answer(prompt)?.as_str() {
            "yes" => return Ok(true),
            "y" => eprintln!("This cannot be undone, so type the whole word yes."),
            _ => return Ok(false),
        }
    }
}

fn answer(prompt: &str) -> Result<String> {
    use std::io::IsTerminal;
    if !std::io::stdin().is_terminal() {
        return Err(Error::new(
            "this needs your confirmation. Run it in a terminal, or add --yes",
        ));
    }
    ui::prompt(prompt)?;
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line)?;
    Ok(line.trim().to_lowercase())
}

/// Compare actual bytes and executable bits, including same-size edits and files
/// removed on the host.
fn matches_snapshot(source: &Path, selection: &Selection, snapshot: &Path) -> Result<bool> {
    for entry in &selection.entries {
        match fs::symlink_metadata(snapshot.join(entry)) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            found => found?,
        };
    }
    let saved = select(snapshot, &selection.entries)?;
    if saved.entries != selection.entries || saved.files != selection.files {
        return Ok(false);
    }
    for (rel, _) in &selection.files {
        if read_with_mode(source, rel)? != read_with_mode(snapshot, rel)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// What following copies: the entries in `current` that still exist on the host, and
/// the default ones.
fn followed(env: &Env, source: &Path, current: &[String]) -> Result<Selection> {
    let defaults = select(source, &[])?;
    let entries = merged(source, current, &defaults.entries)?;
    let mut selection = select(source, &entries)?;
    selection.omitted_extensions = defaults.omitted_extensions;
    selection
        .omitted_extensions
        .retain(|entry| !entries.contains(entry));
    selection.leave_out_broken(source, env)?;
    Ok(selection)
}

/// JSON settings are never implicitly read from the host, so a copy with them is not
/// followed.
fn follows(env: &Env) -> bool {
    env.config.config_mode() == ConfigMode::Follow
        && !shared(env)
        && !env.config.opencode_import.iter().any(|e| config_file(e))
}

/// Whether the dungeon's copy is this selection.
fn has(env: &Env, source: &Path, selection: &Selection) -> Result<bool> {
    Ok(env.config.opencode_import == selection.entries
        && matches_snapshot(source, selection, &snapshot_dir(env))?)
}

/// Whether opening OpenCode would offer to update the copy. False if that cannot be told.
pub(crate) fn outdated(env: &Env) -> bool {
    let differs = || {
        let source = source_dir()?;
        let selection = followed(env, &source, &env.config.opencode_import)?;
        Ok::<_, Error>(!has(env, &source, &selection)?)
    };
    follows(env) && !env.config.opencode_import.is_empty() && differs().unwrap_or(false)
}

/// During interactive launch offer to refresh reviewed static entries only.
pub(crate) fn refresh(env: &mut Env) -> Result<bool> {
    use std::io::IsTerminal;
    if !std::io::stdin().is_terminal() || !follows(env) {
        return Ok(false);
    }
    let source = source_dir()?;
    let selection = followed(env, &source, &env.config.opencode_import)?;
    if selection.entries.is_empty() {
        selection.warn_extensions(env);
        if !env.config.opencode_import.is_empty()
            && confirm(
                "Your OpenCode settings here are gone. Type y to remove them from the dungeon too and restart it: ",
            )?
        {
            remove(env)?;
            return Ok(true);
        }
        return Ok(false);
    }
    // A copy that cannot be read is offered again.
    if has(env, &source, &selection).unwrap_or(false) {
        return Ok(false);
    }
    let changed = publish(
        env,
        &source,
        selection,
        false,
        "Your OpenCode settings changed. Answering y updates the dungeon's copy and restarts it.\nAny other answer keeps the copy it has.",
    )?;
    if changed {
        env.config.opencode_config = Some(ConfigMode::Follow);
    } else if env.config.opencode_import.is_empty() {
        env.config.opencode_config = Some(ConfigMode::None);
        ui::say(&format!(
            "Not copied. The dungeon uses its own OpenCode settings. To copy yours later, run {}.",
            crate::cli::hint(&env.name, "--config follow")
        ));
    }
    Ok(changed)
}

/// What the user agreed to in `import`.
pub(crate) struct Imported {
    /// There is a new snapshot, which takes effect on recreation.
    pub(crate) copied: bool,
    /// Still to be installed.
    pub(crate) packages: Vec<Package>,
}

/// Review and approve settings and plugins from npm together, then publish and
/// save the snapshot. The caller installs the plugins.
pub(crate) fn import(
    env: &mut Env,
    requested: &[String],
    yes: bool,
    add: bool,
) -> Result<Imported> {
    let source = importable(env)?;
    let mut entries = if add {
        merged(&source, &env.config.opencode_import, requested)?
    } else {
        requested.to_vec()
    };
    let default = entries.is_empty();
    // Adding something else is no request to install packages.
    let named = requested.iter().any(|e| e == PLUGINS);
    let running = Guest::new(env).state()?.0 == State::Running;
    let mut packages = Packages::default();
    if default || named {
        packages = host_packages(&source, &entries);
        // A list in imported settings goes away with them.
        if running && !env.config.opencode_import.iter().any(|e| config_file(e)) {
            let known = skip_present(&Guest::new(env), &mut packages);
            if named {
                known?;
            }
        }
        let listed = entries.iter().any(|e| config_file(e));
        if listed {
            ui::note("OpenCode in the dungeon reads the plugin list in the settings you copy.");
        }
        if (listed || !packages.is_empty()) && fs::symlink_metadata(source.join(PLUGINS)).is_err() {
            entries.retain(|e| e != PLUGINS);
        }
    }
    let mut selection = if default || !entries.is_empty() {
        select(&source, &entries)?
    } else {
        Selection::default()
    };
    if default {
        selection.omitted_packages = std::mem::take(&mut packages).wanted.len();
    }
    selection.leave_out_broken(&source, env)?;

    let installs = !packages.wanted.is_empty();
    let opencode = !installs || !running || Guest::new(env).has_opencode()?;
    let unchanged = env.config.opencode_import == selection.entries
        && (selection.entries.is_empty()
            || matches_snapshot(&source, &selection, &snapshot_dir(env)).unwrap_or(false));
    let empty = selection.entries.is_empty();
    let files = selection
        .files
        .iter()
        .any(|(rel, _)| rel.starts_with("plugin") || rel.starts_with(PLUGINS));
    let copied = if installs {
        !unchanged
    } else {
        packages.present.is_empty() || !(unchanged || empty)
    };
    if copied && empty && !installs {
        // Says why before the error below.
        packages.review(running, opencode, files);
    }
    if copied && !(installs && empty) {
        review_copy(env, &source, &selection, replaces(env))?;
    } else if copied {
        ui::note("This removes the copy of your OpenCode settings that the dungeon has now.");
    }
    packages.review(running, opencode, files);
    if !copied && !installs {
        ui::ok("The dungeon already has these plugins.");
        return Ok(Imported {
            copied,
            packages: vec![],
        });
    }
    let question = match (copied, installs) {
        (true, true) => "Type y to copy these settings and install the plugins: ",
        (true, false) => COPY_QUESTION,
        (false, _) => "Type y to install these plugins: ",
    };
    if !yes && !confirm(question)? {
        return Err(Error::new("cancelled; nothing changed"));
    }
    if copied {
        // Following a copy that lacks some of the default entries would ask for them at
        // once, and default entries that cannot be read cannot be followed. A copy that is
        // not followed stays so: that may have been the user's choice.
        let config = selection.entries.iter().any(|e| config_file(e));
        let follow = env.config.config_mode() != ConfigMode::Copy
            && !config
            && followed(env, &source, &selection.entries)
                .is_ok_and(|all| all.entries == selection.entries);
        env.config.opencode_config = Some(if follow {
            ConfigMode::Follow
        } else {
            ConfigMode::Copy
        });
        store(env, &source, selection)?;
        if !follow && !config && !empty {
            ui::note(&format!(
                "the dungeon keeps this copy as it is. To be offered your changes when you open OpenCode, run {}.",
                crate::cli::hint(&env.name, "--agent opencode --config follow")
            ));
        }
    }
    Ok(Imported {
        copied,
        packages: packages.wanted,
    })
}

/// Review the snapshot's entries again when an agent is opened, or the default ones
/// without a snapshot. Plugins from npm are left to `import`.
pub(crate) fn renew(env: &mut Env) -> Result<()> {
    let source = importable(env)?;
    let mut selection = select(&source, &env.config.opencode_import)?;
    selection.leave_out_broken(&source, env)?;
    let replaces = replaces(env);
    if !publish(env, &source, selection, false, replaces)? {
        return Err(Error::new("cancelled; nothing changed"));
    }
    Ok(())
}

fn importable(env: &Env) -> Result<PathBuf> {
    if shared(env) {
        return Err(Error::new(
            "there is nothing to import: this dungeon shares ~/.config/opencode, so it already uses your settings",
        ));
    }
    source_dir()
}

fn replaces(env: &Env) -> &'static str {
    if env.config.opencode_import.is_empty() {
        "The dungeon gets its own copy. Agents cannot change your settings."
    } else {
        "This replaces the copy the dungeon has now. Agents cannot change your settings."
    }
}

fn config_file(entry: &str) -> bool {
    packages::CONFIGS.contains(&entry)
}

/// The packages in the host's configuration files, except those among `entries`:
/// the guest gets the list in these with the file.
fn host_packages(source: &Path, entries: &[String]) -> Packages {
    let mut found = Packages::default();
    for file in packages::CONFIGS {
        if entries.iter().any(|e| e == file) || fs::symlink_metadata(source.join(file)).is_err() {
            continue;
        }
        match read_no_follow(source, Path::new(file)) {
            Ok(text) => found.read(file, &String::from_utf8_lossy(&text)),
            Err(_) => found.left_out.push(format!(
                "plugins in {file} (a link, larger than 4 MiB, or not readable)"
            )),
        }
    }
    // OpenCode adds to whichever file there is, and cannot change a read-only one.
    if entries.iter().any(|e| config_file(e)) {
        for package in std::mem::take(&mut found.wanted) {
            found.left_out.push(format!(
                "{} (the settings you copy are read-only, so it cannot be added to them)",
                package.name()
            ));
        }
    }
    found
}

/// Set aside the packages that the running guest has already. An error if that cannot
/// be told: installing one again would replace the version chosen there.
pub(crate) fn skip_present(guest: &Guest<'_>, packages: &mut Packages) -> Result<()> {
    if packages.wanted.is_empty() {
        return Ok(());
    }
    for file in packages::CONFIGS {
        let text = guest.opencode_config(file)?;
        if text.is_some_and(|text| !packages.skip_present(&text)) {
            return Err(Error::new(format!(
                "no plugins were installed: the list in ~/.config/opencode/{file} in the dungeon is not valid JSON or has more than 100 entries. Correct it there, then run this again"
            )));
        }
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
        "They may need files or packages that are only on this computer.\n\
         To include them anyway:\n  {}",
        crate::cli::hint(
            &env.name,
            &format!("import opencode --add {}", names.join(" "))
        )
    )
}

fn publish(
    env: &mut Env,
    source: &Path,
    selection: Selection,
    yes: bool,
    approval: &str,
) -> Result<bool> {
    review_copy(env, source, &selection, approval)?;
    if !yes && !confirm(COPY_QUESTION)? {
        return Ok(false);
    }
    store(env, source, selection)?;
    Ok(true)
}

const COPY_QUESTION: &str = "Type y to copy these settings: ";

fn review_copy(env: &Env, source: &Path, selection: &Selection, approval: &str) -> Result<()> {
    if selection.entries.is_empty() {
        selection.warn_extensions(env);
        return Err(Error::new(
            "there is nothing to import: none of the chosen settings exist on this computer",
        ));
    }
    let mut warnings = vec![
        "Agents can read everything listed here. Check it for passwords and keys.".to_string(),
    ];
    if selection
        .entries
        .iter()
        .any(|e| EXTENSIONS.contains(&e.as_str()))
    {
        warnings.push(
            "Plugins and custom tools will run in the dungeon.\n\
             Packages they need, such as node_modules, are not copied."
                .into(),
        );
    }
    for entry in selection
        .entries
        .iter()
        .filter(|e| EXPLICIT_ONLY.contains(&e.as_str()))
    {
        warnings.push(format!("{entry} may contain API keys. Check it first."));
    }
    if !selection.broken.is_empty() {
        warnings.push(format!(
            "Left out, because they load files the dungeon does not have:\n{}",
            ui::clean_lines(&selection.broken)
        ));
    }
    let warnings: Vec<&str> = warnings.iter().map(String::as_str).collect();
    let (omitted, guidance) = selection.omitted(env);
    ui::review(&ui::Review {
        title: "Copy your OpenCode settings into the dungeon",
        source,
        destination: "~/.config/opencode in the dungeon (read-only)",
        entries: &selection.entries,
        files: &selection.files,
        skipped: &selection.skipped,
        listed: EXTENSIONS,
        omitted: (OMITTED, &omitted, &guidance),
        notes: &[
            approval,
            "Logins are not copied. Sign in separately in the dungeon.",
        ],
        warnings: &warnings,
    });
    Ok(())
}

fn store(env: &mut Env, source: &Path, selection: Selection) -> Result<()> {
    let parent = env.dir.join("import");
    private_dir(&parent)?;
    let staging = tempfile::Builder::new()
        .prefix(".staging-")
        .tempdir_in(&parent)?;
    copy(source, &selection, staging.path())?;
    // Saved first: if another command chose other settings meanwhile, that fails and
    // the files stay those that the other one chose.
    let lock = crate::settings::lock()?;
    env.config.opencode_import = selection.entries;
    env.save_locked(&lock)?;
    let target = snapshot_dir(env);
    // Deleted at the end if possible. One that cannot be is not in the way of the next.
    let old = tempfile::Builder::new()
        .prefix(".previous-")
        .tempdir_in(&parent)?;
    if target.exists() {
        fs::rename(&target, old.path())?;
    }
    fs::rename(staging.keep(), &target)?;
    ui::ok(if env.config.opencode_import.is_empty() {
        "Removed the copy of your OpenCode settings."
    } else {
        "Copied your OpenCode settings."
    });
    Ok(())
}

pub(crate) fn remove(env: &mut Env) -> Result<()> {
    let lock = crate::settings::lock()?;
    env.config.opencode_import.clear();
    env.save_locked(&lock)?;
    match fs::remove_dir_all(snapshot_dir(env)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    ui::ok("Removed the copy of your OpenCode settings.");
    Ok(())
}

#[cfg(test)]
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
    fn a_file_that_is_too_large_is_refused_instead_of_cut_off() {
        let dir = tempfile::tempdir().unwrap();
        let mut text = r#"{"plugins":["a"]}"#.to_string();
        text.extend(std::iter::repeat_n(' ', MAX_FILE as usize));
        text.push_str("SECRET");
        fs::write(dir.path().join("opencode.json"), text).unwrap();
        let found = host_packages(dir.path(), &[]);
        assert!(found.wanted.is_empty());
        assert_eq!(
            found.left_out,
            ["plugins in opencode.json (a link, larger than 4 MiB, or not readable)"]
        );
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
    #[cfg_attr(target_os = "macos", ignore = "macOS is not a supported host")]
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
        copy(src.path(), &current(), out.path()).unwrap();
        fs::remove_file(out.path().join("agents/nested/x.md")).unwrap();
        assert!(matches());
        fs::remove_dir_all(out.path().join("agents")).unwrap();
        assert!(!matches());
    }

    #[test]
    fn plugins_importing_unshared_host_files_are_left_out() {
        let home = Path::new("/home/me");
        for text in [
            "import { x } from \"/home/me/.local/x.mjs\";",
            "import '/home/me/.local/x.mjs'",
            "const x = await import(`file:///home/me/.local/x.mjs`)",
            "const x = require( \"/home/me/.local/x.mjs\" )",
        ] {
            assert_eq!(
                host_imports(text, home),
                ["/home/me/.local/x.mjs"],
                "{text}"
            );
        }
        for text in [
            "// import x from \"/home/me/x.mjs\"",
            "const log = \"/home/me/x.log\"",
            "import x from \"/home/mel/x.mjs\"",
            "import x from \"./x.mjs\"",
            "Array.from(\"/home/me/x\")",
        ] {
            assert!(host_imports(text, home).is_empty(), "{text}");
        }
    }

    #[test]
    #[cfg_attr(target_os = "macos", ignore = "macOS is not a supported host")]
    fn copy_keeps_the_owner_executable_bit() {
        use std::os::unix::fs::PermissionsExt;
        let dir = fixture();
        let script = dir.path().join("agents/run");
        fs::write(&script, "#!/bin/sh").unwrap();
        let out = tempfile::tempdir().unwrap();
        let current = || select(dir.path(), &[]).unwrap();
        copy(dir.path(), &current(), out.path()).unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(!matches_snapshot(dir.path(), &current(), out.path()).unwrap());
        copy(dir.path(), &current(), out.path()).unwrap();
        let mode = |name: &str| {
            let meta = fs::metadata(out.path().join(name)).unwrap();
            meta.permissions().mode() & 0o777
        };
        assert_eq!(mode("agents/run"), 0o700);
        assert_eq!(mode("agents/review.md"), 0o600);
    }

    #[test]
    #[cfg_attr(target_os = "macos", ignore = "macOS is not a supported host")]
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
