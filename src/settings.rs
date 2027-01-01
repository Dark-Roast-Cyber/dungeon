//! `config.toml`: the one file people edit by hand. It holds their defaults and
//! the limits of every dungeon. Commands edit it in place and keep comments.
//! What Dungeon records for itself is in each dungeon's `config.json` (`env.rs`).

use crate::env::{Harness, validate_image, validate_name};
use crate::network::{MAX_ENTRIES, Network, Range};
use crate::paths::{private_dir, root, user_home, write_private};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind::NotFound;
use std::path::{Path, PathBuf};
use toml_edit::{Array, Document, DocumentMut, Item, Key, Table, TableLike, Value};

/// A new file: every setting explained and commented out, so that removing one `#`
/// is all it takes. Headings stay, or that line would end up under another one.
const TEMPLATE: &str = include_str!("config.toml");

/// Where a setting can be written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Level {
    General,
    Dungeon,
    Folder,
}

/// The place one change is for.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Scope<'a> {
    General,
    Dungeon(&'a str),
    Folder(&'a Path),
}

impl Scope<'_> {
    pub(crate) fn level(&self) -> Level {
        match self {
            Scope::General => Level::General,
            Scope::Dungeon(_) => Level::Dungeon,
            Scope::Folder(_) => Level::Folder,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Kind {
    Bool,
    /// One agent.
    Choice,
    /// Any number of agents.
    Choices,
    Number,
    Text,
    Addresses,
}

impl Kind {
    pub(crate) fn is_list(self) -> bool {
        matches!(self, Kind::Choices | Kind::Addresses)
    }

    pub(crate) fn choices(self) -> Option<Vec<&'static str>> {
        matches!(self, Kind::Choice | Kind::Choices)
            .then(|| Harness::ALL.map(Harness::command).to_vec())
    }
}

/// When a change reaches a dungeon that exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Applies {
    Now,
    /// The next time `dungeon` opens an agent.
    NextOpen,
    /// Part of the container's arguments, so it takes a `reload`.
    Restart,
    NewDungeons,
}

/// One setting as commands and other programs see it. What it does is explained in
/// `config.toml`, above its example.
pub(crate) struct Setting {
    /// As in `config.toml`, with its heading.
    pub(crate) key: &'static str,
    pub(crate) kind: Kind,
    pub(crate) levels: &'static [Level],
    pub(crate) applies: Applies,
    /// For someone who has not read anything yet, and true when the setting is on.
    pub(crate) title: &'static str,
    /// What a dungeon gets. No dungeon has an empty name, so that is what all get.
    pub(crate) effective: fn(&Settings, &str) -> Json,
}

/// Every setting there is, in the order of `config.toml`.
pub(crate) const SETTINGS: &[Setting] = {
    use Level::{Dungeon, Folder, General};
    &[
        Setting {
            key: "agent",
            kind: Kind::Choice,
            levels: &[General, Folder],
            applies: Applies::NextOpen,
            title: "Agent to open",
            effective: |s, _| json!(s.agent),
        },
        Setting {
            key: "agents",
            kind: Kind::Choices,
            levels: &[General, Folder],
            applies: Applies::NextOpen,
            title: "More agents to install",
            effective: |s, _| json!(s.at(None).agents),
        },
        Setting {
            key: "keep_running",
            kind: Kind::Bool,
            levels: &[General],
            applies: Applies::NextOpen,
            title: "Agents keep working when you close the terminal",
            effective: |s, _| json!(s.keep_running),
        },
        Setting {
            key: "git_identity",
            kind: Kind::Bool,
            levels: &[General],
            applies: Applies::NextOpen,
            title: "Your name on commits",
            effective: |s, _| json!(s.shares_identity()),
        },
        Setting {
            key: "default_dungeon",
            kind: Kind::Text,
            levels: &[General, Folder],
            applies: Applies::Now,
            title: "Usual dungeon",
            effective: |s, _| json!(s.default_dungeon),
        },
        Setting {
            key: "image",
            kind: Kind::Text,
            levels: &[General, Folder],
            applies: Applies::NewDungeons,
            title: "Your own system image",
            effective: |s, _| json!(s.image),
        },
        Setting {
            key: "network.localhost",
            kind: Kind::Bool,
            levels: &[General, Dungeon],
            applies: Applies::Restart,
            title: "This computer's servers",
            effective: |s, dungeon| json!(s.network(dungeon).localhost),
        },
        Setting {
            key: "network.local_network",
            kind: Kind::Bool,
            levels: &[General, Dungeon],
            applies: Applies::Restart,
            title: "Devices near you",
            effective: |s, dungeon| json!(s.network(dungeon).local_network),
        },
        Setting {
            key: "network.internet",
            kind: Kind::Bool,
            levels: &[General, Dungeon],
            applies: Applies::Restart,
            title: "The internet",
            effective: |s, dungeon| json!(s.network(dungeon).internet),
        },
        Setting {
            key: "network.allow",
            kind: Kind::Addresses,
            levels: &[General, Dungeon],
            applies: Applies::Restart,
            title: "Always reachable",
            effective: |s, dungeon| json!(s.network(dungeon).allow),
        },
        Setting {
            key: "network.block",
            kind: Kind::Addresses,
            levels: &[General, Dungeon],
            applies: Applies::Restart,
            title: "Never reachable",
            effective: |s, dungeon| json!(s.network(dungeon).block),
        },
        Setting {
            key: "limits.git_guard",
            kind: Kind::Bool,
            levels: &[General, Dungeon],
            applies: Applies::Restart,
            title: "Protect Git settings and hooks",
            effective: |s, dungeon| json!(s.limits(dungeon).git_guard),
        },
        Setting {
            key: "limits.no_nested_containers",
            kind: Kind::Bool,
            levels: &[General, Dungeon],
            applies: Applies::Restart,
            title: "Protect this computer's kernel",
            effective: |s, dungeon| json!(s.limits(dungeon).no_nested_containers),
        },
        Setting {
            key: "limits.pids_limit",
            kind: Kind::Number,
            levels: &[General, Dungeon],
            applies: Applies::Restart,
            title: "Most processes at once",
            effective: |s, dungeon| json!(s.limits(dungeon).pids_limit),
        },
    ]
};

/// For keys in this program; typed ones are looked up in `SETTINGS`.
pub(crate) fn setting(key: &str) -> &'static Setting {
    let found = SETTINGS.iter().find(|setting| setting.key == key);
    found.expect("the key is in the table")
}

impl Setting {
    /// Its heading, if it is below one, and its name there.
    fn split(&self) -> (Option<&'static str>, &'static str) {
        match self.key.split_once('.') {
            Some((heading, name)) => (Some(heading), name),
            None => (None, self.key),
        }
    }

    /// Its name inside a folder's or dungeon's part of the file.
    pub(crate) fn key_at(&self, level: Level) -> &'static str {
        match (level, self.key) {
            (Level::Folder, "default_dungeon") => "dungeon",
            (_, key) => key,
        }
    }

    /// Where `config.toml` has it, with the folder key that is there already.
    fn place(&self, scope: Scope<'_>, settings: &Settings) -> Result<Vec<String>> {
        let mut place = match scope {
            Scope::General => vec![],
            Scope::Dungeon(name) => vec!["dungeon".into(), name.into()],
            Scope::Folder(dir) => vec!["folder".into(), settings.folder_key(dir)?],
        };
        place.extend(self.key_at(scope.level()).split('.').map(String::from));
        Ok(place)
    }

    /// The example line in the template, and the last line of its explanation.
    fn example(&self) -> (&'static str, &'static str) {
        let line = example(TEMPLATE, self).expect("the template has every setting");
        let above = TEMPLATE[..line.start].lines().next_back();
        (&TEMPLATE[line], above.unwrap_or_default())
    }

    /// What it does, from the template.
    pub(crate) fn help(&self) -> String {
        let line = example(TEMPLATE, self).expect("the template has every setting");
        let lines = TEMPLATE[comment_above(TEMPLATE, line.start)..line.start].lines();
        let words: Vec<&str> = lines
            .map(|line| line.trim_start_matches(['#', ' ']))
            .collect();
        words.join(" ")
    }

    /// Typed values as they go in the file. Whether they make sense there is for
    /// `Settings::validate`.
    fn value(&self, given: &[String]) -> Result<Value> {
        let one = |what: &str| match given {
            [one] => Ok(one.as_str()),
            _ => Err(Error::new(format!("{} takes one value: {what}", self.key))),
        };
        Ok(match self.kind {
            Kind::Bool => {
                let text = one("on or off")?;
                match text.to_ascii_lowercase().as_str() {
                    "on" | "true" | "yes" => true.into(),
                    "off" | "false" | "no" => false.into(),
                    _ => {
                        return Err(Error::new(format!(
                            "{} is on or off, not {text:?}",
                            self.key
                        )));
                    }
                }
            }
            Kind::Choice => self.entry(one("an agent")?)?.into(),
            Kind::Text => one("a name")?.into(),
            Kind::Number => {
                let text = one("a number")?;
                let number = text.parse::<u32>().map_err(|_| {
                    Error::new(format!(
                        "{} is a whole number, such as 4096, not {text:?}",
                        self.key
                    ))
                })?;
                i64::from(number).into()
            }
            Kind::Choices | Kind::Addresses => {
                let list: Result<Array> = given.iter().map(|text| self.entry(text)).collect();
                list?.into()
            }
        })
    }

    /// One agent or address, spelled the usual way.
    fn entry(&self, text: &str) -> Result<String> {
        if self.kind == Kind::Addresses {
            return Ok(text.parse::<Range>()?.to_string());
        }
        let agent = Harness::ALL.into_iter().find(|h| h.command() == text);
        agent.map(|h| h.command().into()).ok_or_else(|| {
            let all = Harness::ALL.map(Harness::command).join(", ");
            Error::new(format!("there is no agent {text:?}. Choose from {all}"))
        })
    }
}

/// What to do with one setting.
pub(crate) enum Change {
    Set(Vec<String>),
    /// Only for lists: entries to take away, then those to add.
    Edit {
        remove: Vec<String>,
        add: Vec<String>,
    },
    Unset,
}

/// The settings before and after a change, and what the file had at its place.
pub(crate) struct Changed {
    pub(crate) before: Settings,
    pub(crate) after: Settings,
    pub(crate) old: Option<Json>,
    pub(crate) new: Option<Json>,
}

/// Change one setting. What it is for must be one of its levels.
pub(crate) fn change(scope: Scope<'_>, setting: &Setting, change: &Change) -> Result<Changed> {
    let (mut old, mut new) = (None, None);
    let (before, after) = edit(|settings, doc| {
        let place = setting.place(scope, settings)?;
        old = read_at(doc.as_table(), &place);
        match change {
            Change::Set(values) => put(doc, &place, setting, setting.value(values)?)?,
            Change::Unset => take_out(doc, &place, Some(setting))?,
            Change::Edit { remove, add } => {
                let entries = |list: &[String]| -> Result<Vec<String>> {
                    list.iter().map(|text| setting.entry(text)).collect()
                };
                let (remove, add) = (entries(remove)?, entries(add)?);
                let mut list = strings(old.as_ref());
                if !matches!(scope, Scope::General) {
                    let general = setting.place(Scope::General, settings)?;
                    let general = strings(read_at(doc.as_table(), &general).as_ref());
                    if let Some(text) = remove
                        .iter()
                        .find(|text| !list.contains(text) && general.contains(text))
                    {
                        return Err(Error::new(format!(
                            "{text} is in {} for everything. Remove it there with `dungeon config set {} --remove {text}`",
                            setting.key, setting.key
                        )));
                    }
                }
                list.retain(|text| !remove.contains(text));
                list.extend(add);
                if list.is_empty() {
                    take_out(doc, &place, Some(setting))?;
                } else {
                    put(
                        doc,
                        &place,
                        setting,
                        list.into_iter().collect::<Array>().into(),
                    )?;
                }
            }
        }
        prune(doc, &place)?;
        new = read_at(doc.as_table(), &place);
        Ok(())
    })?;
    Ok(Changed {
        before,
        after,
        old,
        new,
    })
}

fn strings(list: Option<&Json>) -> Vec<String> {
    let list = list.and_then(Json::as_array).into_iter().flatten();
    list.filter_map(|text| text.as_str().map(String::from))
        .collect()
}

/// The whole file, to show what is set where.
pub(crate) struct Contents {
    pub(crate) settings: Settings,
    doc: DocumentMut,
}

/// A folder with settings of its own.
pub(crate) struct OwnFolder {
    /// As it is written in the file.
    pub(crate) key: String,
    pub(crate) path: PathBuf,
}

impl Contents {
    pub(crate) fn load() -> Result<Self> {
        let text = read_or_import()?.unwrap_or_default();
        let settings = parse(&text)?;
        let doc = text.parse().map_err(|e| Error::new(format!("{e}")))?;
        Ok(Self { settings, doc })
    }

    /// What the file has at this very place, whatever applies in the end.
    pub(crate) fn value(&self, scope: Scope<'_>, setting: &Setting) -> Option<Json> {
        read_at(
            self.doc.as_table(),
            &setting.place(scope, &self.settings).ok()?,
        )
    }

    pub(crate) fn folders(&self) -> Vec<OwnFolder> {
        let keys = self.settings.folder.keys();
        keys.map(|key| OwnFolder {
            key: key.clone(),
            path: real(key),
        })
        .collect()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(crate) struct Settings {
    /// What `dungeon` opens.
    pub(crate) agent: Option<Harness>,
    /// Installed besides it.
    pub(crate) agents: Vec<Harness>,
    /// Whether `dungeon` opens Claude Code and Codex so that they outlive the terminal.
    pub(crate) keep_running: bool,
    /// Whether dungeons get the user's name and email for Git. Yes, unless turned off.
    pub(crate) git_identity: Option<bool>,
    /// For new dungeons; an existing one keeps its image.
    pub(crate) image: Option<String>,
    /// The dungeon used without `-d` or `DUNGEON_ENV`.
    pub(crate) default_dungeon: Option<String>,
    pub(crate) network: NetworkChoice,
    pub(crate) limits: LimitsChoice,
    pub(crate) dungeon: BTreeMap<String, Own>,
    /// By host folder, for it and everything below.
    folder: BTreeMap<String, Folder>,
}

/// What one dungeon does differently.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(crate) struct Own {
    pub(crate) network: NetworkChoice,
    pub(crate) limits: LimitsChoice,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(crate) struct NetworkChoice {
    pub(crate) localhost: Option<bool>,
    pub(crate) local_network: Option<bool>,
    pub(crate) internet: Option<bool>,
    pub(crate) allow: Vec<Range>,
    pub(crate) block: Vec<Range>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(crate) struct LimitsChoice {
    pub(crate) git_guard: Option<bool>,
    pub(crate) no_nested_containers: Option<bool>,
    /// 0: the engine's own limit.
    pub(crate) pids_limit: Option<u32>,
}

/// The limits one dungeon has. The default is none.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Limits {
    /// Keep live projects' `.git/config` and `.git/hooks` read-only in the guest.
    pub(crate) git_guard: bool,
    /// Keep the guest from creating namespaces, which containers and sandboxes
    /// need. Not the default because Codex needs them.
    pub(crate) no_nested_containers: bool,
    /// Cap on guest processes and threads. Absent: the engine's own.
    pub(crate) pids_limit: Option<u32>,
}

impl Limits {
    /// By the names in `config.toml`, to find them there.
    pub(crate) fn describe(&self) -> String {
        let mut on = vec![];
        if self.git_guard {
            on.push("git_guard".to_string());
        }
        if self.no_nested_containers {
            on.push("no_nested_containers".into());
        }
        if let Some(most) = self.pids_limit {
            on.push(format!("pids_limit {most}"));
        }
        if on.is_empty() {
            "none".into()
        } else {
            on.join(", ")
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(crate) struct Folder {
    pub(crate) dungeon: Option<String>,
    pub(crate) agent: Option<Harness>,
    pub(crate) agents: Vec<Harness>,
    pub(crate) image: Option<String>,
}

pub(crate) fn path() -> Result<PathBuf> {
    Ok(root()?.join("config.toml"))
}

/// Whether there is a file. A link is refused: it may lead into a shared folder,
/// where an agent could change its own limits.
fn present() -> Result<bool> {
    let path = path()?;
    match path.symlink_metadata() {
        Ok(meta) if meta.is_file() => Ok(true),
        Ok(_) => Err(Error::new(format!(
            "{} is not a regular file. Dungeon does not follow links there, because an agent could change the file one leads to",
            path.display()
        ))),
        Err(e) if e.kind() == NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

fn read() -> Result<Option<String>> {
    if !present()? {
        return Ok(None);
    }
    let path = path()?;
    fs::read_to_string(&path)
        .map(Some)
        .map_err(|e| Error::new(format!("{}: {e}", path.display())))
}

/// The file's text, `None` without one, after moving an older file here.
fn read_or_import() -> Result<Option<String>> {
    match read()? {
        None if root()?.join("defaults.json").exists() => {
            let _lock = lock()?;
            // Another command may have moved it by now.
            read()?.map_or_else(import_defaults, |text| Ok(Some(text)))
        }
        text => Ok(text),
    }
}

/// Held while this file or a `config.json` is read, changed and written, so that of
/// two commands neither undoes the other's change.
pub(crate) fn lock() -> Result<fs::File> {
    let root = root()?;
    private_dir(&root)?;
    let file = fs::File::create(root.join("config.lock"))?;
    file.lock()?;
    Ok(file)
}

fn parse(text: &str) -> Result<Settings> {
    check(text).map_err(|e| {
        let path = path().unwrap_or_default();
        Error::new(format!(
            "{} has a mistake. Correct it with `dungeon config edit`\n{e}",
            crate::paths::tilde(&path)
        ))
    })
}

fn check(text: &str) -> Result<Settings> {
    let settings: Settings =
        toml_edit::de::from_str(text).map_err(|e| Error::new(e.to_string()))?;
    settings.validate()?;
    Ok(settings)
}

impl Settings {
    pub(crate) fn load() -> Result<Self> {
        read_or_import()?.map_or_else(|| Ok(Self::default()), |text| parse(&text))
    }

    fn validate(&self) -> Result<()> {
        let networks = self.dungeon.values().map(|own| &own.network);
        for network in networks.chain([&self.network]) {
            if network.allow.len() + network.block.len() > MAX_ENTRIES {
                return Err(Error::new(format!(
                    "at most {MAX_ENTRIES} addresses and ranges can be allowed or blocked. Combine some into larger ranges"
                )));
            }
        }
        let limits = self.dungeon.values().map(|own| &own.limits);
        for limits in limits.chain([&self.limits]) {
            if limits.pids_limit.is_some_and(|n| (1..64).contains(&n)) {
                return Err(Error::new(
                    "pids_limit must be at least 64, or 0 for the engine's own limit",
                ));
            }
        }
        let folders = self.folder.values().map(|f| (&f.dungeon, &f.image));
        for (dungeon, image) in folders.chain([(&self.default_dungeon, &self.image)]) {
            dungeon.as_deref().map_or(Ok(()), validate_name)?;
            image.as_deref().map_or(Ok(()), validate_image)?;
        }
        for name in self.dungeon.keys() {
            validate_name(name)?;
        }
        let mut folders = BTreeMap::new();
        for key in self.folder.keys() {
            let path = absolute(key)
                .ok_or_else(|| Error::new(format!("folder {key:?} must start with / or ~/")))?;
            if let Some(other) = folders.insert(path, key) {
                return Err(Error::new(format!(
                    "folders {other:?} and {key:?} are the same. Put their settings together"
                )));
            }
        }
        Ok(())
    }

    pub(crate) fn shares_identity(&self) -> bool {
        self.git_identity != Some(false)
    }

    /// The key that already means `dir`, or a new one.
    fn folder_key(&self, dir: &Path) -> Result<String> {
        if let Some(key) = self.folder.keys().find(|key| real(key) == dir) {
            return Ok(key.clone());
        }
        let text = |path: &Path| {
            path.to_str().map(String::from).ok_or_else(|| {
                Error::new(format!(
                    "{} cannot have settings: its name is not plain text",
                    crate::paths::tilde(path)
                ))
            })
        };
        Ok(match dir.strip_prefix(user_home()) {
            Ok(rest) if rest.as_os_str().is_empty() => "~".into(),
            Ok(rest) => format!("~/{}", text(rest)?),
            Err(_) => text(dir)?,
        })
    }

    /// The closest `folder` entry for `dir`.
    fn closest(&self, dir: Option<&Path>) -> Option<&Folder> {
        let dir = dir?;
        self.folder
            .iter()
            .map(|(key, folder)| (real(key), folder))
            // Of two that lead to one folder, the first, as when saving.
            .rev()
            .filter(|(path, _)| dir.starts_with(path))
            .max_by_key(|(path, _)| path.components().count())
            .map(|(_, folder)| folder)
    }

    /// Whether a `folder` entry names the dungeon for `dir`.
    pub(crate) fn names_dungeon(&self, dir: &Path) -> bool {
        self.closest(Some(dir)).is_some_and(|f| f.dungeon.is_some())
    }

    /// What applies in `dir`: its closest `folder` entry over the general settings.
    pub(crate) fn at(&self, dir: Option<&Path>) -> Folder {
        let mut found = Folder {
            dungeon: self.default_dungeon.clone(),
            agent: self.agent,
            agents: self.agents.clone(),
            image: self.image.clone(),
        };
        if let Some(folder) = self.closest(dir) {
            found.dungeon = folder.dungeon.clone().or(found.dungeon);
            found.agent = folder.agent.or(found.agent);
            found.agents.extend(&folder.agents);
            found.image = folder.image.clone().or(found.image);
        }
        found.agents.sort();
        found.agents.dedup();
        found
    }

    /// What this dungeon can reach: its own switches, else the general ones, else
    /// on. Addresses on either level's lists count.
    pub(crate) fn network(&self, name: &str) -> Network {
        let none = NetworkChoice::default();
        let own = self.dungeon.get(name).map_or(&none, |own| &own.network);
        let all = &self.network;
        let both = |own: &[Range], all: &[Range]| {
            let mut list = [own, all].concat();
            list.sort();
            list.dedup();
            list
        };
        Network {
            localhost: own.localhost.or(all.localhost).unwrap_or(true),
            local_network: own.local_network.or(all.local_network).unwrap_or(true),
            internet: own.internet.or(all.internet).unwrap_or(true),
            allow: both(&own.allow, &all.allow),
            block: both(&own.block, &all.block),
        }
    }

    /// These settings with another choice for one dungeon.
    pub(crate) fn with_network(&self, name: &str, choice: &NetworkChoice) -> Self {
        let mut new = self.clone();
        new.dungeon.entry(name.into()).or_default().network = choice.clone();
        new
    }

    pub(crate) fn limits(&self, name: &str) -> Limits {
        let none = LimitsChoice::default();
        let own = self.dungeon.get(name).map_or(&none, |own| &own.limits);
        let all = &self.limits;
        Limits {
            git_guard: own.git_guard.or(all.git_guard).unwrap_or(false),
            no_nested_containers: own
                .no_nested_containers
                .or(all.no_nested_containers)
                .unwrap_or(false),
            pids_limit: own.pids_limit.or(all.pids_limit).filter(|n| *n > 0),
        }
    }
}

/// The path a `folder` key means. Only its text counts here, so what is in a shared
/// folder cannot make the file invalid.
fn absolute(key: &str) -> Option<PathBuf> {
    match key.strip_prefix('~') {
        Some("") => Some(user_home().to_path_buf()),
        Some(rest) => Some(user_home().join(rest.strip_prefix('/')?)),
        None => key.starts_with('/').then(|| PathBuf::from(key)),
    }
}

/// The same without links, like the folders it is compared with.
fn real(key: &str) -> PathBuf {
    let path = absolute(key).unwrap_or_default();
    path.canonicalize().unwrap_or(path)
}

/// Write the file with every setting explained, if there is none. One that is
/// there may be unreadable: its editor is how to correct that.
pub(crate) fn ensure_file() -> Result<PathBuf> {
    if !present()? && read_or_import()?.is_none() {
        let _lock = lock()?;
        if !present()? {
            write_private(&path()?, TEMPLATE.as_bytes())?;
        }
    }
    path()
}

pub(crate) fn set_agent(agent: Harness) -> Result<()> {
    let agent = Change::Set(vec![agent.command().into()]);
    change(Scope::General, setting("agent"), &agent).map(|_| ())
}

/// Make `name` the dungeon for `dir`, under the key that already means it.
pub(crate) fn set_folder_dungeon(dir: &Path, name: &str) -> Result<()> {
    let name = Change::Set(vec![name.into()]);
    change(Scope::Folder(dir), setting("default_dungeon"), &name).map(|_| ())
}

/// Change what one dungeon does differently on the network. `change` gets the
/// settings as they are now and may refuse.
pub(crate) fn set_network(
    name: &str,
    change: impl FnOnce(&Settings) -> Result<NetworkChoice>,
) -> Result<()> {
    edit(|settings, doc| {
        let own = settings.dungeon.get(name).map(|own| own.network.clone());
        let own = own.unwrap_or_default();
        let choice = change(settings)?;
        let list = |list: &[Range]| {
            let list: Array = list.iter().map(Range::to_string).collect();
            (!list.is_empty()).then(|| Value::from(list))
        };
        for (key, changed, value) in [
            (
                "network.localhost",
                choice.localhost != own.localhost,
                choice.localhost.map(Value::from),
            ),
            (
                "network.local_network",
                choice.local_network != own.local_network,
                choice.local_network.map(Value::from),
            ),
            (
                "network.internet",
                choice.internet != own.internet,
                choice.internet.map(Value::from),
            ),
            (
                "network.allow",
                choice.allow != own.allow,
                list(&choice.allow),
            ),
            (
                "network.block",
                choice.block != own.block,
                list(&choice.block),
            ),
        ] {
            // An empty list that stays so may have a comment that says why.
            if changed {
                let setting = setting(key);
                let place = setting.place(Scope::Dungeon(name), settings)?;
                match value {
                    Some(value) => put(doc, &place, setting, value)?,
                    None => take_out(doc, &place, None)?,
                }
            }
        }
        if choice == NetworkChoice::default() && choice != own {
            clear(doc, name, Some("network"))?;
        }
        Ok(())
    })
    .map(|_| ())
}

/// Add limits for one dungeon; those not given stay as they are.
pub(crate) fn add_limits(name: &str, choice: &LimitsChoice) -> Result<()> {
    if *choice == LimitsChoice::default() {
        return Ok(());
    }
    edit(|settings, doc| {
        let pids = choice.pids_limit.map(|n| Value::from(i64::from(n)));
        for (key, value) in [
            ("limits.git_guard", choice.git_guard.map(Value::from)),
            (
                "limits.no_nested_containers",
                choice.no_nested_containers.map(Value::from),
            ),
            ("limits.pids_limit", pids),
        ] {
            if let Some(value) = value {
                let setting = setting(key);
                let place = setting.place(Scope::Dungeon(name), settings)?;
                put(doc, &place, setting, value)?;
            }
        }
        Ok(())
    })
    .map(|_| ())
}

/// Drop everything about a deleted dungeon, so plain `dungeon` does not make it
/// again. True when something changed.
pub(crate) fn forget(name: &str) -> Result<bool> {
    let mut found = false;
    edit(|settings, doc| {
        let named = |dungeon: &Option<String>| dungeon.as_deref() == Some(name);
        let usual = setting("default_dungeon");
        if named(&settings.default_dungeon) {
            take_out(doc, &["default_dungeon".into()], Some(usual))?;
            found = true;
        }
        if settings.dungeon.contains_key(name) {
            clear(doc, name, None)?;
            found = true;
        }
        for (key, _) in settings.folder.iter().filter(|(_, f)| named(&f.dungeon)) {
            let place = ["folder".into(), key.clone(), "dungeon".into()];
            take_out(doc, &place, None)?;
            prune(doc, &place)?;
            found = true;
        }
        Ok(())
    })?;
    Ok(found)
}

/// Take out all a dungeon does differently, or only what is below one heading.
fn clear(doc: &mut DocumentMut, name: &str, heading: Option<&str>) -> Result<()> {
    for setting in SETTINGS {
        if setting.levels.contains(&Level::Dungeon)
            && heading.is_none_or(|heading| setting.split().0 == Some(heading))
        {
            let place = setting.place(Scope::Dungeon(name), &Settings::default())?;
            take_out(doc, &place, None)?;
            prune(doc, &place)?;
        }
    }
    Ok(())
}

/// Change the file, or a new one. It is saved only if that changes anything and
/// the result still makes sense.
/// Returns the settings before and after.
fn edit(
    change: impl FnOnce(&Settings, &mut DocumentMut) -> Result<()>,
) -> Result<(Settings, Settings)> {
    read_or_import()?;
    let _lock = lock()?;
    let old = read()?.unwrap_or_else(|| TEMPLATE.into());
    let settings = parse(&old)?;
    let mut doc: DocumentMut = old.parse().map_err(|e| Error::new(format!("{e}")))?;
    change(&settings, &mut doc)?;
    let new = doc.to_string();
    if new == old {
        return Ok((settings.clone(), settings));
    }
    // The file was fine, so a mistake is in what was asked for.
    let after = check(&new)?;
    write_private(&path()?, new.as_bytes())?;
    Ok((settings, after))
}

/// The line `#key = ...` below the setting's heading, without its end.
fn example(text: &str, setting: &Setting) -> Option<std::ops::Range<usize>> {
    let (heading, name) = setting.split();
    let hint = format!("#{name} = ");
    let (mut inside, mut start) = (heading.is_none(), 0);
    for line in text.split_inclusive('\n') {
        if line.trim_start().starts_with('[') {
            let found = line.split('#').next().unwrap_or_default().trim();
            inside = heading.is_some_and(|heading| found == format!("[{heading}]"));
        } else if inside && line.starts_with(&hint) {
            return Some(start..start + line.trim_end().len());
        }
        start += line.len();
    }
    None
}

/// Where the comment directly above the line at `start` begins. One without a space
/// after its # is a setting that is off, not an explanation.
fn comment_above(text: &str, mut start: usize) -> usize {
    while let Some(line) = text[..start].split_inclusive('\n').next_back() {
        let comment = line.trim().strip_prefix('#');
        if !comment.is_some_and(|rest| rest.is_empty() || rest.starts_with(' ')) {
            break;
        }
        start -= line.len();
    }
    start
}

/// Turn the template's `#key = "example"` into a setting, so a new value takes its
/// place below its explanation.
fn fill_in(doc: &mut DocumentMut, setting: &Setting) {
    let place: Vec<String> = setting.key.split('.').map(String::from).collect();
    if find(doc.as_table(), &place).is_some() {
        return;
    }
    let mut text = doc.to_string();
    if let Some(line) = example(&text, setting) {
        text.remove(line.start);
        if let Ok(new) = text.parse::<DocumentMut>()
            && find(new.as_table(), &place).is_some()
        {
            *doc = new;
        }
    }
}

/// An entry of the file, and whether it is inside `{ }`, where it has no line of its own.
struct Found<'a> {
    key: &'a Key,
    item: &'a Item,
    inline: bool,
}

fn find<'a>(root: &'a Table, place: &[String]) -> Option<Found<'a>> {
    let mut table: &dyn TableLike = root;
    let mut inline = false;
    let (last, above) = place.split_last()?;
    for name in above {
        let item = table.get(name)?;
        inline |= item.is_inline_table();
        table = item.as_table_like()?;
    }
    let (key, item) = table.get_key_value(last)?;
    Some(Found { key, item, inline })
}

/// What the file has at `place`; addresses as they are shown elsewhere.
fn read_at(root: &Table, place: &[String]) -> Option<Json> {
    fn plain(value: &Value) -> Option<Json> {
        Some(match value {
            Value::String(text) => json!(text.value()),
            Value::Integer(number) => json!(number.value()),
            Value::Boolean(on) => json!(on.value()),
            Value::Array(list) => list
                .iter()
                .map(|entry| entry.as_str().map(|text| json!(usual(text))))
                .collect::<Option<Vec<_>>>()?
                .into(),
            _ => return None,
        })
    }
    plain(find(root, place)?.item.as_value()?)
}

/// An address the way Dungeon writes it. Anything else stays as it is.
fn usual(text: &str) -> String {
    text.parse::<Range>()
        .map_or_else(|_| text.into(), |range| range.to_string())
}

/// Write a value, in place of its example if that is there.
fn put(doc: &mut DocumentMut, place: &[String], setting: &Setting, value: Value) -> Result<()> {
    let (key, above) = place.split_last().expect("a place has a key");
    if above
        .first()
        .is_none_or(|first| setting.split().0 == Some(first.as_str()))
    {
        fill_in(doc, setting);
    }
    let above: Vec<&str> = above.iter().map(String::as_str).collect();
    let table = section(doc, &above)?;
    match value {
        Value::Array(list) => {
            let wanted: Vec<String> = list.iter().filter_map(Value::as_str).map(usual).collect();
            set_list(table, key, &wanted)
        }
        value => {
            set(table, key, value);
            Ok(())
        }
    }
}

/// Remove a setting. With `setting`, a general one gets its example back below its
/// explanation. Any other comment directly above is about the value and goes with it.
fn take_out(doc: &mut DocumentMut, place: &[String], setting: Option<&Setting>) -> Result<()> {
    let text = doc.to_string();
    let parsed = Document::parse(text.as_str()).map_err(|e| Error::new(e.to_string()))?;
    let Some(found) = find(parsed.as_table(), place) else {
        return Ok(());
    };
    let (key, above) = place.split_last().expect("a place has a key");
    let (Some(from), Some(to), false) = (found.key.span(), found.item.span(), found.inline) else {
        let above: Vec<&str> = above.iter().map(String::as_str).collect();
        section(doc, &above)?.remove(key);
        return Ok(());
    };
    let start = line_start(&text, from.start);
    let end = line_end(&text, to.end);
    let comment = comment_above(&text, start);
    let general = setting.filter(|setting| {
        let (_, explained) = setting.example();
        // An older template explained it in other words.
        let ours = text.lines().next() == TEMPLATE.lines().next()
            || text[..start].lines().next_back() == Some(explained);
        setting.key.split('.').eq(place.iter().map(String::as_str))
            && comment < start
            && ours
            && example(&text, setting).is_none()
    });
    let new = match general {
        Some(setting) => format!(
            "{}{}\n{}",
            &text[..start],
            setting.example().0,
            &text[end..]
        ),
        // At the top it may be about the whole file.
        None if comment == 0 => format!("{}{}", &text[..start], &text[end..]),
        None => format!("{}{}", &text[..comment], &text[end..]),
    };
    *doc = new.parse().map_err(|e| Error::new(format!("{e}")))?;
    Ok(())
}

fn line_start(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |end| end + 1)
}

fn line_end(text: &str, at: usize) -> usize {
    text[at..].find('\n').map_or(text.len(), |end| at + end + 1)
}

/// Remove the headings above `place` that have nothing below them any more, except
/// those of the template, which its examples need.
fn prune(doc: &mut DocumentMut, place: &[String]) -> Result<()> {
    for depth in (1..place.len()).rev() {
        let place = &place[..depth];
        let text = doc.to_string();
        let parsed = Document::parse(text.as_str()).map_err(|e| Error::new(e.to_string()))?;
        let Some(found) = find(parsed.as_table(), place) else {
            continue;
        };
        if !found.item.as_table_like().is_some_and(|t| t.is_empty()) {
            return Ok(());
        }
        let Some(table) = found.item.as_table() else {
            take_out(doc, place, None)?;
            continue;
        };
        let Some(span) = table.span().filter(|_| !table.is_dotted()) else {
            continue;
        };
        let end = line_end(&text, span.start);
        let below = text[end..].lines();
        if depth == 1
            && below
                .take_while(|line| !line.trim_start().starts_with('['))
                .any(|line| line.starts_with('#'))
        {
            return Ok(());
        }
        let mut start = line_start(&text, span.start);
        // Someone wrote about it, so it stays.
        if comment_above(&text, start) < start {
            return Ok(());
        }
        // The empty line that sets a heading off from what is above.
        if let Some(line) = text[..start].split_inclusive('\n').next_back()
            && line.trim().is_empty()
        {
            start -= line.len();
        }
        let new = format!("{}{}", &text[..start], &text[end..]);
        *doc = new.parse().map_err(|e| Error::new(format!("{e}")))?;
    }
    Ok(())
}

/// The table at `keys`, made if missing. Works however the user wrote it:
/// `[a.b]`, `a.b.c = 1` or `a = { b = {} }`. Below a heading such as the template's
/// `[a]`, a new one is written as `b.c = 1`, like the examples there.
fn section<'a>(doc: &'a mut DocumentMut, keys: &[&str]) -> Result<&'a mut dyn TableLike> {
    if needs_heading(doc.as_table(), keys) {
        // At the end, below any last comment, which would otherwise move under it.
        let mut text = doc.to_string();
        if !text.is_empty() {
            text.push_str(if text.ends_with('\n') { "\n" } else { "\n\n" });
        }
        let name: Vec<String> = keys.iter().map(|key| Key::new(*key).to_string()).collect();
        text.push_str(&format!("[{}]\n", name.join(".")));
        *doc = text.parse().map_err(|e| Error::new(format!("{e}")))?;
    }
    let mut table: &mut dyn TableLike = doc.as_table_mut();
    for key in keys {
        if !table.contains_key(key) {
            let mut new = Table::new();
            new.set_dotted(true);
            table.insert(key, Item::Table(new));
        }
        table = table
            .get_mut(key)
            .and_then(Item::as_table_like_mut)
            .ok_or_else(|| Error::new(format!("{key} is not a section in config.toml")))?;
    }
    Ok(table)
}

/// Whether the first of `keys` that is missing has no heading above it to go below.
fn needs_heading(root: &Table, keys: &[&str]) -> bool {
    let mut table = root;
    for (i, key) in keys.iter().enumerate() {
        match table.get(key) {
            None => return i == 0 || table.is_implicit() && !table.is_dotted(),
            Some(Item::Table(below)) => table = below,
            Some(_) => return false,
        }
    }
    false
}

/// A new value with the spacing and comment of the one it replaces.
fn keep_decor(old: Option<&Item>, mut new: Value) -> Item {
    if let Some(old) = old.and_then(Item::as_value) {
        *new.decor_mut() = old.decor().clone();
    }
    Item::Value(new)
}

fn set(table: &mut dyn TableLike, key: &str, value: Value) {
    let same = |old: &Value| match (old, &value) {
        (Value::String(old), Value::String(new)) => old.value() == new.value(),
        (Value::Integer(old), Value::Integer(new)) => old.value() == new.value(),
        (Value::Boolean(old), Value::Boolean(new)) => old.value() == new.value(),
        _ => false,
    };
    // Written the way the user did, such as 4_096.
    if table.get(key).and_then(Item::as_value).is_some_and(same) {
        return;
    }
    let item = keep_decor(table.get(key), value);
    match table.get_mut(key) {
        // Replacing the value keeps the comment above its key.
        Some(old) => *old = item,
        None => {
            table.insert(key, item);
        }
    }
}

/// Add and remove entries one by one, so comments beside the others stay.
fn set_list(table: &mut dyn TableLike, key: &str, wanted: &[String]) -> Result<()> {
    if !table.contains_key(key) {
        set(table, key, Array::new().into());
    }
    let list = table
        .get_mut(key)
        .and_then(Item::as_array_mut)
        .ok_or_else(|| Error::new(format!("{key} is not a list in config.toml")))?;
    let entry = |value: &Value| value.as_str().map(usual);
    let mut i = 0;
    while let Some(value) = list.get(i) {
        if entry(value).is_some_and(|text| wanted.contains(&text)) {
            i += 1;
        } else {
            remove_entry(list, i);
        }
    }
    for new in wanted {
        if !list.iter().any(|value| entry(value).as_ref() == Some(new)) {
            add_entry(list, new);
        }
    }
    Ok(())
}

/// What stands before entry `i`, or before the closing bracket. Up to the line's
/// end it belongs to the entry before: `"10.0.0.1", # printer`.
fn before(list: &Array, i: usize) -> (String, String) {
    let text = match list.get(i) {
        Some(value) => value.decor().prefix().and_then(|p| p.as_str()),
        None => list.trailing().as_str(),
    };
    let text = text.unwrap_or_default();
    let (line, rest) = text.split_at(text.find('\n').unwrap_or(text.len()));
    (line.into(), rest.into())
}

fn remove_entry(list: &mut Array, i: usize) {
    let (line, _) = before(list, i);
    let (_, rest) = before(list, i + 1);
    list.remove(i);
    match list.get_mut(i) {
        Some(next) => next.decor_mut().set_prefix(line + &rest),
        None => list.set_trailing(line.trim_end().to_string() + &rest),
    }
}

fn add_entry(list: &mut Array, text: &str) {
    let (line, rest) = before(list, list.len());
    if rest.is_empty() {
        list.push(text);
        return;
    }
    // One entry on each line.
    let mut value = Value::from(text);
    value.decor_mut().set_prefix(line + "\n  ");
    list.push_formatted(value);
    list.set_trailing(rest);
    list.set_trailing_comma(true);
}

/// `defaults.json` of Dungeon 0.4.0, turned into `config.toml` once.
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct OldDefaults {
    image: Option<String>,
    harness: Option<Harness>,
    harnesses: Vec<Harness>,
    dungeon: Option<String>,
    projects: BTreeMap<PathBuf, OldDefaults>,
    // No longer used.
    #[serde(rename = "connect")]
    _connect: Option<serde::de::IgnoredAny>,
    #[serde(rename = "start_at_boot")]
    _start_at_boot: Option<serde::de::IgnoredAny>,
}

fn import_defaults() -> Result<Option<String>> {
    let old = root()?.join("defaults.json");
    let bytes = match fs::read(&old) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let failed = |e: &dyn std::fmt::Display| Error::new(format!("{}: {e}", old.display()));
    let defaults: OldDefaults = serde_json::from_slice(&bytes).map_err(|e| failed(&e))?;
    let mut doc: DocumentMut = TEMPLATE.parse().expect("the template is valid");
    let put = |table: &mut dyn TableLike, from: &OldDefaults, dungeon: &str| {
        if !from.harnesses.is_empty() {
            let agents: Array = from.harnesses.iter().map(|h| h.command()).collect();
            set(table, "agents", agents.into());
        }
        for (key, value) in [
            ("agent", from.harness.map(|h| h.command().to_string())),
            (dungeon, from.dungeon.clone()),
            ("image", from.image.clone()),
        ] {
            if let Some(value) = value {
                set(table, key, value.into());
            }
        }
    };
    for (key, used) in [
        ("agents", !defaults.harnesses.is_empty()),
        ("agent", defaults.harness.is_some()),
        ("default_dungeon", defaults.dungeon.is_some()),
        ("image", defaults.image.is_some()),
    ] {
        if used {
            fill_in(&mut doc, setting(key));
        }
    }
    put(doc.as_table_mut(), &defaults, "default_dungeon");
    for (dir, project) in &defaults.projects {
        let key = match dir.strip_prefix(user_home()) {
            Ok(rest) => format!("~/{}", rest.display()),
            Err(_) => dir.display().to_string(),
        };
        put(section(&mut doc, &["folder", &key])?, project, "dungeon");
    }
    let text = doc.to_string();
    parse(&text).map_err(|e| failed(&e))?;
    let new = path()?;
    write_private(&new, text.as_bytes())?;
    fs::rename(&old, old.with_extension("json.old"))?;
    crate::ui::note(&format!(
        "your settings moved from defaults.json to {}, which is easier to edit.",
        crate::paths::tilde(&new)
    ));
    Ok(Some(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(text: &str) -> Settings {
        parse(text).unwrap()
    }

    fn range(text: &str) -> Range {
        text.parse().unwrap()
    }

    #[test]
    fn the_template_changes_nothing_and_each_line_works_by_removing_its_mark() {
        assert_eq!(settings(TEMPLATE), Settings::default());
        assert!(Settings::default().network("x").is_open());
        let lines: Vec<&str> = TEMPLATE.lines().collect();
        let is_setting = |line: &str| {
            let rest = line.strip_prefix('#');
            rest.is_some_and(|rest| !rest.is_empty() && !rest.starts_with(' '))
        };
        let on = |chosen: &dyn Fn(usize) -> bool| {
            let line = |(i, line): (usize, &&str)| match chosen(i) && is_setting(line) {
                true => line[1..].to_string(),
                false => line.to_string(),
            };
            settings(
                &lines
                    .iter()
                    .enumerate()
                    .map(line)
                    .collect::<Vec<_>>()
                    .join("\n"),
            )
        };
        for i in (0..lines.len()).filter(|i| is_setting(lines[*i])) {
            assert_ne!(on(&|n| n == i), Settings::default(), "{}", lines[i]);
        }
        // Every setting there is has its line.
        let all = on(&|_| true);
        assert!(all.agent.is_some() && !all.agents.is_empty());
        assert!(all.git_identity == Some(false));
        assert!(all.default_dungeon.is_some() && all.image.is_some() && all.keep_running);
        let network = &all.network;
        assert!(network.localhost.is_some() && network.local_network.is_some());
        assert!(network.internet.is_some() && !network.allow.is_empty());
        assert!(!network.block.is_empty());
        let limits = &all.limits;
        assert!(limits.git_guard.is_some() && limits.no_nested_containers.is_some());
        assert!(limits.pids_limit.is_some());
        assert!(all.network("work").local_network && !all.network("other").local_network);
        assert_eq!(all.folder["~/src/api"].agent, Some(Harness::Claude));
    }

    #[test]
    fn commands_write_below_the_template_headings_and_take_only_that_back() {
        let mut doc: DocumentMut = TEMPLATE.parse().unwrap();
        let table = section(&mut doc, &["dungeon", "work", "network"]).unwrap();
        set(table, "localhost", false.into());
        let table = section(&mut doc, &["folder", "~/src/app"]).unwrap();
        set(table, "dungeon", "work".into());
        let text = doc.to_string();
        assert!(
            text.contains("\n[dungeon]\nwork.network.localhost = false\n#work.network"),
            "{text}"
        );
        assert!(
            text.contains("\n[folder]\n\"~/src/app\".dungeon = \"work\"\n#"),
            "{text}"
        );
        assert!(!settings(&text).network("work").localhost);
        section(&mut doc, &["dungeon"]).unwrap().remove("work");
        section(&mut doc, &["folder"]).unwrap().remove("~/src/app");
        assert_eq!(doc.to_string(), TEMPLATE);
    }

    #[test]
    fn a_dungeon_overrides_switches_and_adds_to_lists() {
        let s = settings(
            r#"
            network = { localhost = false, internet = false, block = ["1.0.0.0/8"] }
            limits.pids_limit = 4096
            limits.git_guard = true
            [dungeon.work.network]
            internet = true
            block = ["2.0.0.0/8"]
            [dungeon.work.limits]
            pids_limit = 0
            git_guard = false
            "#,
        );
        let work = s.network("work");
        assert!(!work.localhost && work.local_network && work.internet);
        assert_eq!(work.block, [range("1.0.0.0/8"), range("2.0.0.0/8")]);
        assert_eq!(s.limits("work"), Limits::default());
        assert!(!s.network("other").internet);
        assert_eq!(s.limits("other").pids_limit, Some(4096));
        assert!(s.limits("other").git_guard);
    }

    #[test]
    fn the_closest_folder_wins() {
        let s = settings(
            r#"
            image = "localhost/base:1"
            agent = "opencode"
            agents = ["codex"]
            [folder."/src"]
            agent = "claude"
            [folder."/src/app"]
            image = "localhost/app:1"
            agents = ["claude"]
            "#,
        );
        let app = s.at(Some(Path::new("/src/app/sub")));
        assert_eq!(app.image.as_deref(), Some("localhost/app:1"));
        assert_eq!(app.agent, Some(Harness::Opencode));
        assert_eq!(app.agents, [Harness::Claude, Harness::Codex]);
        assert_eq!(s.at(Some(Path::new("/src/x"))).agent, Some(Harness::Claude));
        assert_eq!(s.at(Some(Path::new("/srcx"))), s.at(None));
    }

    #[test]
    fn mistakes_are_refused_not_ignored() {
        for bad in [
            "[netwrok]\ninternet = false",
            "[network]\ninternt = false",
            "[network]\ninternet = \"no\"",
            "[network]\nallow = [\"example.com\"]",
            "[limits]\npids_limit = 10",
            "[dungeon.Bad_Name.network]\ninternet = false",
            "[dungeon.work]\ninternet = false",
            "[folder.\"src/app\"]\nagent = \"claude\"",
            // There from anywhere, so only the text can tell.
            "[folder.\".\"]\nagent = \"claude\"",
            "[folder.\"~other/app\"]\nagent = \"claude\"",
            "[folder.\"/src/app\"]\n[folder.\"/src/app/\"]",
            "agent = \"vim\"",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn edits_keep_comments_and_the_way_things_are_written() {
        let text = "# mine\n[dungeon.work]\nnetwork = { localhost = false } # keep\n\n\
                    [dungeon.api.network]\n# why\ninternet = false # offline\n\
                    allow = [\n  \"10.0.0.1\", # printer\n  \"10.0.0.2\",\n]\n";
        let mut doc: DocumentMut = text.parse().unwrap();
        let table = section(&mut doc, &["dungeon", "work", "network"]).unwrap();
        set(table, "internet", false.into());
        let table = section(&mut doc, &["dungeon", "api", "network"]).unwrap();
        set(table, "internet", true.into());
        set_list(table, "allow", &["10.0.0.1".into(), "10.0.0.3".into()]).unwrap();
        let text = doc.to_string();
        for part in [
            "# mine",
            "# keep",
            "# why\ninternet = true # offline",
            "# printer",
        ] {
            assert!(text.contains(part), "{part}: {text}");
        }
        let s = settings(&text);
        assert!(!s.network("work").localhost && !s.network("work").internet);
        assert_eq!(
            s.network("api").allow,
            [range("10.0.0.1"), range("10.0.0.3")]
        );
    }

    #[test]
    fn a_new_value_takes_the_place_of_its_example() {
        let mut doc: DocumentMut = TEMPLATE.parse().unwrap();
        fill_in(&mut doc, setting("agent"));
        set(doc.as_table_mut(), "agent", "claude".into());
        let text = doc.to_string();
        assert!(
            text.contains("the first time.\nagent = \"claude\"\n"),
            "{text}"
        );
        assert!(!text.contains("#agent = "), "{text}");
        assert!(text.contains("#default_dungeon = "), "{text}");

        // An example below a heading, however it is written, is not a general one.
        let text = "  [folder.\"/src\"]\n#agent = \"opencode\"\n";
        let mut doc: DocumentMut = text.parse().unwrap();
        fill_in(&mut doc, setting("agent"));
        assert_eq!(doc.to_string(), text);
    }

    /// The same as `change` does to the file, without one.
    fn written(text: &str, place: &[&str], setting: &Setting, value: Option<&[&str]>) -> String {
        let place: Vec<String> = place.iter().map(|part| part.to_string()).collect();
        let mut doc: DocumentMut = text.parse().unwrap();
        match value {
            Some(given) => {
                let given: Vec<String> = given.iter().map(|text| text.to_string()).collect();
                let value = setting.value(&given).unwrap();
                put(&mut doc, &place, setting, value).unwrap();
            }
            None => take_out(&mut doc, &place, Some(setting)).unwrap(),
        }
        prune(&mut doc, &place).unwrap();
        doc.to_string()
    }

    fn other_value(setting: &Setting) -> &'static [&'static str] {
        match setting.kind {
            Kind::Bool if setting.key == "keep_running" => &["on"],
            Kind::Bool => &["off"],
            Kind::Choice => &["codex"],
            Kind::Choices => &["codex", "opencode"],
            Kind::Number => &["128"],
            Kind::Text => &["some-name"],
            Kind::Addresses => &["10.1.0.0/16", "192.168.7.7"],
        }
    }

    #[test]
    fn setting_and_unsetting_gives_back_the_file_byte_for_byte() {
        let by_hand = "# mine\nkeep_running = true # yes\n\n[dungeon.api.network]\n# why\n\
                       internet = false\n\n# last words\n";
        for file in [
            TEMPLATE,
            "",
            "# mine\n",
            by_hand,
            "image = \"localhost/a:1\"\n",
        ] {
            for setting in SETTINGS {
                for level in setting.levels {
                    let mut place = match level {
                        Level::General => vec![],
                        Level::Dungeon => vec!["dungeon", "work"],
                        Level::Folder => vec!["folder", "~/src/app"],
                    };
                    place.extend(setting.key_at(*level).split('.'));
                    if settings(file) != Settings::default() && settings_has(file, &place) {
                        continue;
                    }
                    let on = written(file, &place, setting, Some(other_value(setting)));
                    let at: Vec<String> = place.iter().map(|part| part.to_string()).collect();
                    let doc: DocumentMut = on.parse().unwrap();
                    assert!(read_at(doc.as_table(), &at).is_some(), "{place:?}: {on}");
                    assert_ne!(settings(&on), settings(file), "{place:?}: {on}");
                    // The same once more changes nothing.
                    let again = written(&on, &place, setting, Some(other_value(setting)));
                    assert_eq!(again, on);
                    let off = written(&on, &place, setting, None);
                    assert_eq!(off, file, "{place:?}: {on}");
                }
            }
        }
    }

    fn settings_has(file: &str, place: &[&str]) -> bool {
        let place: Vec<String> = place.iter().map(|part| part.to_string()).collect();
        let doc: DocumentMut = file.parse().unwrap();
        find(doc.as_table(), &place).is_some()
    }

    #[test]
    fn every_setting_has_an_example_in_its_place_and_an_explanation() {
        let mut text = TEMPLATE.to_string();
        for setting in SETTINGS {
            let (line, explained) = setting.example();
            let below = written(
                TEMPLATE,
                &setting.key.split('.').collect::<Vec<_>>(),
                setting,
                Some(other_value(setting)),
            );
            let value = below.lines().zip(TEMPLATE.lines()).find(|(a, b)| a != b);
            let (new, old) = value.unwrap();
            assert!(
                old == line && !new.starts_with('#'),
                "{}: {new}",
                setting.key
            );
            assert_eq!(below.lines().count(), TEMPLATE.lines().count());
            assert!(setting.help().ends_with(explained.trim_start_matches("# ")));
            assert!(!setting.help().contains('#') && !setting.title.is_empty());
            text = text.replacen(&format!("{line}\n"), "", 1);
        }
        // And nothing in the template is missing from the table.
        let general = text.split("\n[dungeon]\n").next().unwrap();
        for line in general.lines().filter_map(|line| line.strip_prefix('#')) {
            assert!(line.is_empty() || line.starts_with(' '), "{line}");
        }
    }

    #[test]
    fn taking_a_setting_out_leaves_the_words_that_are_about_other_things() {
        let agent = setting("agent");
        // An older template explained it in other words.
        let old = "# Your Dungeon settings. You don't need any of them to use Dungeon.\n\n\
                   # What opens.\nagent = \"claude\"\n\n[network]\n";
        assert_eq!(
            written(old, &["agent"], agent, None),
            old.replace("agent = \"claude\"", "#agent = \"opencode\"")
        );
        // The user's own comment is about the value, one at the top about the file.
        for (text, left) in [
            (
                "image = \"a\"\n# quick\nagent = \"claude\"\n\n# b\n[limits]\n",
                "image = \"a\"\n\n# b\n[limits]\n",
            ),
            ("# my file\nagent = \"claude\"\n", "# my file\n"),
            (
                "image = \"a\"\n#keep_running = true\nagent = \"claude\"\n",
                "image = \"a\"\n#keep_running = true\n",
            ),
        ] {
            assert_eq!(written(text, &["agent"], agent, None), left);
        }
        // Inside braces there is no line to take out.
        let localhost = setting("network.localhost");
        for (text, left) in [
            (
                "network = { localhost = false, internet = false } # x\n",
                "network = { internet = false } # x\n",
            ),
            ("a_b = 1\nnetwork = { localhost = false }\n", "a_b = 1\n"),
            ("network.localhost = false\n", ""),
            (
                "[network]\nlocalhost = false\n\n# keep\n",
                "[network]\n\n# keep\n",
            ),
        ] {
            let out = written(text, &["network", "localhost"], localhost, None);
            assert_eq!(out, left, "{text}");
        }
        // The examples above a dungeon's line are not about it.
        let text = TEMPLATE.replace("#work.limits", "work.limits");
        let guard = setting("limits.git_guard");
        let out = written(
            &text,
            &["dungeon", "work", "limits", "git_guard"],
            guard,
            None,
        );
        assert_eq!(
            out,
            TEMPLATE.replace("#work.limits.git_guard = false\n", "")
        );
    }

    #[test]
    fn a_deleted_dungeon_leaves_the_examples_around_its_settings() {
        let work = "work.network.allow = [\"10.0.0.1\"]\nwork.limits.git_guard = true\n";
        let text = TEMPLATE.replace(
            "\n\n\n# What `dungeon` opens",
            &format!("\n{work}\n\n# What `dungeon` opens"),
        );
        assert_ne!(text, TEMPLATE);
        let mut doc: DocumentMut = text.parse().unwrap();
        clear(&mut doc, "work", None).unwrap();
        assert_eq!(doc.to_string(), TEMPLATE);
    }

    #[test]
    fn list_edits_leave_each_comment_with_its_own_entry() {
        let edited = |text: &str, wanted: &[&str]| {
            let mut doc: DocumentMut = text.parse().unwrap();
            let wanted: Vec<String> = wanted.iter().map(|text| text.to_string()).collect();
            set_list(doc.as_table_mut(), "a", &wanted).unwrap();
            doc.to_string()
        };
        let (one, two, three) = ("10.0.0.1", "10.0.0.2", "10.0.0.3");
        for (from, wanted, to) in [
            (
                "a = [\n  '10.0.0.1', # one\n  '10.0.0.2', # two\n]\n",
                vec![one],
                "a = [\n  '10.0.0.1', # one\n]\n",
            ),
            (
                "a = [\n  '10.0.0.1', # one\n  '10.0.0.2', # two\n]\n",
                vec![two],
                "a = [\n  '10.0.0.2', # two\n]\n",
            ),
            (
                "a = [\n  '10.0.0.1', # one\n]\n",
                vec![one, three],
                "a = [\n  '10.0.0.1', # one\n  \"10.0.0.3\",\n]\n",
            ),
            (
                "a = [\n  # one\n  '10.0.0.1',\n  # two\n  '10.0.0.2',\n]\n",
                vec![one],
                "a = [\n  # one\n  '10.0.0.1',\n]\n",
            ),
            (
                "a = [\n  # one\n  '10.0.0.1',\n  # two\n  '10.0.0.2',\n]\n",
                vec![two],
                "a = [\n  # two\n  '10.0.0.2',\n]\n",
            ),
            (
                "a = ['10.0.0.1', '10.0.0.2'] # x\n",
                vec![one],
                "a = ['10.0.0.1'] # x\n",
            ),
            (
                "a = ['10.0.0.1', '10.0.0.2'] # x\n",
                vec![two],
                "a = ['10.0.0.2'] # x\n",
            ),
            (
                "a = ['10.0.0.1'] # x\n",
                vec![one, two],
                "a = ['10.0.0.1', \"10.0.0.2\"] # x\n",
            ),
            ("a = [] # x\n", vec![one], "a = [\"10.0.0.1\"] # x\n"),
        ] {
            assert_eq!(edited(from, &wanted), to, "{from}");
        }
    }
}
