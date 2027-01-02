//! Settings, for every dungeon or for one. The rows come from `dungeon config --json`, so a
//! new setting of a known type appears by itself.
//!
//! | To change | Look in |
//! | --- | --- |
//! | What the screen has besides the settings: the top, start at boot, folders, the file | here |
//! | How a change is saved, and which value shows meanwhile | `state.rs` |
//! | A setting's row, and the control for its type | `control.rs` |
//! | Lists of addresses | `list.rs` |

mod control;
mod list;
pub mod state;

use rune::{El, ScrollSpec, Tx, col, el, row, text};
use rune_kit::{Callout, Kit, ScrollBar, Select, SelectAppearance, SelectOption, SelectState};

use self::state::{Boot, Folder, General, NewFolder, Of, Place, Shown, plain};
pub use self::state::{State, load};
use crate::app::App;
use crate::cli::Problem;
use crate::dungeon;
use crate::job::{self, GENERAL, Task};
use crate::look::{EDGE, GAP, HAIR, INSET, NEAR, READABLE, TIGHT};
use crate::screens::{Screen, computers, dungeons};
use crate::ui::{self, Look};

pub const TITLE: &str = "Settings";
/// In the list at the top. No dungeon has an empty name.
const EVERY: &str = "";
/// Before a folder in that list. No dungeon has a colon in its name.
const FOLDER: &str = "folder:";

/// Show what is set for one dungeon.
pub fn open_for(app: &mut App, name: &str) {
    state::choose(app, Of::Dungeon(name.into()));
    app.open(Screen::Settings);
}

pub fn view(app: &App, k: &Kit, layer: &mut Vec<El>) -> El {
    if app.cli.is_none() {
        return computers::welcome(app, k);
    }
    let state = &app.settings;
    let Some(shown) = &state.shown else {
        return match &state.trouble {
            Some(problem) => trouble(app, k, problem),
            None => ui::loading(k, "Reading your settings"),
        };
    };
    let mut parts = vec![scope(app, k, shown, layer)];
    if let Some(problem) = &state.trouble {
        let (_, about) = computers::explain(problem);
        let about = format!("{about}\nWhat you see here may be out of date.");
        let title = "Your settings could not be read again";
        parts.push(ui::banner(k, title, &about, [again(k)]).key("unreadable"));
    }
    if let Some(error) = &shown.error {
        parts.push(mistake(k, shown, error));
    }
    if !state.is_gone() {
        parts.extend(groups(app, k, shown, layer));
    }
    if state.of == Of::Every {
        parts.push(folders(app, k, shown));
        parts.push(terminal(app, k, shown));
    }
    let key = match &state.of {
        Of::Every => "settings".into(),
        Of::Dungeon(name) => format!("settings-of-{name}"),
        Of::Folder(path) => format!("settings-in-{path}"),
    };
    let page = col().w_full().grow(1.0).min_h(0.0);
    page.child(ui::page(k, &key, parts))
        .children(restarts(app, k))
}

fn again(k: &Kit) -> El {
    let again = ui::button("Try again", Look::Plain);
    let again = again.on_press(|app: &mut App, _: &mut Tx| app.try_again());
    again.build(k).key("try-again")
}

fn trouble(app: &App, k: &Kit, problem: &Problem) -> El {
    match problem {
        Problem::Said(text) => {
            let title = "Your settings cannot be shown";
            ui::empty(k, title, &ui::clean(text), [again(k)]).role("alert")
        }
        other => computers::trouble(app, k, other),
    }
}

/// Whose settings these are.
fn scope(app: &App, k: &Kit, shown: &Shown, layer: &mut Vec<El>) -> El {
    let state = &app.settings;
    let (current, about) = match &state.of {
        Of::Every => (EVERY.to_owned(), ""),
        Of::Dungeon(name) => {
            let mut dungeons = shown.dungeons.iter();
            let exists = dungeons.any(|dungeon| dungeon.name == *name && dungeon.exists);
            let about = match exists {
                _ if state.is_gone() => {
                    "This dungeon is gone. Choose whose settings you want to see."
                }
                true => "What is not set here is as for every dungeon.",
                false => "There is no dungeon with this name yet. These settings wait for it.",
            };
            (name.clone(), about)
        }
        Of::Folder(path) => {
            let about = "Also for the folders inside it. What is not set here is as for every \
                         dungeon.";
            (format!("{FOLDER}{path}"), about)
        }
    };
    let every = SelectOption::new(EVERY, "Every dungeon");
    let dungeons = shown.dungeons.iter().map(|dungeon| {
        let option = SelectOption::new(dungeon.name.clone(), ui::line(&dungeon.name));
        match dungeon.exists {
            true => option,
            false => option.detail("Not created yet"),
        }
    });
    let gone = state.is_gone().then(|| {
        let option = SelectOption::new(current.clone(), ui::line(&current));
        option.detail("Gone")
    });
    let mut paths: Vec<&str> = (shown.folders.iter().take(ui::MOST))
        .map(|folder| folder.path.as_str())
        .collect();
    if let Of::Folder(path) = &state.of
        && !paths.contains(&path.as_str())
    {
        paths.push(path);
    }
    let folders = paths.into_iter().map(|path| {
        let id = format!("{FOLDER}{path}");
        // What was typed below the home on another computer: see `App::typed_folder`.
        let path = match path.strip_prefix("./") {
            Some(below) => format!("~/{below}"),
            None => app.tilde(path.as_ref()),
        };
        SelectOption::new(id, ui::line(&path))
    });
    let options = [every].into_iter().chain(gone).chain(dungeons);
    let closed = SelectState::default();
    let select = Select::options("settings-for", options.chain(folders))
        .label("Settings for")
        .current(Some(current.as_str()))
        .appearance(SelectAppearance::Field)
        .fill()
        .open_state(
            state.menus.get(EVERY).unwrap_or(&closed),
            |app: &mut App| app.settings.menus.entry(EVERY.into()).or_default(),
        )
        .on_choose(|app: &mut App, chosen: &str, _: &mut Tx| {
            let of = match chosen.strip_prefix(FOLDER) {
                Some(path) => Of::Folder(path.into()),
                None if chosen == EVERY => Of::Every,
                None => Of::Dungeon(chosen.into()),
            };
            state::choose(app, of);
        })
        .build(k, layer);
    let label = text("Settings for").font(k.ty.ui_medium);
    let line = row().w_full().gap(GAP).center_y();
    let line = line
        .child(label.color(k.c.text_base))
        .child(row().w(220.0).child(select));
    let scope = col().w_full().gap(NEAR).child(line);
    let about = (!about.is_empty()).then(|| ui::note(k, about));
    scope.children(about).key("scope")
}

/// The sections, in this order. One that this app does not know comes last.
const GROUPS: [&str; 5] = ["folder", "agents", "dungeons", "network", "limits"];

/// In which section a setting is.
fn group<'a>(of: &Of, key: &'a str) -> &'a str {
    match key {
        _ if matches!(of, Of::Folder(_)) => "folder",
        "agent" | "agents" | "keep_running" | "git_identity" => "agents",
        state::USUAL | "image" => "dungeons",
        other => other.split_once('.').map_or("", |(group, _)| group),
    }
}

/// The settings below their headings.
fn groups(app: &App, k: &Kit, shown: &Shown, layer: &mut Vec<El>) -> Vec<El> {
    let state = &app.settings;
    let mut groups: Vec<(&str, Vec<El>, Vec<Place>)> =
        GROUPS.map(|name| (name, Vec::new(), Vec::new())).into();
    for setting in state.settings() {
        let name = group(&state.of, &setting.key);
        let at = groups.iter().position(|(other, ..)| *other == name);
        let at = at.unwrap_or_else(|| {
            groups.push((name, Vec::new(), Vec::new()));
            groups.len() - 1
        });
        let Some(row) = control::view(app, k, setting, layer) else {
            continue;
        };
        let (_, rows, own) = &mut groups[at];
        rows.push(row.key(format!("setting-{}", setting.key)));
        let place = Place::new(app, state.of.clone(), &setting.key);
        own.extend(place.filter(|place| state.own(place).is_some()));
    }
    let is_every = state.of == Of::Every;
    let groups = groups.into_iter().map(|(name, mut rows, own)| {
        let starts = is_every && name == "dungeons";
        if starts {
            rows.push(boot(app, k, &shown.boot, shown.broken).key("boot"));
        }
        if rows.is_empty() {
            return None;
        }
        let (title, about) = match name {
            "" => ("More".into(), ""),
            "folder" => ("What opens here".into(), ""),
            "agents" => ("Agents".into(), ""),
            "dungeons" => ("Dungeons".into(), ""),
            "network" => (reach(&state.of), "Turning something off needs Podman"),
            "limits" => ("Protection".into(), ""),
            other => (ui::sentence(&ui::line(other)), ""),
        };
        let beside = match own.len() {
            2.. if !is_every => reset_all(k, name, &title, own, shown.broken),
            _ => ui::note(k, about),
        };
        let section = ui::section_with(k, &title, beside, rows);
        let panel =
            (starts && state.general == Some(General::Boot)).then(|| job::panel(app, k, GENERAL));
        let section = col().w_full().gap(NEAR).child(section);
        Some(
            section
                .children(panel.flatten())
                .key(format!("group-{name}")),
        )
    });
    groups.flatten().collect()
}

fn reach(of: &Of) -> String {
    match of {
        Of::Dungeon(name) => format!("What {} can reach", ui::line(name)),
        _ => "What dungeons can reach".into(),
    }
}

/// As `network --reset` does for what one dungeon can reach, but without a restart at once.
fn reset_all(k: &Kit, group: &str, title: &str, own: Vec<Place>, off: bool) -> El {
    let reset = ui::quiet(k, "Reset all", off, move |app: &mut App, _: &mut Tx| {
        state::unset_all(app, &own);
    });
    let about = "As for every dungeon";
    let reset = reset.label(format!("Reset all in {title}. {about}"));
    reset.help(about).key(format!("unset-all-{group}"))
}

fn edit_button(k: &Kit, label: &str, look: Look) -> El {
    let edit = ui::button(label, look);
    let edit = edit.on_press(|app: &mut App, _: &mut Tx| {
        app.terminal(&["config".into(), "edit".into()], None);
    });
    edit.build(k)
}

/// The file cannot be read, or not all of it.
fn mistake(k: &Kit, shown: &Shown, error: &str) -> El {
    if !shown.broken {
        let title = "Not everything could be read";
        return ui::banner(k, title, error, [again(k)]).key("mistake");
    }
    // Dungeon points at the place below its line.
    let error = text(ui::clean(error.trim()))
        .font(k.ty.mono)
        .color(k.c.text_base);
    let error = error.wrap_anywhere().selectable(true).w_full();
    Callout::danger()
        .title("Your settings file has a mistake")
        .description("You cannot change anything here until it is corrected.")
        .role("alert")
        .child(error)
        .action(edit_button(k, "Correct it", Look::Main).key("correct"))
        .action(again(k))
        .build(k)
        .key("mistake")
}

/// Dungeon says what it runs for this, and asks.
fn boot(app: &App, k: &Kit, boot: &Boot, off: bool) -> El {
    let title = "Start after a reboot";
    let about = "For dungeons you leave running.";
    let (about, control) = match boot.on {
        Some(true) => (about, ui::note(k, "On")),
        None => (
            "The container engine decides this. Docker does it by itself.",
            el(),
        ),
        Some(false) => {
            let turn_on = ui::button("Turn on…", Look::Plain);
            let turn_on = turn_on
                .disabled(off || job::is_working(app, GENERAL))
                .on_press(|app: &mut App, tx: &mut Tx| {
                    app.settings.general = Some(General::Boot);
                    let task = Task {
                        about: GENERAL.into(),
                        args: vec!["config".into(), "boot".into()],
                        asks: "Start dungeons again after a reboot?".into(),
                        doing: "Turning on start after a reboot".into(),
                        done: "Dungeons you leave running start again after a reboot.".into(),
                    };
                    job::start(app, task, tx);
                });
            (about, turn_on.build(k).key("boot-on"))
        }
    };
    ui::item(k, title, about, control)
}

/// Which folder opens what.
fn folders(app: &App, k: &Kit, shown: &Shown) -> El {
    let all = shown.folders.iter().take(ui::MOST);
    let rows = all.map(|entry| folder(app, k, entry, shown.broken));
    let mut rows: Vec<El> = rows.collect();
    let more = ui::more(k, shown.folders.len(), "folder");
    rows.extend(more.map(|more| ui::block([more])));
    rows.push(match app.settings.folder.open {
        true => new_folder(app, k, &app.settings.folder),
        false => {
            let open = ui::button("Choose a folder…", Look::Plain).disabled(shown.broken);
            let open = open.on_press(|app: &mut App, tx: &mut Tx| {
                app.settings.folder.open = true;
                tx.focus("new-folder", true);
            });
            let line = row().w_full().py(INSET);
            line.child(open.build(k).key("folder-open"))
        }
    });
    let about = ui::note(k, "Also for the folders inside them");
    ui::section_with(k, "Folders with their own settings", about, rows).key("folders")
}

/// The folder is written once something is set for it.
fn new_folder(app: &App, k: &Kit, form: &NewFolder) -> El {
    let folder = ui::folder_field(app, k, "new-folder", &form.typed, |app| {
        &mut app.settings.folder.typed
    });
    let wrong = form.wrong.as_ref().map(|wrong| {
        let wrong = text(wrong.clone()).font(k.ty.ui).color(k.c.danger.fg);
        wrong.wrap().role("alert").key("new-folder-wrong")
    });
    let cancel = ui::button("Cancel", Look::Plain).on_press(|app: &mut App, tx: &mut Tx| {
        app.settings.folder = NewFolder::default();
        tx.focus("folder-open", true);
    });
    let go = ui::button("Next", Look::Plain);
    let go = go.on_press(|app: &mut App, _: &mut Tx| {
        let typed = &app.settings.folder.typed.text;
        match app.typed_folder(typed) {
            Ok(path) => {
                let known = app.settings.folder(typed, &path);
                let path = known.map_or(path, |folder| folder.path.clone());
                state::choose(app, Of::Folder(path));
            }
            Err(wrong) => app.settings.folder.wrong = Some(wrong),
        }
    });
    let buttons = row()
        .w_full()
        .justify_end()
        .gap(NEAR)
        .child(cancel.build(k).key("new-folder-cancel"))
        .child(go.build(k).key("new-folder-go"));
    let parts = [folder].into_iter().chain(wrong).chain([buttons]);
    ui::block(parts).key("new-folder-form")
}

fn folder(app: &App, k: &Kit, entry: &Folder, off: bool) -> El {
    let state = &app.settings;
    let of = Of::Folder(entry.path.clone());
    let path = ui::line(&app.tilde(entry.path.as_ref()));
    let own = |key: &str| entry.own.get(key).and_then(Option::as_ref);
    let has = |what: &str, key| own(key).map(|value| format!("{what} {}", plain(Some(value))));
    let agents = |what: &str, key| {
        let agents = own(key).map(|value| match value.as_str() {
            Some(agent) => vec![agent.to_owned()],
            None => state::entries(Some(value)),
        })?;
        let agents: Vec<String> = agents.iter().map(|agent| dungeon::agent(agent)).collect();
        Some(format!("{what} {}", agents.join(", ")))
    };
    let about = [
        has("Dungeon", "dungeon"),
        agents("Opens", "agent"),
        agents("Also installs", "agents"),
        has("Image", "image"),
    ];
    let about: Vec<String> = about.into_iter().flatten().collect();
    let (gone, label) = (entry.clone(), format!("Remove what is set for {path}"));
    let busy = off || state.is_waiting(&of);
    let remove = ui::quiet(k, "Remove", busy, move |app: &mut App, _: &mut Tx| {
        forget(app, &gone)
    });
    let remove = remove.label(label).key(format!("forget-{}", entry.path));
    let (chosen, label) = (of.clone(), format!("Change what is set for {path}"));
    let change = ui::button("Change", Look::Plain).disabled(off);
    let change = change.on_press(move |app: &mut App, _: &mut Tx| {
        state::choose(app, chosen.clone());
    });
    let change = change.build(k).label(label);
    let buttons = row()
        .gap(NEAR)
        .center_y()
        .child(remove.mr(0.0))
        .child(change.key(format!("change-{}", entry.path)));
    let item = ui::item(k, &path, &ui::line(&about.join(" · ")), buttons);
    let mut refused = state.refused.iter().filter(|(place, _)| place.of == of);
    let error = refused.next().map(|(_, refusal)| {
        let error = text(refusal.text.clone())
            .font(k.ty.ui)
            .color(k.c.danger.fg);
        let error = error.wrap_anywhere().w_full().role("alert");
        col().w_full().pb(NEAR).child(error)
    });
    col().w_full().child(item).children(error)
}

/// Take out everything that is set for a folder.
fn forget(app: &mut App, folder: &Folder) {
    let set = folder.own.iter().filter(|(_, value)| value.is_some());
    let mut keys: Vec<&str> = set.map(|(key, _)| key.as_str()).collect();
    if keys.is_empty() {
        keys.push("dungeon");
    }
    for key in keys {
        if let Some(place) = Place::new(app, Of::Folder(folder.path.clone()), key) {
            state::unset(app, place);
        }
    }
}

/// What is done outside this app.
fn terminal(app: &App, k: &Kit, shown: &Shown) -> El {
    let edit = edit_button(k, "Open", Look::Plain);
    let edit = edit.label("Open the settings file in a terminal");
    let file = ui::item(
        k,
        "Settings file",
        &ui::line(&shown.file),
        edit.key("edit-file"),
    );
    // There it only prints what to do, and the window closes at once.
    let completion = if cfg!(windows) && !app.is_remote() {
        let command = "dungeon completion install";
        let item = ui::item(k, "Tab completion", "Run this in PowerShell:", el());
        let command = ui::copyable(k, "completion-command", "the command", command);
        col().w_full().child(item).child(command)
    } else {
        let busy = job::is_working(app, GENERAL);
        let set_up = ui::button("Set up…", Look::Plain).disabled(busy);
        let set_up = set_up.on_press(set_up_completion).build(k);
        let set_up = set_up.label("Set up tab completion").key("completion");
        let about = elsewhere(app).map(|name| format!("For terminals on {name}, not here."));
        ui::item(k, "Tab completion", &about.unwrap_or_default(), set_up)
    };
    let panel =
        (app.settings.general == Some(General::Completion)).then(|| job::panel(app, k, GENERAL));
    let section = ui::section(k, "Terminal", [file, completion]).key("terminal");
    col()
        .w_full()
        .gap(NEAR)
        .child(section)
        .children(panel.flatten())
}

/// The chosen computer's name, if it is another one.
fn elsewhere(app: &App) -> Option<String> {
    let computer = app.computers.chosen().filter(|_| app.is_remote());
    computer.map(|computer| ui::line(&computer.to_string()))
}

/// Dungeon shows what it adds to which file, and asks.
fn set_up_completion(app: &mut App, tx: &mut Tx) {
    app.settings.general = Some(General::Completion);
    let place = elsewhere(app).map(|name| format!(" on {name}"));
    let place = place.unwrap_or_default();
    let task = Task {
        about: GENERAL.into(),
        args: ["completion", "install"].map(String::from).into(),
        asks: "Set up tab completion?".into(),
        doing: format!("Setting up tab completion{place}"),
        done: format!("Tab completion is set up{place}. Open a new terminal to use it."),
    };
    job::start(app, task, tx);
}

/// Below the page, after a change that running dungeons do not have yet.
fn restarts(app: &App, k: &Kit) -> Option<El> {
    let state = &app.settings;
    let here = |name: &str| match &state.of {
        Of::Dungeon(chosen) => chosen == name,
        _ => true,
    };
    let waiting = app.list.iter().filter(|dungeon| {
        state.restart
            && dungeon.is_running()
            && dungeon.needs_restart()
            && here(&dungeon.name)
            && !job::is_working(app, &dungeon.name)
    });
    let waiting: Vec<&str> = waiting.map(|dungeon| dungeon.name.as_str()).collect();
    let started = state.restarted.iter().filter(|name| here(name));
    let panels = started.filter_map(|name| {
        let panel = job::panel(app, k, name)?;
        Some(
            col()
                .w_full()
                .child(panel)
                .key(format!("restarting-{name}")),
        )
    });
    let panels: Vec<El> = panels.collect();
    if waiting.is_empty() && panels.is_empty() {
        return None;
    }
    let mut parts = col().w_full().max_w(READABLE).gap(NEAR);
    if !waiting.is_empty() {
        let title = match waiting.len() {
            1 => "1 running dungeon needs a restart for this".into(),
            many => format!("{many} running dungeons need a restart for this"),
        };
        let about = "Logins, sessions and files are kept.";
        let title = text(title).font(k.ty.ui_medium).color(k.c.text_base);
        let head = col().w_full().gap(HAIR).role("status");
        let head = head.child(title.wrap()).child(ui::note(k, about));
        let rows = waiting.into_iter().map(|name| {
            let about = name.to_owned();
            let restart = ui::button("Restart", Look::Plain);
            let restart = restart.on_press(move |app: &mut App, tx: &mut Tx| {
                if !app.settings.restarted.contains(&about) {
                    app.settings.restarted.push(about.clone());
                }
                dungeons::restart(app, &about, tx);
            });
            let restart = restart
                .build(k)
                .label(format!("Restart {}", ui::line(name)));
            let shown = text(ui::line(name))
                .font(k.ty.ui_medium)
                .color(k.c.text_base);
            let line = row().w_full().gap(NEAR).center_y();
            line.child(shown.grow(1.0).min_w(0.0).truncate())
                .child(restart.key(format!("restart-{name}")))
        });
        let list = col().w_full().gap(TIGHT).children(rows);
        parts = parts
            .child(head.key("restart-needed"))
            .child(list.key("waiting"));
    }
    let parts = parts.children(panels);
    let scroll = col().key("restarts").w_full().max_h(200.0);
    let scroll = scroll.scroll(ScrollSpec::default());
    let inside = col()
        .w_full()
        .items_center()
        .px(EDGE)
        .py(INSET)
        .child(parts);
    let line = el().w_full().h(1.0).fill(k.c.border_weak).a11y_hidden();
    let bar = col().w_full().child(line);
    Some(bar.child(scroll.child(inside).scroll_bar(k)))
}

/// What the real `dungeon config --json` said, in a home with two dungeons and two folders,
/// and after a wrong line in the file.
#[cfg(any(test, feature = "tooling"))]
pub const FULL: &str = include_str!("full.json");
#[cfg(any(test, feature = "tooling"))]
pub const BROKEN: &str = include_str!("broken.json");

#[cfg(feature = "tooling")]
pub enum Scene {
    Every,
    Dungeon,
    /// The dungeon was deleted meanwhile.
    Gone,
    Refused,
    Restart,
    Broken,
    /// The settings of a folder.
    Folder,
    /// Both forms are open.
    Forms,
    TooOld,
}

#[cfg(feature = "tooling")]
pub fn scene(app: &mut App, scene: Scene) {
    use crate::fake::{Fake, LIST, Reply, show};
    let config = match scene {
        Scene::Broken => BROKEN.to_owned(),
        // As it is once the internet is off.
        Scene::Restart => {
            let (before, after) = FULL.split_once(r#""network.internet""#).expect("its key");
            let after = after.replacen(
                "\"value\":null,\"effective\":true",
                "\"value\":false,\"effective\":false",
                1,
            );
            format!("{before}\"network.internet\"{after}")
        }
        _ => FULL.to_owned(),
    };
    let list = LIST.replace(
        r#""state":"stopped","restart_needed":false"#,
        r#""state":"running","restart_needed":true"#,
    );
    let refusal = "pids_limit must be at least 64, or 0 for the engine's own limit";
    let mut fake = Fake::new().lists(Ok(&list));
    fake = match scene {
        Scene::TooOld => fake.refuses("config --json", Problem::TooOld),
        _ => fake.answers("config --json", &config),
    };
    if matches!(scene, Scene::Refused) {
        fake = fake.on("set", vec![Reply::Error(refusal.into())], 1);
    }
    show(app, fake);
    match scene {
        Scene::Dungeon | Scene::Refused => open_for(app, "work"),
        Scene::Gone => open_for(app, "play"),
        _ => app.open(Screen::Settings),
    }
    app.catch_up();
    let place = |app: &App, key| Place::new(app, app.settings.of.clone(), key);
    match scene {
        Scene::Refused => {
            let place = place(app, "limits.pids_limit").expect("a computer");
            if let Some(field) = app.settings.fields.get_mut(&place) {
                field.edit = rune::TextEdit::new("10");
            }
            state::save(app, &place, true);
        }
        Scene::Restart => {
            let place = place(app, "network.internet").expect("a computer");
            state::flip(app, place);
        }
        Scene::Folder => state::choose(app, Of::Folder("/home/me/src/api".into())),
        Scene::Forms => {
            app.settings.folder.open = true;
            app.settings.adding = place(app, "network.block");
        }
        _ => {}
    }
    app.catch_up();
}

#[cfg(test)]
mod tests;
