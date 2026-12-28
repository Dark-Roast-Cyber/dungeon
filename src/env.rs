//! Private per-environment configuration under `$XDG_CONFIG_HOME/dungeon/envs/NAME`.
//! Nothing here is read from a project checkout.

use crate::engine::Engine;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};

pub(crate) const SCHEMA: u32 = 3;
/// Guest home in older dungeons, and wherever the host path cannot be used.
const PLAIN_HOME: &str = "/home/dungeon";
pub(crate) const GUEST_WORKSPACE: &str = "/workspace";

/// How a project reaches the guest.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Mode {
    /// The host directory, read/write.
    #[default]
    Live,
    /// The host directory, read-only.
    Readonly,
    /// A one-time private copy, read/write; `path` records the original source.
    Copy,
}

impl Mode {
    pub(crate) fn describe(self) -> &'static str {
        match self {
            Mode::Live => "read/write",
            Mode::Readonly => "read-only",
            Mode::Copy => "safe copy",
        }
    }

    /// What the dungeon may do with the files, in plain words.
    pub(crate) fn access(self) -> &'static str {
        match self {
            Mode::Live => "read/write",
            Mode::Readonly => "read-only",
            Mode::Copy => "private copy",
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Mode::Live => "live",
            Mode::Readonly => "readonly",
            Mode::Copy => "copy",
        }
    }
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, clap::ValueEnum,
)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Harness {
    Opencode,
    Claude,
    Codex,
}

impl Harness {
    pub(crate) const ALL: [Harness; 3] = [Harness::Opencode, Harness::Claude, Harness::Codex];

    pub(crate) fn command(self) -> &'static str {
        match self {
            Harness::Opencode => "opencode",
            Harness::Claude => "claude",
            Harness::Codex => "codex",
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Harness::Opencode => "OpenCode",
            Harness::Claude => "Claude Code",
            Harness::Codex => "Codex",
        }
    }

    pub(crate) fn package(self) -> &'static str {
        match self {
            Harness::Opencode => "@opencode/cli",
            Harness::Claude => "@anthropic-ai/claude-code",
            Harness::Codex => "@openai/codex",
        }
    }
}

/// How OpenCode launches treat the host's static OpenCode configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum ConfigMode {
    /// Offer to refresh the reviewed snapshot when the host changed.
    Follow,
    /// Keep the approved snapshot until explicitly renewed.
    Copy,
    /// No snapshot.
    None,
}

impl ConfigMode {
    pub(crate) fn label(self) -> &'static str {
        match self {
            ConfigMode::Follow => "follow",
            ConfigMode::Copy => "copy",
            ConfigMode::None => "none",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Project {
    pub(crate) path: PathBuf,
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) mode: Mode,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Config {
    pub(crate) schema: u32,
    pub(crate) engine: Engine,
    /// Custom image built FROM the Dungeon guest image; `None` builds the embedded recipe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) image: Option<String>,
    pub(crate) ssh_port: u16,
    #[serde(default)]
    pub(crate) projects: Vec<Project>,
    /// Reviewed top-level OpenCode entries mounted read-only from the private snapshot.
    #[serde(default)]
    pub(crate) opencode_import: Vec<String>,
    /// Absent: `copy` when a snapshot was imported, otherwise `follow`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) opencode_config: Option<ConfigMode>,
    /// Harnesses selected for this dungeon; `dungeon -d NAME update` refreshes them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) harnesses: Vec<Harness>,
    /// Completed setup prompts, not a claim about current login status.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) auth_setup: Vec<Harness>,
    /// `dungeon` offered to connect this or another computer's apps.
    #[serde(
        default,
        alias = "desktop_offered",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub(crate) connect_offered: bool,
}

impl Config {
    pub(crate) fn config_mode(&self) -> ConfigMode {
        match self.opencode_config {
            Some(mode) => mode,
            None if self.opencode_import.is_empty() => ConfigMode::Follow,
            None => ConfigMode::Copy,
        }
    }

    /// Record harnesses as selected; true when the list changed.
    pub(crate) fn select(&mut self, harnesses: &[Harness]) -> bool {
        let before = self.harnesses.len();
        self.harnesses.extend(harnesses);
        self.harnesses.sort();
        self.harnesses.dedup();
        self.harnesses.len() != before
    }
}

/// A `dungeon connect` destination; also the `connect` value in `defaults.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Client {
    Remote,
    Local,
    Ssh,
    Attach,
    Opencode,
    Vscode,
    Info,
    Key,
}

impl Client {
    /// What the `connect` menu offers; the others are named directly.
    pub(crate) const MENU: [Client; 3] = [Client::Remote, Client::Local, Client::Ssh];

    /// Menu answers besides the number; the first is the CLI name.
    pub(crate) fn names(self) -> &'static [&'static str] {
        match self {
            Client::Remote => &["remote", "another"],
            Client::Local => &["local", "this"],
            Client::Ssh => &["ssh"],
            Client::Attach => &["attach", "tui"],
            Client::Opencode => &["opencode"],
            Client::Vscode => &["vscode"],
            Client::Info => &["info"],
            Client::Key => &["key"],
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Client::Remote => "Another computer",
            Client::Local => "This computer",
            Client::Ssh => "A shell in this terminal",
            Client::Attach => "OpenCode on this computer, attached to the dungeon",
            Client::Opencode => "OpenCode Desktop on this computer",
            Client::Vscode => "VS Code on this computer",
            Client::Info => "SSH details",
            Client::Key => "Authorize your own SSH key",
        }
    }
}
/// User defaults in Dungeon's private `defaults.json`. `projects` holds
/// overrides keyed by canonical host directory; the most specific one applies
/// to that directory and everything below it. Values are data only.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Defaults {
    /// Image for newly created dungeons; an existing dungeon's image never changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) image: Option<String>,
    /// Harness that `dungeon` opens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) harness: Option<Harness>,
    /// Additional harnesses installed with it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) harnesses: Vec<Harness>,
    /// Client listed first (marked preferred) by `dungeon connect`; never launched automatically.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) connect: Option<Client>,
    /// Dungeon selected without `-d` or `DUNGEON_ENV`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) dungeon: Option<String>,
    /// Written by builds that asked about this once; read so their file still loads.
    #[serde(default, skip_serializing)]
    pub(crate) start_at_boot: Option<bool>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub(crate) projects: std::collections::BTreeMap<PathBuf, Defaults>,
}

impl Defaults {
    /// Drop every selection of a destroyed dungeon, so plain `dungeon` does not
    /// create it again. True when something changed.
    pub(crate) fn forget(&mut self, name: &str) -> bool {
        let mut changed = self.dungeon.take_if(|d| d == name).is_some();
        self.projects.retain(|_, project| {
            let forgot = project.forget(name);
            changed |= forgot;
            !forgot || serde_json::to_value(&*project).is_ok_and(|v| v != serde_json::json!({}))
        });
        changed
    }

    pub(crate) fn path() -> Result<PathBuf> {
        Ok(root()?.join("defaults.json"))
    }

    pub(crate) fn load() -> Result<Self> {
        let path = Self::path()?;
        let defaults: Self = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|e| Error::new(format!("{}: {e}", path.display())))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e.into()),
        };
        let image = |d: &Defaults| {
            d.dungeon.as_deref().map_or(Ok(()), validate_name)?;
            d.image.as_deref().map_or(Ok(()), validate_image)
        };
        image(&defaults)?;
        for (dir, project) in &defaults.projects {
            if !dir.is_absolute() || !project.projects.is_empty() {
                return Err(Error::new(format!(
                    "{}: project key {} must be an absolute path without nested projects",
                    path.display(),
                    dir.display()
                )));
            }
            image(project)?;
        }
        Ok(defaults)
    }

    pub(crate) fn save(&self) -> Result<()> {
        let mut bytes = serde_json::to_vec_pretty(self)?;
        bytes.push(b'\n');
        write_private(&Self::path()?, &bytes)
    }

    /// The defaults with the most specific project override for `dir` applied.
    pub(crate) fn resolve(&self, dir: Option<&Path>) -> Defaults {
        let mut resolved = Defaults {
            image: self.image.clone(),
            harness: self.harness,
            harnesses: self.harnesses.clone(),
            connect: self.connect,
            dungeon: self.dungeon.clone(),
            start_at_boot: self.start_at_boot,
            projects: Default::default(),
        };
        let found = dir.and_then(|dir| {
            self.projects
                .iter()
                .filter(|(key, _)| dir.starts_with(key))
                .max_by_key(|(key, _)| key.components().count())
        });
        if let Some((_, project)) = found {
            resolved.image = project.image.clone().or(resolved.image);
            resolved.harness = project.harness.or(resolved.harness);
            resolved.connect = project.connect.or(resolved.connect);
            resolved.dungeon = project.dungeon.clone().or(resolved.dungeon);
            resolved.harnesses.extend(&project.harnesses);
        }
        resolved.harnesses.sort();
        resolved.harnesses.dedup();
        resolved
    }
}

pub(crate) struct Env {
    pub(crate) name: String,
    pub(crate) dir: PathBuf,
    pub(crate) config: Config,
}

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

pub(crate) fn validate_name(name: &str) -> Result<()> {
    let ok = !name.is_empty()
        && name.len() <= 32
        && name.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if ok {
        Ok(())
    } else {
        Err(Error::new(format!(
            "invalid dungeon name {name:?}: use 1-32 lowercase letters, digits or '-'"
        )))
    }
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

impl Env {
    pub(crate) fn dir_for(name: &str) -> Result<PathBuf> {
        validate_name(name)?;
        Ok(root()?.join("envs").join(name))
    }

    pub(crate) fn load(name: &str) -> Result<Self> {
        let dir = Self::dir_for(name)?;
        let file = dir.join("config.json");
        let bytes = match fs::read(&file) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(Error::new(format!(
                    "dungeon {name:?} does not exist. Create it with `dungeon -d {name}`, or see `dungeon list`"
                )));
            }
            Err(e) => return Err(e.into()),
        };
        let config: Config = serde_json::from_slice(&bytes)
            .map_err(|e| Error::new(format!("{}: {e}", file.display())))?;
        if config.schema != SCHEMA {
            return Err(Error::new(format!(
                "{} has schema {}, expected {SCHEMA}; configurations from older Dungeon releases are not migrated",
                file.display(),
                config.schema
            )));
        }
        let env = Self {
            name: name.into(),
            dir,
            config,
        };
        env.validate()?;
        Ok(env)
    }

    pub(crate) fn create(name: &str, config: Config) -> Result<Self> {
        let dir = Self::dir_for(name)?;
        if dir.join("config.json").exists() {
            return Err(Error::new(format!("dungeon {name:?} already exists")));
        }
        let env = Self {
            name: name.into(),
            dir,
            config,
        };
        env.validate()?;
        env.save()?;
        Ok(env)
    }

    pub(crate) fn save(&self) -> Result<()> {
        self.validate()?;
        let mut bytes = serde_json::to_vec_pretty(&self.config)?;
        bytes.push(b'\n');
        write_private(&self.dir.join("config.json"), &bytes)
    }

    fn validate(&self) -> Result<()> {
        if self.config.ssh_port < 1024 {
            return Err(Error::new("ssh_port must be 1024 or higher"));
        }
        if let Some(image) = &self.config.image {
            validate_image(image)?;
        }
        let mut names = std::collections::BTreeSet::new();
        for project in &self.config.projects {
            validate_project_name(&project.name)?;
            check_project_path(&project.path)?;
            if !names.insert(&project.name) {
                return Err(Error::new(format!(
                    "duplicate folder name {:?}",
                    project.name
                )));
            }
        }
        for entry in &self.config.opencode_import {
            crate::import::validate_entry(entry)?;
        }
        Ok(())
    }

    /// Where a project appears in the guest: at its host path, so paths and Git
    /// worktrees work on both sides, otherwise at `/workspace/NAME`.
    pub(crate) fn guest_path(&self, project: &Project) -> String {
        self.mirrored(project)
            .unwrap_or_else(|| workspace_path(project))
    }

    fn mirrored(&self, project: &Project) -> Option<String> {
        let path = &project.path;
        // The guest home is at another path than the Windows one, so the settings
        // OpenCode reads need their place there by name.
        if crate::windows::home().is_some()
            && project.mode != Mode::Copy
            && crate::import::source_dir()
                .and_then(|dir| Ok(dir.canonicalize()?))
                .is_ok_and(|dir| dir == *path)
        {
            return Some(crate::import::guest_dir());
        }
        // A copy must not cover, or appear inside, another project's files.
        let overlaps = |other: &Project| {
            !std::ptr::eq(other, project)
                && (other.path.starts_with(path) || path.starts_with(&other.path))
        };
        if project.mode == Mode::Copy
            && self
                .config
                .projects
                .iter()
                .any(|other| other.name != project.name && overlaps(other))
        {
            return None;
        }
        path.to_str()
            .filter(|_| free_in_guest(path, &host_home()))
            .map(str::to_string)
    }

    /// `~/PATH` names for a guest home at another path than the host's, as (path
    /// below home, target), so `~` paths match the host too. Hidden directories hold the guest's own
    /// settings, and a project inside another one is already reachable.
    fn home_links(&self) -> Vec<(String, String)> {
        let home = user_home();
        if Path::new(guest_home()) == home {
            return vec![];
        }
        self.config
            .projects
            .iter()
            .filter_map(|project| {
                let target = self.mirrored(project)?;
                let below = project.path.strip_prefix(&home).ok()?.to_str()?;
                let inside = self
                    .config
                    .projects
                    .iter()
                    .any(|p| p.path != project.path && project.path.starts_with(&p.path));
                (!below.starts_with('.') && !inside).then(|| (below.into(), target))
            })
            .collect()
    }

    /// Arguments for the guest's link script: `TARGET LINK` pairs.
    pub(crate) fn guest_links(&self) -> Vec<String> {
        let workspace = self.config.projects.iter().filter_map(|project| {
            let target = self.mirrored(project)?;
            Some((workspace_path(project), target))
        });
        let home = self
            .home_links()
            .into_iter()
            .map(|(below, target)| (format!("{}/{below}", guest_home()), target));
        workspace
            .chain(home)
            .flat_map(|(link, target)| [target, link])
            .collect()
    }

    /// Projects mounted inside the guest home, which need a directory there.
    pub(crate) fn home_mounts(&self) -> Vec<String> {
        let paths: Vec<String> = self
            .config
            .projects
            .iter()
            .map(|p| self.guest_path(p))
            .collect();
        let within = |path: &str, dir: &str| path != dir && Path::new(path).starts_with(dir);
        paths
            .iter()
            .filter(|path| within(path, guest_home()))
            .filter(|path| !paths.iter().any(|other| within(path, other)))
            .cloned()
            .collect()
    }

    /// The project that supplies a guest path, with the host path behind it.
    pub(crate) fn supplier(&self, guest: &str) -> Option<(&Project, PathBuf)> {
        self.config.projects.iter().find_map(|project| {
            let rest = Path::new(guest)
                .strip_prefix(self.guest_path(project))
                .ok()?;
            Some((project, self.mount_source(project).join(rest)))
        })
    }

    /// Where a copied project's private, guest-writable bytes live.
    pub(crate) fn copy_dir(&self, project: &Project) -> PathBuf {
        self.dir.join("copies").join(&project.name)
    }

    /// The host directory mounted for a project.
    pub(crate) fn mount_source(&self, project: &Project) -> PathBuf {
        match project.mode {
            Mode::Copy => self.copy_dir(project),
            Mode::Live | Mode::Readonly => project.path.clone(),
        }
    }

    /// The guest path of a host directory inside the most specific live or
    /// read-only project. A copy's source is not the copy, so it never maps.
    pub(crate) fn mapped(&self, dir: &Path) -> Option<String> {
        Some(self.within(dir, false)?.1)
    }

    /// The most specific shared folder that contains `dir`.
    pub(crate) fn sharing(&self, dir: &Path) -> Option<&Project> {
        Some(self.within(dir, false)?.0)
    }

    pub(crate) fn shared_mode(&self, dir: &Path) -> Option<Mode> {
        Some(self.sharing(dir)?.mode)
    }

    /// The safe copy made from `dir` or a directory above it, with the guest
    /// path of `dir` inside that copy.
    pub(crate) fn copied(&self, dir: &Path) -> Option<(Project, String)> {
        let (project, path) = self.within(dir, true)?;
        Some((project.clone(), path))
    }

    fn within(&self, dir: &Path, copies: bool) -> Option<(&Project, String)> {
        let project = self
            .config
            .projects
            .iter()
            .filter(|p| (p.mode == Mode::Copy) == copies && dir.starts_with(&p.path))
            .max_by_key(|p| p.path.components().count())?;
        let mut path = self.guest_path(project);
        for component in dir.strip_prefix(&project.path).ok()?.components() {
            let Component::Normal(part) = component else {
                return None;
            };
            path.push('/');
            path.push_str(part.to_str().filter(|s| safe_path_text(s))?);
        }
        Some((project, path))
    }

    /// Map the host working directory into the guest; never adds a mount.
    pub(crate) fn guest_cwd(&self, cwd: &Path) -> String {
        if let Some(path) = self.mapped(cwd) {
            return path;
        }
        match self.config.projects.as_slice() {
            [only] => self.guest_path(only),
            _ => guest_home().into(),
        }
    }

    pub(crate) fn add_project(
        &mut self,
        path: &Path,
        name: Option<&str>,
        mode: Mode,
    ) -> Result<&Project> {
        let path = real_folder(path)?;
        check_project_path(&path)?;
        // One live mount per host directory; copies of it may coexist under other names.
        if mode != Mode::Copy
            && self
                .config
                .projects
                .iter()
                .any(|p| p.path == path && p.mode != Mode::Copy)
        {
            return Err(Error::new(format!("{} is already shared", path.display())));
        }
        let name = match name {
            Some(name) => name.to_string(),
            None => path
                .file_name()
                .and_then(|n| n.to_str())
                .map(|n| {
                    n.chars()
                        .map(|c| {
                            if c.is_ascii_alphanumeric() || "._-".contains(c) {
                                c
                            } else {
                                '-'
                            }
                        })
                        .collect()
                })
                .unwrap_or_default(),
        };
        validate_project_name(&name)?;
        if self.config.projects.iter().any(|p| p.name == name) {
            return Err(Error::new(format!(
                "another shared folder is already named {name:?}. Give this one its own name with `dungeon share PATH --name NAME`"
            )));
        }
        self.config.projects.push(Project { path, name, mode });
        Ok(self.config.projects.last().expect("pushed"))
    }

    /// Find a project by guest name, or by host path when that is unambiguous.
    pub(crate) fn find_project(&self, target: &str) -> Result<usize> {
        if let Some(index) = self.config.projects.iter().position(|p| p.name == target) {
            return Ok(index);
        }
        let canonical = fs::canonicalize(target).unwrap_or_else(|_| PathBuf::from(target));
        let matches: Vec<usize> = (0..self.config.projects.len())
            .filter(|&i| self.config.projects[i].path == canonical)
            .collect();
        match matches.as_slice() {
            [index] => Ok(*index),
            [] => Err(Error::new(format!(
                "{target:?} is not shared with this dungeon"
            ))),
            _ => Err(Error::new(format!(
                "{target:?} matches several shared folders or copies. Use its name from `dungeon project list`"
            ))),
        }
    }
}

pub(crate) fn workspace_path(project: &Project) -> String {
    format!("{GUEST_WORKSPACE}/{}", project.name)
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

/// The home the user knows as `~`: the Windows one behind `dungeon.exe`, where
/// Dungeon itself lives in another home in Linux.
pub(crate) fn user_home() -> PathBuf {
    crate::windows::home()
        .map(|home| fs::canonicalize(&home).unwrap_or(home))
        .unwrap_or_else(host_home)
}

/// The host home as project paths spell it (they are canonical).
fn host_home() -> PathBuf {
    let home = home().unwrap_or_default();
    fs::canonicalize(&home).unwrap_or(home)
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
fn free_in_guest(path: &Path, host_home: &Path) -> bool {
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

fn validate_project_name(name: &str) -> Result<()> {
    if name.is_empty()
        || name.len() > 64
        || name.starts_with('.')
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
    {
        return Err(Error::new(format!(
            "invalid folder name {name:?}: use letters, digits, '.', '_' or '-'"
        )));
    }
    Ok(())
}

pub(crate) fn validate_image(image: &str) -> Result<()> {
    if image.is_empty()
        || image.len() > 255
        || image.starts_with('-')
        || !image
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "./:@_-".contains(c))
    {
        return Err(Error::new(format!("invalid image reference {image:?}")));
    }
    Ok(())
}

/// Text that can be passed safely inside an engine `--mount` value.
pub(crate) fn safe_path_text(text: &str) -> bool {
    !text.is_empty() && !text.chars().any(|c| c.is_control() || c == ',' || c == '"')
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

/// True for a directory of settings, such as `~/.config/opencode`, that programs
/// on the host load.
pub(crate) fn is_settings(path: &Path) -> bool {
    path.strip_prefix(user_home())
        .ok()
        .and_then(|rest| rest.to_str())
        .is_some_and(|rest| rest.starts_with('.'))
}

pub(crate) fn list() -> Result<Vec<String>> {
    let dir = root()?.join("envs");
    let mut names = Vec::new();
    match fs::read_dir(&dir) {
        Ok(entries) => {
            for entry in entries {
                let entry = entry?;
                if let Some(name) = entry.file_name().to_str()
                    && validate_name(name).is_ok()
                    && entry.path().join("config.json").is_file()
                {
                    names.push(name.to_string());
                }
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    names.sort();
    Ok(names)
}

/// Pick a free host loopback port not used by another environment.
pub(crate) fn free_ssh_port() -> Result<u16> {
    let mut used = Vec::new();
    for name in list()? {
        if let Ok(env) = Env::load(&name) {
            used.push(env.config.ssh_port);
        }
    }
    (42022..42122)
        .find(|port| {
            !used.contains(port) && std::net::TcpListener::bind(("127.0.0.1", *port)).is_ok()
        })
        .ok_or_else(|| Error::new("no free loopback port in 42022-42121; pass --ssh-port"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(projects: Vec<Project>) -> Env {
        Env {
            name: "t".into(),
            dir: PathBuf::from("/nonexistent"),
            config: Config {
                schema: SCHEMA,
                engine: Engine::Podman,
                image: None,
                ssh_port: 42022,
                projects,
                opencode_import: vec![],
                opencode_config: None,
                harnesses: vec![],
                auth_setup: vec![],
                connect_offered: false,
            },
        }
    }

    #[test]
    fn defaults_apply_the_most_specific_project_override() {
        let d: Defaults = serde_json::from_str(
            r#"{"image":"localhost/base:1","harness":"opencode","harnesses":["codex"],
                "projects":{"/src":{"harness":"claude"},
                            "/src/app":{"image":"localhost/app:1","harnesses":["claude"]}}}"#,
        )
        .unwrap();
        let app = d.resolve(Some(Path::new("/src/app/sub")));
        assert_eq!(app.image.as_deref(), Some("localhost/app:1"));
        assert_eq!(app.harness, Some(Harness::Opencode));
        assert_eq!(app.harnesses, [Harness::Claude, Harness::Codex]);
        assert_eq!(
            d.resolve(Some(Path::new("/src/lib"))).harness,
            Some(Harness::Claude)
        );
        assert_eq!(d.resolve(Some(Path::new("/srcx"))), d.resolve(None));
        assert!(serde_json::from_str::<Defaults>(r#"{"command":"x"}"#).is_err());
    }

    #[test]
    fn preferred_connect_client_follows_project_precedence() {
        use clap::ValueEnum;
        let d: Defaults = serde_json::from_str(
            r#"{"connect":"ssh","projects":{"/src":{"connect":"vscode"},"/src/app":{}}}"#,
        )
        .unwrap();
        assert_eq!(d.resolve(None).connect, Some(Client::Ssh));
        assert_eq!(
            d.resolve(Some(Path::new("/src/lib"))).connect,
            Some(Client::Vscode)
        );
        assert_eq!(
            d.resolve(Some(Path::new("/src/app"))).connect,
            Some(Client::Ssh)
        );
        assert!(serde_json::from_str::<Defaults>(r#"{"connect":"browser"}"#).is_err());
        for client in Client::value_variants() {
            let name = client.to_possible_value().unwrap();
            assert_eq!(name.get_name(), client.names()[0]);
            assert_eq!(
                serde_json::to_string(&client).unwrap(),
                format!("\"{}\"", client.names()[0])
            );
        }
    }

    #[test]
    fn config_mode_defaults_to_copy_only_for_existing_imports() {
        let mut e = env(vec![]);
        assert_eq!(e.config.config_mode(), ConfigMode::Follow);
        e.config.opencode_import = vec!["agents".into()];
        assert_eq!(e.config.config_mode(), ConfigMode::Copy);
        e.config.opencode_config = Some(ConfigMode::None);
        assert_eq!(e.config.config_mode(), ConfigMode::None);
        assert!(e.config.select(&[Harness::Codex, Harness::Claude]));
        assert!(!e.config.select(&[Harness::Claude]));
        assert_eq!(e.config.harnesses, [Harness::Claude, Harness::Codex]);
    }

    #[test]
    fn names_are_bounded_and_lowercase() {
        assert!(validate_name("default").is_ok());
        assert!(validate_name("a-1").is_ok());
        for bad in ["", "-a", "A", "a_b", "a/b", &"x".repeat(33)] {
            assert!(validate_name(bad).is_err(), "{bad}");
        }
    }

    fn project(path: &str, name: &str, mode: Mode) -> Project {
        Project {
            path: path.into(),
            name: name.into(),
            mode,
        }
    }

    #[test]
    fn cwd_maps_into_the_matching_live_project_but_not_a_copy() {
        let e = env(vec![
            project("/src/scratch", "scratch", Mode::Copy),
            project("/src/app", "app", Mode::Live),
            project("/src/lib", "lib", Mode::Readonly),
        ]);
        assert_eq!(
            e.guest_cwd(Path::new("/src/app/sub/dir")),
            "/src/app/sub/dir"
        );
        assert_eq!(e.guest_cwd(Path::new("/src/lib")), "/src/lib");
        assert_eq!(e.guest_cwd(Path::new("/src/scratch")), guest_home());
        assert_eq!(e.guest_cwd(Path::new("/elsewhere")), guest_home());
        let nested = env(vec![
            project("/src", "src", Mode::Live),
            project("/src/app", "app", Mode::Readonly),
        ]);
        assert_eq!(
            nested.mapped(Path::new("/src/app/x")).as_deref(),
            Some("/src/app/x")
        );
        assert_eq!(nested.mapped(Path::new("/other")), None);
        let one = env(vec![project("/src/app", "app", Mode::Live)]);
        assert_eq!(one.guest_cwd(Path::new("/elsewhere")), "/src/app");
    }

    #[test]
    fn projects_keep_their_host_path_unless_it_hides_guest_files() {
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

        // A copy keeps the host path only while it cannot be taken for live files.
        let alone = env(vec![project("/src/app", "scratch", Mode::Copy)]);
        assert_eq!(alone.guest_path(&alone.config.projects[0]), "/src/app");
        for live in ["/src/app", "/src", "/src/app/sub"] {
            let e = env(vec![
                project("/src/app", "scratch", Mode::Copy),
                project(live, "live", Mode::Live),
            ]);
            assert_eq!(
                e.guest_path(&e.config.projects[0]),
                "/workspace/scratch",
                "{live}"
            );
            assert_eq!(e.guest_path(&e.config.projects[1]), live);
        }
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
    fn projects_without_a_mode_are_live_and_copies_mount_from_the_env_dir() {
        let parsed: Project = serde_json::from_str(r#"{"path":"/src/app","name":"app"}"#).unwrap();
        assert_eq!(parsed.mode, Mode::Live);
        let e = env(vec![project("/src/app", "app-copy", Mode::Copy)]);
        assert_eq!(
            e.mount_source(&e.config.projects[0]),
            Path::new("/nonexistent/copies/app-copy")
        );
        assert!(
            serde_json::from_str::<Project>(r#"{"path":"/a","name":"a","mode":"rw"}"#).is_err()
        );
    }

    #[test]
    fn mount_unsafe_text_and_images_are_refused() {
        assert!(!safe_path_text("/a,b"));
        assert!(!safe_path_text("/a\nb"));
        assert!(!safe_path_text("/a\"b"));
        assert!(safe_path_text("/a b/c:d"));
        assert!(validate_image("localhost/dungeon-guest:0.4.0").is_ok());
        assert!(validate_image("--privileged").is_err());
        assert!(validate_image("a b").is_err());
    }
}
