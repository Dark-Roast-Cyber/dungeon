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
use rune_kit::{
    Callout, Collapsible, Kit, ScrollBar, Select, SelectAppearance, SelectOption, SelectState,
};

use self::state::{Boot, Folder, Of, Place, Shown, plain};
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
        parts.extend(groups(app, k, layer));
    }
    if state.of == Of::Every {
        parts.push(boot(app, k, &shown.boot, shown.broken));
        if !shown.folders.is_empty() {
            parts.push(
                col()
                    .w_full()
                    .child(folders(app, k, shown))
                    .key("own-folders"),
            );
        }
        parts.push(file(k, shown));
    }
    let key = match &state.of {
        Of::Dungeon(name) => format!("settings-of-{name}"),
        _ => "settings".into(),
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
        Of::Dungeon(name) if state.is_gone() => (
            name.as_str(),
            "This dungeon is gone. Choose whose settings you want to see.",
        ),
        Of::Dungeon(name) => {
            let mut dungeons = shown.dungeons.iter();
            let exists = dungeons.any(|dungeon| dungeon.name == *name && dungeon.exists);
            let about = match exists {
                true => "What you leave alone here follows the settings for every dungeon.",
                false => "There is no dungeon with this name yet. These settings wait for it.",
            };
            (name.as_str(), about)
        }
        _ => (EVERY, "You can change some of these for one dungeon only."),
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
        let option = SelectOption::new(current.to_owned(), ui::line(current));
        option.detail("Gone")
    });
    let options = [every].into_iter().chain(gone).chain(dungeons);
    let closed = SelectState::default();
    let select = Select::options("settings-for", options)
        .label("Settings for")
        .current(Some(current))
        .appearance(SelectAppearance::Field)
        .fill()
        .open_state(
            state.menus.get(EVERY).unwrap_or(&closed),
            |app: &mut App| app.settings.menus.entry(EVERY.into()).or_default(),
        )
        .on_choose(|app: &mut App, chosen: &str, _: &mut Tx| {
            let of = match chosen {
                EVERY => Of::Every,
                name => Of::Dungeon(name.into()),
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
    scope.child(ui::note(k, about)).key("scope")
}

/// The settings below their headings, in Dungeon's order.
fn groups(app: &App, k: &Kit, layer: &mut Vec<El>) -> Vec<El> {
    let mut groups: Vec<(&str, Vec<El>)> = Vec::new();
    for setting in app.settings.settings() {
        let heading = setting
            .key
            .split_once('.')
            .map_or("", |(heading, _)| heading);
        let Some(row) = control::view(app, k, setting, layer) else {
            continue;
        };
        let row = row.key(format!("setting-{}", setting.key));
        match groups.iter_mut().find(|(other, _)| *other == heading) {
            Some((_, rows)) => rows.push(row),
            None => groups.push((heading, vec![row])),
        }
    }
    let reach = match &app.settings.of {
        Of::Dungeon(name) => format!("What {} can reach", ui::line(name)),
        _ => "What dungeons can reach".into(),
    };
    let groups = groups.into_iter().map(|(heading, rows)| {
        let (title, about) = match heading {
            "" => ("General".into(), ""),
            "network" => (
                reach.clone(),
                "Everything, unless you turn something off. Turning off needs Podman.",
            ),
            "limits" => (
                "Protection".into(),
                "Each has a cost, so none is on by itself.",
            ),
            other => (ui::sentence(&ui::line(other)), ""),
        };
        let title = text(title).role("heading").font(k.ty.ui_medium);
        let mut head = col().w_full().gap(HAIR).child(title.color(k.c.text_base));
        if !about.is_empty() {
            head = head.child(ui::note(k, about));
        }
        let rows = rows.into_iter().map(|row| col().w_full().child(row));
        let group = col().w_full().gap(NEAR).child(head);
        group
            .child(ui::section(k, "", rows))
            .key(format!("group-{heading}"))
    });
    groups.collect()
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

fn boot(app: &App, k: &Kit, boot: &Boot, off: bool) -> El {
    let title = "Start dungeons again";
    let (about, control) = match boot.on {
        Some(true) => (
            "On: dungeons you leave running start again by themselves.",
            None,
        ),
        None => (
            "The container engine decides this here. Docker starts them again by itself.",
            None,
        ),
        Some(false) => {
            let turn_on = ui::button("Turn on", Look::Plain);
            let turn_on = turn_on
                .disabled(off || job::is_working(app, GENERAL))
                .on_press(|app: &mut App, tx: &mut Tx| {
                    app.settings.booting = true;
                    let task = Task {
                        about: GENERAL.into(),
                        args: vec!["config".into(), "boot".into()],
                        asks: "Start dungeons again after a restart?".into(),
                        doing: "Turning on start after a restart".into(),
                        done: "Dungeons you leave running start again by themselves.".into(),
                    };
                    job::start(app, task, tx);
                });
            let about = "Off: dungeons stay stopped. Turning it on runs this on that computer:";
            let about = match app.is_remote() {
                true => about,
                false => "Off: dungeons stay stopped. Turning it on runs this:",
            };
            (about, Some(turn_on.build(k).key("boot-on")))
        }
    };
    let mut rows = col()
        .w_full()
        .child(ui::item(k, title, about, control.unwrap_or_else(el)));
    if boot.on == Some(false) && !boot.commands.is_empty() {
        let commands: Vec<String> = boot.commands.iter().map(|line| ui::line(line)).collect();
        let commands = text(commands.join("\n"))
            .font(k.ty.mono)
            .color(k.c.text_muted);
        let commands = commands.wrap_anywhere().selectable(true).w_full();
        rows = rows.child(
            col()
                .w_full()
                .px(INSET)
                .pb(INSET)
                .child(commands.key("boot-runs")),
        );
    }
    let section = ui::section(k, "After this computer restarts", [rows]);
    let panel = app.settings.booting.then(|| job::panel(app, k, GENERAL));
    col()
        .w_full()
        .gap(NEAR)
        .child(section)
        .children(panel.flatten())
}

/// Which folder opens what. New ones come from `dungeon` itself.
fn folders(app: &App, k: &Kit, shown: &Shown) -> El {
    let open = app.settings.folders_open;
    let title = format!("Folders with their own settings ({})", shown.folders.len());
    let folders = Collapsible::new(title, open)
        .key("folders")
        .arrow_always()
        .on_toggle(|app: &mut App| app.settings.folders_open ^= true);
    if !open {
        return folders.build(k);
    }
    let rows = shown
        .folders
        .iter()
        .take(ui::MOST)
        .map(|entry| folder(app, k, entry, shown.broken));
    let about = "What `dungeon` opens in these folders and those inside them. To add one, use \
                 `dungeon config set` with `--folder` in a terminal.";
    let body = col().w_full().gap(NEAR).pt(NEAR);
    let body = body
        .child(ui::section(k, "", rows))
        .children(ui::more(k, shown.folders.len(), "folder"))
        .child(ui::words(k, about));
    folders.child(body).build(k)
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
    let item = ui::item(k, &path, &ui::line(&about.join(" · ")), remove);
    let mut refused = state.refused.iter().filter(|(place, _)| place.of == of);
    let error = refused.next().map(|(_, refusal)| {
        let error = text(refusal.text.clone())
            .font(k.ty.ui)
            .color(k.c.danger.fg);
        let error = error.wrap_anywhere().w_full().role("alert");
        col().w_full().px(INSET).pb(INSET).child(error)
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

fn file(k: &Kit, shown: &Shown) -> El {
    let words = col().grow(1.0).min_w(0.0).gap(HAIR);
    let title = text("Edit the file yourself").font(k.ty.ui_medium);
    let words = words.child(title.color(k.c.text_base));
    let about = "It explains every setting. Dungeon checks it when you close the editor.";
    let words = words.child(ui::note(k, about));
    let edit = edit_button(k, "Open in a terminal", Look::Plain).key("edit-file");
    let line = row().w_full().gap(GAP).center_y().child(words).child(edit);
    let path = ui::copyable(k, "copy-file", "where the file is", &shown.file);
    let card = col()
        .w_full()
        .padding(INSET)
        .gap(INSET)
        .child(line)
        .child(path);
    ui::section(k, "Settings file", [card]).key("file")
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
    Folders,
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
        Scene::Folders => app.settings.folders_open = true,
        _ => {}
    }
    app.catch_up();
}

#[cfg(test)]
mod tests;
