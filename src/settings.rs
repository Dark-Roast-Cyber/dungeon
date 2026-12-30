//! `config.toml`: the one file people edit by hand. It holds their defaults and
//! the limits of every dungeon. Commands edit it in place and keep comments.
//! What Dungeon records for itself is in each dungeon's `config.json` (`env.rs`).

use crate::env::{Harness, validate_image, validate_name};
use crate::network::{MAX_ENTRIES, Network, Range};
use crate::paths::{private_dir, root, user_home, write_private};
use crate::{Error, Result};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind::NotFound;
use std::path::{Path, PathBuf};
use toml_edit::{Array, DocumentMut, Item, Table, TableLike, Value};

/// A new file: every setting explained and commented out, so that removing one `#`
/// is all it takes. Headings stay, or that line would end up under another one.
const TEMPLATE: &str = include_str!("config.toml");

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(crate) struct Settings {
    /// What `dungeon` opens.
    pub(crate) agent: Option<Harness>,
    /// Installed besides it.
    pub(crate) agents: Vec<Harness>,
    /// Whether `dungeon` opens Claude Code and Codex so that they outlive the terminal.
    pub(crate) keep_running: bool,
    /// For new dungeons; an existing one keeps its image.
    pub(crate) image: Option<String>,
    /// The dungeon used without `-d` or `DUNGEON_ENV`.
    pub(crate) default_dungeon: Option<String>,
    pub(crate) network: NetworkChoice,
    pub(crate) limits: LimitsChoice,
    pub(crate) tasks: Tasks,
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

/// What `dungeon task` may do. Those who run it can ask for less, never more.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(crate) struct Tasks {
    pub(crate) enabled: bool,
    /// Absent: any folder that could be shared.
    folders: Option<Vec<String>>,
    pub(crate) offline: bool,
    /// The longest one command may run.
    minutes: Option<u32>,
    pub(crate) memory_mb: Option<u32>,
    /// Until an unused task is deleted.
    keep_days: Option<u32>,
}

impl Tasks {
    pub(crate) fn minutes(&self) -> u32 {
        self.minutes.unwrap_or(8 * 60)
    }

    pub(crate) fn keep_days(&self) -> u32 {
        self.keep_days.unwrap_or(7)
    }

    pub(crate) fn allows(&self, folder: &Path) -> bool {
        self.folders
            .as_ref()
            .is_none_or(|all| all.iter().any(|key| folder.starts_with(real(key))))
    }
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
    let named = |e: &dyn std::fmt::Display| -> Error {
        let path = path().unwrap_or_default();
        Error::new(format!(
            "{} has a mistake. Correct it with `dungeon config edit`\n{e}",
            crate::paths::tilde(&path)
        ))
    };
    let settings: Settings = toml_edit::de::from_str(text).map_err(|e| named(&e))?;
    settings.validate().map_err(|e| named(&e))?;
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
        // `timeout 0` would mean no limit at all, and 0 megabytes none either.
        if self.tasks.minutes == Some(0) || self.tasks.memory_mb == Some(0) {
            return Err(Error::new(
                "minutes and memory_mb for tasks must be at least 1",
            ));
        }
        for key in self.tasks.folders.iter().flatten() {
            absolute(key).ok_or_else(|| {
                Error::new(format!("folder {key:?} for tasks must start with / or ~/"))
            })?;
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

    /// What applies in `dir`: its closest `folder` entry over the general settings.
    pub(crate) fn at(&self, dir: Option<&Path>) -> Folder {
        let mut found = Folder {
            dungeon: self.default_dungeon.clone(),
            agent: self.agent,
            agents: self.agents.clone(),
            image: self.image.clone(),
        };
        let closest = dir.and_then(|dir| {
            self.folder
                .iter()
                .map(|(key, folder)| (real(key), folder))
                // Of two that lead to one folder, the first, as when saving.
                .rev()
                .filter(|(path, _)| dir.starts_with(path))
                .max_by_key(|(path, _)| path.components().count())
        });
        if let Some((_, folder)) = closest {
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
    edit(|_, doc| {
        fill_in(doc, "agent");
        set(doc.as_table_mut(), "agent", Some(agent.command().into()))
    })
}

pub(crate) fn set_default_dungeon(name: &str) -> Result<()> {
    edit(|_, doc| {
        fill_in(doc, "default_dungeon");
        set(doc.as_table_mut(), "default_dungeon", Some(name.into()))
    })
}

/// Make `name` the dungeon for `dir`, under the key that already means it.
pub(crate) fn set_folder_dungeon(dir: &Path, name: &str) -> Result<()> {
    edit(|settings, doc| {
        let known = settings.folder.keys().find(|key| real(key) == dir);
        let key = match (known, dir.strip_prefix(user_home())) {
            (Some(key), _) => key.clone(),
            (None, Ok(rest)) => format!("~/{}", rest.display()),
            (None, Err(_)) => dir.display().to_string(),
        };
        let table = section(doc, &["folder", &key])?;
        set(table, "dungeon", Some(name.into()))
    })
}

/// Change what one dungeon does differently on the network. `change` gets the
/// settings as they are now and may refuse.
pub(crate) fn set_network(
    name: &str,
    change: impl FnOnce(&Settings) -> Result<NetworkChoice>,
) -> Result<()> {
    edit(|settings, doc| {
        let own = settings.dungeon.get(name).map(|own| own.network.clone());
        let choice = change(settings)?;
        if choice == own.unwrap_or_default() {
            return Ok(());
        }
        let table = section(doc, &["dungeon", name, "network"])?;
        for (key, value) in [
            ("localhost", choice.localhost),
            ("local_network", choice.local_network),
            ("internet", choice.internet),
        ] {
            set(table, key, value.map(Value::from))?;
        }
        set_list(table, "allow", &choice.allow)?;
        set_list(table, "block", &choice.block)?;
        if choice == NetworkChoice::default() {
            section(doc, &["dungeon", name])?.remove("network");
        }
        prune(doc, name);
        Ok(())
    })
}

/// Add limits for one dungeon; those not given stay as they are.
pub(crate) fn add_limits(name: &str, choice: &LimitsChoice) -> Result<()> {
    if *choice == LimitsChoice::default() {
        return Ok(());
    }
    edit(|_, doc| {
        let table = section(doc, &["dungeon", name, "limits"])?;
        let pids = choice.pids_limit.map(|n| Value::from(i64::from(n)));
        for (key, value) in [
            ("git_guard", choice.git_guard.map(Value::from)),
            (
                "no_nested_containers",
                choice.no_nested_containers.map(Value::from),
            ),
            ("pids_limit", pids),
        ] {
            if value.is_some() {
                set(table, key, value)?;
            }
        }
        Ok(())
    })
}

/// Drop everything about a deleted dungeon, so plain `dungeon` does not make it
/// again. True when something changed.
pub(crate) fn forget(name: &str) -> Result<bool> {
    let mut found = false;
    edit(|settings, doc| {
        let named = |dungeon: &Option<String>| dungeon.as_deref() == Some(name);
        if named(&settings.default_dungeon) {
            doc.remove("default_dungeon");
            found = true;
        }
        if settings.dungeon.contains_key(name) {
            section(doc, &["dungeon"])?.remove(name);
            found = true;
        }
        for (key, _) in settings.folder.iter().filter(|(_, f)| named(&f.dungeon)) {
            section(doc, &["folder", key])?.remove("dungeon");
            remove_if_empty(section(doc, &["folder"])?, key);
            found = true;
        }
        Ok(())
    })?;
    Ok(found)
}

/// Change the file, or a new one. It is saved only if that changes anything and
/// the result still makes sense.
fn edit(change: impl FnOnce(&Settings, &mut DocumentMut) -> Result<()>) -> Result<()> {
    read_or_import()?;
    let _lock = lock()?;
    let old = read()?.unwrap_or_else(|| TEMPLATE.into());
    let settings = parse(&old)?;
    let mut doc: DocumentMut = old.parse().map_err(|e| Error::new(format!("{e}")))?;
    change(&settings, &mut doc)?;
    let new = doc.to_string();
    if new == old {
        return Ok(());
    }
    parse(&new)?;
    write_private(&path()?, new.as_bytes())
}

/// Turn the template's `#key = "example"` into a setting, so a new value takes its
/// place below its explanation.
fn fill_in(doc: &mut DocumentMut, key: &str) {
    if doc.contains_key(key) {
        return;
    }
    let text = doc.to_string();
    let hint = format!("#{key} = ");
    let top = text
        .lines()
        .take_while(|line| !line.trim_start().starts_with('['));
    if let Some(line) = top.into_iter().find(|line| line.starts_with(&hint))
        && let Ok(new) = text.replacen(line, &line[1..], 1).parse::<DocumentMut>()
        && new.contains_key(key)
    {
        *doc = new;
    }
}

/// The table at `keys`, made if missing. Works however the user wrote it:
/// `[a.b]`, `a.b.c = 1` or `a = { b = {} }`. Below a heading such as the template's
/// `[a]`, a new one is written as `b.c = 1`, like the examples there.
fn section<'a>(doc: &'a mut DocumentMut, keys: &[&str]) -> Result<&'a mut dyn TableLike> {
    let mut table: &mut dyn TableLike = doc.as_table_mut();
    let mut below_heading = false;
    for (i, key) in keys.iter().enumerate() {
        if !table.contains_key(key) {
            let mut new = Table::new();
            new.set_dotted(below_heading);
            // Only the last one gets a heading of its own.
            new.set_implicit(!below_heading && i + 1 < keys.len());
            table.insert(key, Item::Table(new));
        }
        let item = table.get_mut(key);
        below_heading = item
            .as_ref()
            .and_then(|item| item.as_table())
            .is_some_and(|table| !table.is_implicit() || table.is_dotted());
        table = item
            .and_then(Item::as_table_like_mut)
            .ok_or_else(|| Error::new(format!("{key} is not a section in config.toml")))?;
    }
    Ok(table)
}

fn remove_if_empty(table: &mut dyn TableLike, key: &str) {
    let empty = |item: &Item| item.as_table_like().is_some_and(|t| t.is_empty());
    if table.get(key).is_some_and(empty) {
        table.remove(key);
    }
}

fn prune(doc: &mut DocumentMut, name: &str) {
    if let Some(dungeons) = doc.get_mut("dungeon").and_then(Item::as_table_like_mut) {
        if let Some(own) = dungeons.get_mut(name).and_then(Item::as_table_like_mut) {
            remove_if_empty(own, "network");
        }
        remove_if_empty(dungeons, name);
    }
}

/// A new value with the spacing and comment of the one it replaces.
fn keep_decor(old: Option<&Item>, mut new: Value) -> Item {
    if let Some(old) = old.and_then(Item::as_value) {
        *new.decor_mut() = old.decor().clone();
    }
    Item::Value(new)
}

fn set(table: &mut dyn TableLike, key: &str, value: Option<Value>) -> Result<()> {
    match value {
        Some(value) => {
            let item = keep_decor(table.get(key), value);
            match table.get_mut(key) {
                // Replacing the value keeps the comment above its key.
                Some(old) => *old = item,
                None => {
                    table.insert(key, item);
                }
            }
        }
        None => {
            table.remove(key);
        }
    }
    Ok(())
}

/// Add and remove entries one by one, so comments beside the others stay.
fn set_list(table: &mut dyn TableLike, key: &str, wanted: &[Range]) -> Result<()> {
    let empty = |item: &Item| item.as_array().is_some_and(|list| list.is_empty());
    if wanted.is_empty() {
        // One written as `[]` may have a comment that says why.
        if !table.get(key).is_some_and(empty) {
            table.remove(key);
        }
        return Ok(());
    }
    if !table.contains_key(key) {
        set(table, key, Some(Array::new().into()))?;
    }
    let list = table
        .get_mut(key)
        .and_then(Item::as_array_mut)
        .ok_or_else(|| Error::new(format!("{key} is not a list in config.toml")))?;
    let range = |value: &Value| value.as_str().and_then(|text| text.parse::<Range>().ok());
    let mut i = 0;
    while let Some(value) = list.get(i) {
        if range(value).is_some_and(|r| wanted.contains(&r)) {
            i += 1;
        } else {
            remove_entry(list, i);
        }
    }
    for new in wanted {
        if !list.iter().any(|value| range(value) == Some(*new)) {
            add_entry(list, &new.to_string());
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
    let put = |table: &mut dyn TableLike, from: &OldDefaults, dungeon: &str| -> Result<()> {
        if !from.harnesses.is_empty() {
            let agents: Array = from.harnesses.iter().map(|h| h.command()).collect();
            set(table, "agents", Some(agents.into()))?;
        }
        for (key, value) in [
            ("agent", from.harness.map(|h| h.command().to_string())),
            (dungeon, from.dungeon.clone()),
            ("image", from.image.clone()),
        ] {
            if let Some(value) = value {
                set(table, key, Some(value.into()))?;
            }
        }
        Ok(())
    };
    for (key, used) in [
        ("agents", !defaults.harnesses.is_empty()),
        ("agent", defaults.harness.is_some()),
        ("default_dungeon", defaults.dungeon.is_some()),
        ("image", defaults.image.is_some()),
    ] {
        if used {
            fill_in(&mut doc, key);
        }
    }
    put(doc.as_table_mut(), &defaults, "default_dungeon")?;
    for (dir, project) in &defaults.projects {
        let key = match dir.strip_prefix(user_home()) {
            Ok(rest) => format!("~/{}", rest.display()),
            Err(_) => dir.display().to_string(),
        };
        put(section(&mut doc, &["folder", &key])?, project, "dungeon")?;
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
        assert!(all.default_dungeon.is_some() && all.image.is_some() && all.keep_running);
        let network = &all.network;
        assert!(network.localhost.is_some() && network.local_network.is_some());
        assert!(network.internet.is_some() && !network.allow.is_empty());
        assert!(!network.block.is_empty());
        let limits = &all.limits;
        assert!(limits.git_guard.is_some() && limits.no_nested_containers.is_some());
        assert!(limits.pids_limit.is_some());
        let tasks = &all.tasks;
        assert!(tasks.enabled && tasks.offline && tasks.folders.is_some());
        assert!(tasks.minutes.is_some() && tasks.memory_mb.is_some());
        assert!(tasks.keep_days.is_some());
        assert!(all.network("work").local_network && !all.network("other").local_network);
        assert_eq!(all.folder["~/src/api"].agent, Some(Harness::Claude));
    }

    #[test]
    fn commands_write_below_the_template_headings_and_take_only_that_back() {
        let mut doc: DocumentMut = TEMPLATE.parse().unwrap();
        let table = section(&mut doc, &["dungeon", "work", "network"]).unwrap();
        set(table, "localhost", Some(false.into())).unwrap();
        let table = section(&mut doc, &["folder", "~/src/app"]).unwrap();
        set(table, "dungeon", Some("work".into())).unwrap();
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
    fn tasks_copy_only_from_folders_they_are_allowed() {
        let tasks = |text: &str| settings(text).tasks;
        let some = tasks("[tasks]\nfolders = [\"/src/work\"]");
        assert!(some.allows(Path::new("/src/work/app")));
        assert!(!some.allows(Path::new("/src/workshop")));
        assert!(!tasks("[tasks]\nfolders = []").allows(Path::new("/src")));
        assert!(tasks("").allows(Path::new("/src")) && !tasks("").enabled);
    }

    #[test]
    fn mistakes_are_refused_not_ignored() {
        for bad in [
            "[netwrok]\ninternet = false",
            "[network]\ninternt = false",
            "[network]\ninternet = \"no\"",
            "[network]\nallow = [\"example.com\"]",
            "[limits]\npids_limit = 10",
            "[tasks]\nminutes = 0",
            "[tasks]\nmemory_mb = 0",
            "[tasks]\nnetwork = true",
            "[tasks]\nfolders = [\"src\"]",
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
        set(table, "internet", Some(false.into())).unwrap();
        let table = section(&mut doc, &["dungeon", "api", "network"]).unwrap();
        set(table, "internet", Some(true.into())).unwrap();
        set_list(table, "allow", &[range("10.0.0.1"), range("10.0.0.3")]).unwrap();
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
        fill_in(&mut doc, "agent");
        set(doc.as_table_mut(), "agent", Some("claude".into())).unwrap();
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
        fill_in(&mut doc, "agent");
        assert_eq!(doc.to_string(), text);
    }

    #[test]
    fn list_edits_leave_each_comment_with_its_own_entry() {
        let edited = |text: &str, wanted: &[&str]| {
            let mut doc: DocumentMut = text.parse().unwrap();
            let wanted: Vec<Range> = wanted.iter().map(|text| range(text)).collect();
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
