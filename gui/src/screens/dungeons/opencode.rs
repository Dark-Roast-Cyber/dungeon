//! The user's OpenCode settings in a dungeon: what it has of them, and choosing what to copy.
//! Dungeon shows what it copies and asks.
//!
//! `dungeon --config` does the same while an agent opens, so it is offered only for what nothing
//! else does: to follow the user's changes again.

use std::rc::Rc;

use rune::{El, Tx, el, row};
use rune_kit::{Checkbox, Kit};

use super::facts::{Facts, OpenCode};
use super::{More, task};
use crate::app::App;
use crate::dungeon::Dungeon;
use crate::job::{self, Then};
use crate::look::{GAP, NEAR};
use crate::ui::{self, Confirm, Look};

/// Dungeon copies these only if they are named: they run in the dungeon, or can hold keys.
const ON_REQUEST: [&str; 6] = [
    "plugin",
    "plugins",
    "tool",
    "tools",
    "opencode.json",
    "opencode.jsonc",
];

fn is_on_request(entry: &str) -> bool {
    ON_REQUEST.contains(&entry)
}

/// The entries that are ticked while the user chooses.
#[derive(Default)]
pub struct State(Option<Vec<String>>);

impl State {
    #[cfg(feature = "tooling")]
    pub fn choosing(entries: &[&str]) -> Self {
        Self(Some(entries.iter().map(ToString::to_string).collect()))
    }

    pub fn asks(&self) -> bool {
        self.0.is_some()
    }

    fn toggle(&mut self, entry: &String) {
        let Some(chosen) = &mut self.0 else {
            return;
        };
        if chosen.contains(entry) {
            chosen.retain(|other| other != entry);
        } else {
            chosen.push(entry.clone());
        }
    }
}

impl OpenCode {
    fn follows(&self) -> bool {
        self.mode.as_deref() == Some("follow")
    }

    /// What is ticked at first: what it has, and what Dungeon takes unasked.
    fn usual(&self) -> Vec<String> {
        let all = self.available.iter().flatten();
        let fresh = self.imported.is_empty() || self.follows();
        let usual =
            |entry: &&String| self.imported.contains(entry) || (fresh && !is_on_request(entry));
        all.filter(usual).cloned().collect()
    }

    /// What there is, and what happens when the user's own change.
    fn told(&self) -> (String, &'static str) {
        if self.shared == Some(true) {
            let about = "Agents use the real ones, not a copy.";
            return ("Your settings folder is shared".into(), about);
        }
        if self.imported.is_empty() {
            let about = match self.available.as_deref() {
                Some([]) => "You have none that can be copied.",
                _ if self.follows() => "OpenCode offers to copy yours when you open it.",
                _ => "",
            };
            return ("Nothing copied from yours".into(), about);
        }
        let about = match (self.outdated, self.follows()) {
            (Some(true), _) => "Yours have changed since. Copy them again to update this.",
            (_, true) => "When yours change, OpenCode offers to copy them again.",
            _ => "It stays as it is when yours change.",
        };
        let names = ui::line(&self.imported.join(", "));
        (format!("Copied: {names}"), about)
    }
}

/// `chosen`: what to copy, instead of what there is. Without it Dungeon takes the usual.
fn copy(app: &mut App, name: &str, chosen: &[String], tx: &mut Tx) {
    let mut args = vec!["import", "opencode"];
    if !chosen.is_empty() {
        args.push("--");
        args.extend(chosen.iter().map(String::as_str));
    }
    let mut task = task(name, &args, [""; 3]);
    task.asks = format!("Copy your OpenCode settings to \u{201c}{name}\u{201d}?");
    task.doing = "Copying your OpenCode settings".into();
    task.done = "Copied your OpenCode settings.".into();
    let then = Then {
        run: Some(|app, name, _| {
            if app.dungeons.page.name == name {
                app.dungeons.page.opencode = State::default();
            }
        }),
        ..Then::default()
    };
    job::start_then(app, task, then, tx);
}

/// Dungeon removes it at once and asks only before the restart, so this does.
fn remove(app: &mut App, name: &str) {
    let mut task = task(name, &["import", "opencode", "--remove"], [""; 3]);
    task.asks = format!("Remove the copy of your OpenCode settings from \u{201c}{name}\u{201d}?");
    task.doing = "Removing the copy of your OpenCode settings".into();
    task.done = "Removed the copy of your OpenCode settings.".into();
    app.confirm = Some(Confirm {
        title: "Remove the copy of your OpenCode settings?".into(),
        about: "OpenCode in the dungeon then has only its own, and no longer offers to copy \
                yours. Your own settings stay as they are. Plugins from npm stay in the dungeon."
            .into(),
        action: "Remove".into(),
        refuse: "Cancel",
        run: Rc::new(move |app, tx| job::start(app, task.clone(), tx)),
    });
}

/// It offers what has changed, which needs a terminal.
fn follow(app: &mut App, name: &str) {
    let args = [
        format!("--dungeon={name}"),
        "--agent=opencode".into(),
        "--config=follow".into(),
    ];
    app.terminal(&args, None);
}

/// None without OpenCode, or if nothing is known about its settings.
pub fn view(
    app: &App,
    k: &Kit,
    dungeon: &Dungeon,
    facts: &Facts,
    busy: bool,
    layer: &mut Vec<El>,
) -> Option<El> {
    let mut agents = facts.agents.iter();
    let known = &facts.opencode;
    if !agents.any(|a| a.agent == "opencode" && a.is_there()) || known.mode.is_none() {
        return None;
    }
    let (title, about) = known.told();
    let chosen = app.dungeons.page.opencode.0.as_ref();
    let shared = known.shared == Some(true);
    let controls = if shared || chosen.is_some() {
        el()
    } else {
        controls(app, k, dungeon, known, busy, layer)
    };
    let mut rows = vec![ui::item(k, &title, about, controls)];
    if let Some(chosen) = chosen.filter(|_| !shared) {
        rows.push(form(k, dungeon, known, chosen, busy));
    }
    Some(ui::section(k, "OpenCode settings", rows))
}

fn controls(
    app: &App,
    k: &Kit,
    dungeon: &Dungeon,
    known: &OpenCode,
    busy: bool,
    layer: &mut Vec<El>,
) -> El {
    let has_copy = !known.imported.is_empty();
    let nothing = known.available.as_ref().is_some_and(Vec::is_empty);
    let mut controls = row().gap(NEAR).center_y();
    if !nothing {
        let label = if has_copy { "Copy again…" } else { "Copy…" };
        let (name, usual) = (dungeon.name.clone(), known.usual());
        let can_choose = known.available.is_some();
        let button = ui::button(label, Look::Plain).disabled(busy);
        let button = button.on_press(move |app: &mut App, tx: &mut Tx| {
            if can_choose {
                app.dungeons.page.opencode = State(Some(usual.clone()));
            } else {
                copy(app, &name, &[], tx);
            }
        });
        let button = button.build(k).label(format!("{label} your settings"));
        controls = controls.child(button.key("opencode-copy"));
    }
    if !has_copy {
        return controls;
    }
    let mut more = More::new(app, k, "opencode", "More for the copied settings", busy);
    // Dungeon never follows a file that can hold keys.
    let has_file = known.imported.iter().any(|entry| entry.contains(".json"));
    if !known.follows() && !has_file {
        let name = dungeon.name.clone();
        let label = "Open OpenCode and follow my changes";
        more = more.item("opencode-follow", label, move |app, _| follow(app, &name));
    }
    let name = dungeon.name.clone();
    more = more.item("opencode-remove", "Remove the copy…", move |app, _| {
        remove(app, &name);
    });
    controls.child(more.build(k, layer))
}

fn form(k: &Kit, dungeon: &Dungeon, known: &OpenCode, chosen: &[String], busy: bool) -> El {
    let all = known.available.iter().flatten();
    let (on_request, usual): (Vec<_>, Vec<_>) = all.partition(|entry| is_on_request(entry));
    let boxes = usual.into_iter().chain(on_request).map(|entry| {
        let toggled = entry.clone();
        let checkbox = Checkbox::new(chosen.contains(entry))
            .label(ui::line(entry))
            .on_toggle(move |app: &mut App| app.dungeons.page.opencode.toggle(&toggled));
        checkbox.build(k).key(format!("opencode-{entry}"))
    });
    let boxes = row().w_full().flex_wrap().gap(GAP).children(boxes);
    let cancel = ui::button("Cancel", Look::Plain)
        .on_press(|app: &mut App, _: &mut Tx| app.dungeons.page.opencode = State::default());
    // In Dungeon's order, which it compares with.
    let entries = known.available.iter().flatten();
    let entries: Vec<String> = entries.filter(|e| chosen.contains(e)).cloned().collect();
    let name = dungeon.name.clone();
    let go = ui::button("Copy", Look::Main).disabled(busy || entries.is_empty());
    let go = go.on_press(move |app: &mut App, tx: &mut Tx| copy(app, &name, &entries, tx));
    let buttons = row().w_full().justify_end().gap(NEAR);
    let buttons = buttons
        .child(cancel.build(k).key("opencode-cancel"))
        .child(go.build(k).key("opencode-go"));
    ui::block([boxes, buttons]).key("opencode-form")
}
