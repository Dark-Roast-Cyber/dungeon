//! `dungeon config`: show and change what is in `config.toml`, also for other programs.

use super::*;
use serde::Serialize;
use serde_json::{Value as Json, json};
use settings::{Applies, Change, Changed, Contents, Kind, Level, SETTINGS, Scope, Setting};

/// `own` is the dungeon that `-d` named.
pub(super) fn configure(change: Option<ConfigCmd>, own: Option<&str>) -> Result<i32> {
    match change {
        Some(ConfigCmd::Edit) => unreachable!("run() handles it"),
        Some(ConfigCmd::Agent { agent }) => {
            settings::set_agent(agent)?;
            ui::ok(&format!("`dungeon` now opens {}.", agent.name()));
        }
        Some(ConfigCmd::Default { name }) => {
            crate::env::validate_name(&name)?;
            if !exists(&name)? {
                return Err(Error::new(format!(
                    "there is no dungeon {name:?}. See `dungeon list`"
                )));
            }
            let value = Change::Set(vec![name.clone()]);
            settings::change(Scope::General, settings::setting("default_dungeon"), &value)?;
            ui::ok(&format!(
                "Commands now use dungeon {name:?} unless you name another with -d."
            ));
        }
        Some(ConfigCmd::Set {
            key,
            values,
            add,
            remove,
            folder,
        }) => {
            let setting = known(&key, folder.is_some())?;
            let change = if values.is_empty() {
                if !setting.kind.is_list() {
                    return Err(Error::new(format!(
                        "{key} is not a list, so --add and --remove do not work. Use `dungeon config set {key} VALUE`"
                    )));
                }
                Change::Edit { remove, add }
            } else {
                Change::Set(values)
            };
            change_setting(setting, &change, own, folder.as_deref())?;
        }
        Some(ConfigCmd::Unset { key, folder }) => {
            let setting = known(&key, folder.is_some())?;
            change_setting(setting, &Change::Unset, own, folder.as_deref())?;
        }
        Some(ConfigCmd::Boot) => return start_at_boot(),
        None => show()?,
    }
    Ok(0)
}

/// The list of settings in `dungeon config set --help`.
pub(super) fn set_help() -> String {
    let width = SETTINGS.iter().map(|s| s.key.len()).max().unwrap_or(0);
    let mut text = String::from("Settings:\n");
    for setting in SETTINGS {
        text.push_str(&format!("  {:<width$}  {}\n", setting.key, setting.title));
    }
    text.push_str(
        "\nExamples:\n\
         \x20 dungeon config set network.local_network off              for every dungeon\n\
         \x20 dungeon -d work config set network.local_network on       only for `work`\n\
         \x20 dungeon config set network.allow --add 192.168.1.50       keep the rest of the list\n\
         \x20 dungeon config set agent claude --folder ~/src/api        only in that folder\n\n\
         This only writes your settings. A running dungeon keeps its limits until `dungeon reload`.\n\
         `dungeon config edit` explains each setting.",
    );
    text
}

fn known(key: &str, folder: bool) -> Result<&'static Setting> {
    let level = if folder {
        Level::Folder
    } else {
        Level::General
    };
    if let Some(found) = SETTINGS
        .iter()
        .find(|s| s.key == key || s.key_at(level) == key)
    {
        return Ok(found);
    }
    let last = |key: &'static str| key.rsplit('.').next().unwrap_or(key);
    let mut close: Vec<&str> = SETTINGS
        .iter()
        .map(|s| s.key)
        .filter(|known| last(known) == key || known.starts_with(&format!("{key}.")))
        .collect();
    if close.is_empty() {
        close.extend(similar(key, SETTINGS.iter().map(|s| s.key)));
    }
    if close.is_empty()
        && let Some(name) = similar(key, SETTINGS.iter().map(|s| last(s.key)))
    {
        close.extend(SETTINGS.iter().map(|s| s.key).filter(|k| last(k) == name));
    }
    let meant = if close.is_empty() {
        String::new()
    } else {
        format!("Did you mean {}? ", close.join(", "))
    };
    Err(Error::new(format!(
        "there is no setting {key:?}. {meant}See them all with `dungeon config set --help`"
    )))
}

fn change_setting(
    setting: &Setting,
    change: &Change,
    dungeon: Option<&str>,
    folder: Option<&Path>,
) -> Result<()> {
    if dungeon.is_some() && folder.is_some() {
        return Err(Error::new(
            "use either -d or --folder: a folder cannot have settings for one dungeon",
        ));
    }
    let folder = match folder {
        // One that is gone can still be taken out.
        Some(path) => match crate::paths::real_folder(path) {
            Ok(real) => Some(real),
            Err(_) if only_removes(change) => Some(std::path::absolute(path)?),
            Err(e) => return Err(e),
        },
        None => None,
    };
    let scope = match (dungeon, &folder) {
        (Some(name), _) => Scope::Dungeon(name),
        (_, Some(dir)) => Scope::Folder(dir),
        _ => Scope::General,
    };
    if !setting.levels.contains(&scope.level()) {
        let (what, leave_out) = match scope {
            Scope::Dungeon(_) => ("one dungeon", "-d"),
            _ => ("one folder", "--folder"),
        };
        return Err(Error::new(format!(
            "{} cannot be set for {what}. Leave out {leave_out} to set it for everything",
            setting.key
        )));
    }
    let changed = settings::change(scope, setting, change)?;
    ui::ok(&outcome(setting, change, scope, &changed));
    when(setting, scope, &changed)
}

fn only_removes(change: &Change) -> bool {
    match change {
        Change::Set(_) => false,
        Change::Edit { add, .. } => add.is_empty(),
        Change::Unset => true,
    }
}

fn outcome(setting: &Setting, change: &Change, scope: Scope<'_>, changed: &Changed) -> String {
    let key = setting.key;
    let place = match scope {
        Scope::Dungeon(name) => format!(" for dungeon {name:?}"),
        Scope::Folder(dir) => format!(" in {}", crate::paths::tilde(dir)),
        Scope::General if setting.levels.contains(&Level::Dungeon) => " for every dungeon".into(),
        Scope::General => String::new(),
    };
    match (&changed.old, &changed.new) {
        (None, None) => format!("{key} is not set{place}."),
        (old, Some(new)) if old == &changed.new => {
            format!("{key} is already {}{place}.", plain(new))
        }
        (_, Some(new)) => format!("{key} is now {}{place}.", plain(new)),
        (Some(_), None) if matches!(scope, Scope::General) => {
            match (setting.effective)(&changed.after, "") {
                Json::Null => format!("{key} is no longer set{place}."),
                value => format!("{key} is back to its default{place}: {}.", plain(&value)),
            }
        }
        (Some(_), None) => match change {
            Change::Unset => format!("{key} follows your general settings again{place}."),
            _ => format!("{key} has nothing of its own any more{place}."),
        },
    }
}

/// A value for people.
fn plain(value: &Json) -> String {
    match value {
        Json::Bool(true) => "on".into(),
        Json::Bool(false) => "off".into(),
        Json::String(text) => text.clone(),
        Json::Array(list) if list.is_empty() => "empty".into(),
        Json::Array(list) => list.iter().map(plain).collect::<Vec<_>>().join(", "),
        other => other.to_string(),
    }
}

/// Say when a change counts, and what is left to do for it.
fn when(setting: &Setting, scope: Scope<'_>, changed: &Changed) -> Result<()> {
    if changed.old == changed.new && setting.applies != Applies::Restart {
        return Ok(());
    }
    if setting.key == "default_dungeon"
        && let Some(name) = changed.new.as_ref().and_then(Json::as_str)
        && !exists(name)?
    {
        ui::note(&format!(
            "there is no dungeon {name:?} yet. `dungeon` makes it when you open an agent."
        ));
    }
    match setting.applies {
        Applies::Now => Ok(()),
        Applies::NextOpen => {
            ui::note("this counts from the next time you run `dungeon`.");
            Ok(())
        }
        Applies::NewDungeons => {
            ui::note("only new dungeons use this. Those you have keep their image.");
            Ok(())
        }
        Applies::Restart => pending_restarts(setting, scope, changed),
    }
}

fn pending_restarts(setting: &Setting, scope: Scope<'_>, changed: &Changed) -> Result<()> {
    let mut names = crate::env::list()?;
    if let Scope::Dungeon(name) = scope {
        names.retain(|other| other == name);
        if names.is_empty() {
            ui::note(&format!(
                "there is no dungeon {name:?} yet, so this waits for it. Check the name with `dungeon list`."
            ));
        }
    }
    let general = (setting.effective)(&changed.after, "");
    let mut stopped = false;
    for name in names {
        let value = (setting.effective)(&changed.after, &name);
        if matches!(scope, Scope::General) && !setting.kind.is_list() && value != general {
            ui::note(&format!(
                "dungeon {name:?} has its own setting, which stays {}.",
                match &value {
                    Json::Null => "without a limit".into(),
                    value => plain(value),
                }
            ));
        }
        // Again after the same change, for one that still waits.
        let affected =
            changed.before == changed.after || value != (setting.effective)(&changed.before, &name);
        if !affected {
            continue;
        }
        let state = Env::load(&name).and_then(|env| {
            if let Err(e) = env.check_network() {
                ui::warn(&e.to_string());
            }
            let guest = Guest::new(&env);
            let (state, spec) = guest.state()?;
            Ok((state != State::Absent && spec != guest.spec()?).then_some(state))
        });
        match state {
            Ok(Some(State::Running)) => ui::warn(&format!(
                "Not in effect yet in dungeon {name:?}, which is running. Restart it with {}.",
                hint(&name, "reload")
            )),
            Ok(Some(_)) => stopped = true,
            Ok(None) => {}
            Err(e) => ui::warn(&format!(
                "dungeon {name:?} could not be checked: {e}\nIf it is running, restart it with {}.",
                hint(&name, "reload")
            )),
        }
    }
    if stopped {
        ui::note("a dungeon that is stopped shows you this change when you open it.");
    }
    Ok(())
}

fn missing_for_boot() -> Option<Vec<String>> {
    Engine::select(EngineChoice::Auto)
        .ok()
        .and_then(crate::boot::missing)
}

/// The settings in short.
fn show() -> Result<()> {
    let settings = Settings::load()?;
    let row = |label: &str, text: &str| ui::row(&format!("{label:<8}"), text);
    row(
        "Agent",
        &format!(
            "{} (change: `dungeon config agent NAME`)",
            settings.agent.map_or("not chosen yet", Harness::name)
        ),
    );
    row(
        "Dungeon",
        &format!(
            "{} (change: `dungeon config default NAME`)",
            fallback_name(settings.default_dungeon.as_deref())
        ),
    );
    row(
        "Closing",
        if settings.keep_running {
            "agents keep working when you close the terminal"
        } else {
            "only OpenCode keeps working when you close the terminal"
        },
    );
    // No dungeon has an empty name, so these are the general ones.
    row(
        "Network",
        &format!("dungeons can reach {}", settings.network("").describe()),
    );
    row("Limits", &settings.limits("").describe());
    row(
        "Boot",
        match missing_for_boot() {
            Some(missing) if missing.is_empty() => {
                "dungeons you leave running start again after a reboot"
            }
            Some(_) => "dungeons stay stopped after a reboot (change: `dungeon config boot`)",
            None => "decided by the container engine",
        },
    );
    row(
        "File",
        &format!(
            "{} (change anything: `dungeon config edit` or `dungeon config set`)",
            crate::paths::tilde(&settings::path()?)
        ),
    );
    let dungeons = crate::env::list()?;
    let differ: Vec<&str> = settings.dungeon.keys().map(String::as_str).collect();
    if !differ.is_empty() {
        println!("Dungeons with settings of their own: {}", differ.join(", "));
    }
    for name in differ.iter().filter(|n| !dungeons.iter().any(|d| d == *n)) {
        ui::warn(&format!(
            "there is no dungeon {name:?} yet, so its settings do nothing. Check the name with `dungeon list`."
        ));
    }
    Ok(())
}

/// `config --json`, described in docs/architecture.md.
#[derive(Serialize)]
struct Shown {
    format: u32,
    file: String,
    error: Option<String>,
    settings: Vec<General>,
    dungeons: Vec<Dungeon>,
    folders: Vec<Folder>,
    boot: Boot,
}

#[derive(Serialize)]
struct General {
    key: &'static str,
    #[serde(rename = "type")]
    kind: Kind,
    choices: Option<Vec<&'static str>>,
    scopes: &'static [Level],
    default: Json,
    value: Option<Json>,
    effective: Json,
    applies: Applies,
    title: &'static str,
    help: String,
}

#[derive(Serialize)]
struct Dungeon {
    name: String,
    exists: bool,
    settings: Vec<OfDungeon>,
}

#[derive(Serialize)]
struct OfDungeon {
    key: &'static str,
    general: Option<Json>,
    own: Option<Json>,
    effective: Json,
}

#[derive(Serialize)]
struct Folder {
    key: String,
    path: String,
    own: std::collections::BTreeMap<&'static str, Option<Json>>,
}

#[derive(Serialize)]
struct Boot {
    on: Option<bool>,
    commands: Vec<String>,
}

/// Also for a file with a mistake: a program that shows settings has to say so.
pub(super) fn config_json() -> Result<i32> {
    let (contents, mut error) = match Contents::load() {
        Ok(contents) => (Some(contents), None),
        Err(e) => (None, Some(e.to_string())),
    };
    let existing = crate::env::list().unwrap_or_else(|e| {
        error.get_or_insert(e.to_string());
        vec![]
    });
    let contents = contents.as_ref();
    let value =
        |scope: Scope<'_>, setting: &Setting| contents.and_then(|c| c.value(scope, setting));
    let effective =
        |setting: &Setting, name: &str| contents.map(|c| (setting.effective)(&c.settings, name));
    let settings = SETTINGS.iter().map(|setting| General {
        key: setting.key,
        kind: setting.kind,
        choices: setting.kind.choices(),
        scopes: setting.levels,
        default: (setting.effective)(&Settings::default(), ""),
        value: value(Scope::General, setting),
        effective: match (setting.key, contents) {
            ("default_dungeon", Some(c)) => {
                json!(fallback_name(c.settings.default_dungeon.as_deref()))
            }
            _ => effective(setting, "").unwrap_or_default(),
        },
        applies: setting.applies,
        title: setting.title,
        help: setting.help(),
    });
    let mut names = existing.clone();
    names.extend(
        contents
            .iter()
            .flat_map(|c| c.settings.dungeon.keys().cloned()),
    );
    names.sort();
    names.dedup();
    let dungeons = names.into_iter().map(|name| Dungeon {
        exists: existing.contains(&name),
        settings: SETTINGS
            .iter()
            .filter(|setting| setting.levels.contains(&Level::Dungeon))
            .map(|setting| OfDungeon {
                key: setting.key,
                general: value(Scope::General, setting),
                own: value(Scope::Dungeon(&name), setting),
                effective: effective(setting, &name).unwrap_or_default(),
            })
            .collect(),
        name,
    });
    let folders = contents.map(Contents::folders).unwrap_or_default();
    let folders = folders.into_iter().map(|folder| Folder {
        own: SETTINGS
            .iter()
            .filter(|setting| setting.levels.contains(&Level::Folder))
            .map(|setting| {
                (
                    setting.key_at(Level::Folder),
                    value(Scope::Folder(&folder.path), setting),
                )
            })
            .collect(),
        path: folder.path.display().to_string(),
        key: folder.key,
    });
    let missing = missing_for_boot();
    let shown = Shown {
        format: 1,
        file: settings::path()?.display().to_string(),
        error,
        settings: settings.collect(),
        dungeons: dungeons.collect(),
        folders: folders.collect(),
        boot: Boot {
            on: missing.as_ref().map(Vec::is_empty),
            commands: missing.unwrap_or_default(),
        },
    };
    println!("{}", serde_json::to_string(&shown)?);
    Ok(0)
}
