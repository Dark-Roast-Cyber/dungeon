//! Private per-environment configuration under `$XDG_CONFIG_HOME/dungeon/envs/NAME`.
//! Nothing here is read from a project checkout.

use crate::engine::Engine;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};

pub(crate) const SCHEMA: u32 = 3;
pub(crate) const GUEST_HOME: &str = "/home/dungeon";
pub(crate) const GUEST_WORKSPACE: &str = "/workspace";
pub(crate) const GUEST_DATA: &str = "/data";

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
    /// A host data directory, read-only at `/data/NAME`. Not a workspace: it is
    /// never a working directory, and it may be an app's own data directory.
    Data,
}

impl Mode {
    pub(crate) fn describe(self) -> &'static str {
        match self {
            Mode::Live => "live, read/write",
            Mode::Readonly => "live, read-only",
            Mode::Copy => "isolated copy, read/write",
            Mode::Data => "host data, read-only",
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Mode::Live => "live",
            Mode::Readonly => "readonly",
            Mode::Copy => "copy",
            Mode::Data => "data",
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
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub(crate) projects: std::collections::BTreeMap<PathBuf, Defaults>,
}

impl Defaults {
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
        let image = |d: &Defaults| d.image.as_deref().map_or(Ok(()), validate_image);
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
            "invalid environment name {name:?}: use 1-32 lowercase letters, digits or '-'"
        )))
    }
}

pub(crate) fn private_dir(path: &Path) -> Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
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
                    "dungeon {name:?} does not exist; create it with `dungeon -d {name}` or `dungeon -d {name} init`"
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
            return Err(Error::new(format!(
                "environment {name:?} already exists; use `dungeon project add` or `dungeon destroy` first"
            )));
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
            check_path(&project.path, project.mode)?;
            if !names.insert(&project.name) {
                return Err(Error::new(format!(
                    "duplicate guest project name {:?}",
                    project.name
                )));
            }
        }
        for entry in &self.config.opencode_import {
            crate::import::validate_entry(entry)?;
        }
        Ok(())
    }

    pub(crate) fn guest_path(project: &Project) -> String {
        match project.mode {
            Mode::Data => format!("{GUEST_DATA}/{}", project.name),
            Mode::Live | Mode::Readonly | Mode::Copy => {
                format!("{GUEST_WORKSPACE}/{}", project.name)
            }
        }
    }

    /// Where a copied project's private, guest-writable bytes live.
    pub(crate) fn copy_dir(&self, project: &Project) -> PathBuf {
        self.dir.join("copies").join(&project.name)
    }

    /// The host directory mounted for a project.
    pub(crate) fn mount_source(&self, project: &Project) -> PathBuf {
        match project.mode {
            Mode::Copy => self.copy_dir(project),
            Mode::Live | Mode::Readonly | Mode::Data => project.path.clone(),
        }
    }

    /// The guest path of a host directory inside the most specific live or
    /// read-only project. A copy's source is not the copy, so it never maps,
    /// and data directories are not workspaces.
    pub(crate) fn mapped(&self, dir: &Path) -> Option<String> {
        let project = self
            .config
            .projects
            .iter()
            .filter(|p| matches!(p.mode, Mode::Live | Mode::Readonly) && dir.starts_with(&p.path))
            .max_by_key(|p| p.path.components().count())?;
        let mut path = Self::guest_path(project);
        for component in dir.strip_prefix(&project.path).ok()?.components() {
            let Component::Normal(part) = component else {
                return None;
            };
            path.push('/');
            path.push_str(part.to_str().filter(|s| safe_path_text(s))?);
        }
        Some(path)
    }

    /// Map the host working directory into the guest; never adds a mount.
    pub(crate) fn guest_cwd(&self, cwd: &Path) -> String {
        if let Some(path) = self.mapped(cwd) {
            return path;
        }
        let mut workspaces = self.config.projects.iter().filter(|p| p.mode != Mode::Data);
        match (workspaces.next(), workspaces.next()) {
            (Some(only), None) => Self::guest_path(only),
            _ => GUEST_HOME.into(),
        }
    }

    pub(crate) fn add_project(
        &mut self,
        path: &Path,
        name: Option<&str>,
        mode: Mode,
    ) -> Result<&Project> {
        let path =
            fs::canonicalize(path).map_err(|e| Error::new(format!("{}: {e}", path.display())))?;
        if !path.is_dir() {
            return Err(Error::new(format!("{} is not a directory", path.display())));
        }
        check_path(&path, mode)?;
        // One mount per host directory; copies of it may coexist under other names.
        if mode != Mode::Copy
            && let Some(existing) = self
                .config
                .projects
                .iter()
                .find(|p| p.path == path && p.mode != Mode::Copy)
        {
            return Err(Error::new(format!(
                "{} is already shared as {} ({})",
                path.display(),
                Self::guest_path(existing),
                existing.mode.label()
            )));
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
                "guest name {name:?} is already used; choose another with `dungeon project add PATH --name NAME`"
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
                "{target:?} is not a project of this environment"
            ))),
            _ => Err(Error::new(format!(
                "{target:?} matches several projects; use the guest name"
            ))),
        }
    }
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
            "invalid guest project name {name:?}: use letters, digits, '.', '_' or '-'"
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

/// Credential stores and browser profiles, relative to the host home. No
/// mount may be one of these, sit inside one, or contain one. Not exhaustive.
const CREDENTIALS: &[&str] = &[
    ".ssh",
    ".gnupg",
    ".aws",
    ".azure",
    ".docker",
    ".kube",
    ".codex",
    ".claude",
    ".password-store",
    ".pki",
    ".mozilla",
    ".config/gh",
    ".config/git",
    ".config/gcloud",
    ".config/op",
    ".config/1Password",
    ".config/rclone",
    ".config/opencode",
    ".config/github-copilot",
    ".config/google-chrome",
    ".config/chromium",
    ".config/BraveSoftware",
    ".config/microsoft-edge",
    ".local/share/keyrings",
    ".local/share/kwalletd",
    ".local/share/opencode",
    "Library/Keychains",
    "Library/Cookies",
    "Library/Application Support/Google",
    "Library/Application Support/Firefox",
    "Library/Application Support/BraveSoftware",
    "Library/Application Support/Microsoft Edge",
    "Library/Application Support/1Password",
    "Library/Application Support/com.apple.TCC",
];

/// Host locations that hold many apps' configuration, state or caches. Projects
/// may not be inside them. A data directory may be one app's directory inside
/// them, but never one of these locations or an ancestor of one.
const APP_LOCATIONS: &[&str] = &[
    ".config",
    ".local",
    ".local/share",
    ".local/state",
    ".cache",
    "Library",
    "Library/Application Support",
    "Library/Containers",
    "Library/Group Containers",
    "Library/Caches",
    "Library/Preferences",
];

/// Check a mount source for its mode. Every mode refuses `/`, the host home and
/// its ancestors, Dungeon's private state and credential stores. Projects also
/// refuse host configuration, state and cache locations; data directories may
/// be one app's directory inside them, so a meeting-notes app's folder can be
/// shared read-only without sharing its neighbours.
pub(crate) fn check_path(path: &Path, mode: Mode) -> Result<()> {
    let text = path.to_str().filter(|t| safe_path_text(t)).ok_or_else(|| {
        Error::new(format!(
            "{} must be UTF-8 without commas, quotes or control characters",
            path.display()
        ))
    })?;
    if !path.is_absolute() || text == "/" {
        return Err(Error::new(format!("refusing path {text}")));
    }
    let home = home()?;
    if home.starts_with(path) {
        return Err(Error::new(format!(
            "refusing {text}: it is the host home or one of its ancestors; add a project directory instead"
        )));
    }
    let root = root()?;
    if path.starts_with(&root) || root.starts_with(path) {
        return Err(Error::new(format!(
            "refusing {text}: it contains Dungeon's private configuration"
        )));
    }
    let config_home = config_home()?;
    let locations = APP_LOCATIONS
        .iter()
        .map(|l| home.join(l))
        .chain(std::iter::once(config_home.clone()));
    for location in locations {
        if mode == Mode::Data && location.starts_with(path) {
            return Err(Error::new(format!(
                "refusing {text}: name one app's directory inside {}, not the whole location",
                location.display()
            )));
        }
        if mode != Mode::Data && path.starts_with(&location) {
            return Err(Error::new(format!(
                "refusing {text}: host configuration and cache directories are not projects; \
                 to share one app's data read-only, use `dungeon project add PATH --data`"
            )));
        }
    }
    // A relocated XDG_CONFIG_HOME holds the same credential stores as ~/.config.
    let relocated = CREDENTIALS.iter().filter_map(|s| {
        s.strip_prefix(".config/")
            .map(|rest| config_home.join(rest))
    });
    for secret in CREDENTIALS.iter().map(|s| home.join(s)).chain(relocated) {
        if path.starts_with(&secret) || secret.starts_with(path) {
            return Err(Error::new(format!(
                "refusing {text}: host credential directories are never shared"
            )));
        }
    }
    Ok(())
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
            "/workspace/app/sub/dir"
        );
        assert_eq!(e.guest_cwd(Path::new("/src/lib")), "/workspace/lib");
        assert_eq!(e.guest_cwd(Path::new("/src/scratch")), GUEST_HOME);
        assert_eq!(e.guest_cwd(Path::new("/elsewhere")), GUEST_HOME);
        let nested = env(vec![
            project("/src", "src", Mode::Live),
            project("/src/app", "app", Mode::Readonly),
        ]);
        assert_eq!(
            nested.mapped(Path::new("/src/app/x")).as_deref(),
            Some("/workspace/app/x")
        );
        assert_eq!(nested.mapped(Path::new("/other")), None);
        let one = env(vec![project("/src/app", "app", Mode::Live)]);
        assert_eq!(one.guest_cwd(Path::new("/elsewhere")), "/workspace/app");
    }

    #[test]
    fn data_directories_live_under_data_and_are_never_the_working_directory() {
        let e = env(vec![
            project("/src/app", "app", Mode::Live),
            project("/notes", "notes", Mode::Data),
        ]);
        let notes = &e.config.projects[1];
        assert_eq!(Env::guest_path(notes), "/data/notes");
        assert_eq!(e.mount_source(notes), Path::new("/notes"));
        assert_eq!(e.mapped(Path::new("/notes/today")), None);
        assert_eq!(e.guest_cwd(Path::new("/notes")), "/workspace/app");
        let only_data = env(vec![project("/notes", "notes", Mode::Data)]);
        assert_eq!(only_data.guest_cwd(Path::new("/elsewhere")), GUEST_HOME);
        let parsed: Project =
            serde_json::from_str(r#"{"path":"/notes","name":"notes","mode":"data"}"#).unwrap();
        assert_eq!(parsed.mode, Mode::Data);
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
