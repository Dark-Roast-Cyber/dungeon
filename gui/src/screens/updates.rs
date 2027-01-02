//! New versions of Dungeon, this app, and each dungeon's agents and system image. Dungeon
//! looks for them when this screen is opened, when the user asks, and after a command that was
//! started here, never in the background: it asks GitHub and npm.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use rune::{El, Span, Tx, col, el, rich, row, text};
use rune_kit::shell::Toolbar;
use rune_kit::{Kit, Link, Menu, MenuItem, Spinner};
use serde::Deserialize;

use crate::app::App;
use crate::cli::Problem;
use crate::dungeon;
use crate::job::{self, Task, UPDATE};
use crate::look::{GAP, HAIR, NEAR, ROW};
use crate::ui::{self, Confirm, Look};

pub const TITLE: &str = "Updates";
const OWN_VERSION: &str = env!("CARGO_PKG_VERSION");
/// The only addresses that "What's new" opens: the answer can come from another computer.
const NOTES: &str = "https://github.com/Dark-Roast-Cyber/dungeon/releases/";

#[derive(Default)]
pub struct State {
    /// The last answer that could be read.
    found: Option<Versions>,
    /// Why the last check failed.
    problem: Option<Problem>,
    checking: bool,
    /// A command has ended during the check, so its answer may be old already.
    again: bool,
    /// Something else has changed since, so the answer may be out of date.
    old: bool,
    /// What the commands are about that were started here.
    started: Vec<String>,
    /// The version of this app's file, if an update has replaced it.
    replaced: Option<String>,
    /// The dungeon whose menu is open.
    menu: Option<String>,
}

/// What `update --check --json` says. Null is unknown.
#[derive(Deserialize)]
struct Versions {
    #[serde(rename = "self")]
    own: Own,
    agents: BTreeMap<String, Newest>,
    dungeons: Vec<Dungeon>,
}

#[derive(Deserialize)]
struct Own {
    installed: String,
    newest: Option<String>,
    available: Option<bool>,
    install: String,
    can_update: bool,
    notes: Option<String>,
    error: Option<String>,
}

#[derive(Deserialize)]
struct Newest {
    newest: Option<String>,
    error: Option<String>,
}

#[derive(Deserialize)]
struct Dungeon {
    name: String,
    state: Option<String>,
    agents: Vec<Agent>,
    image_built: Option<String>,
    restart_needed: Option<bool>,
    error: Option<String>,
}

#[derive(Deserialize)]
struct Agent {
    agent: String,
    installed: Option<String>,
    available: Option<bool>,
}

impl State {
    /// The last check found a newer version of something.
    pub fn has_news(&self) -> bool {
        self.found.as_ref().is_some_and(Versions::has_news)
    }
}

impl Versions {
    fn has_news(&self) -> bool {
        let mut agents = self.dungeons.iter().flat_map(|dungeon| &dungeon.agents);
        self.own.available == Some(true) || agents.any(|agent| agent.available == Some(true))
    }

    /// Something could not be found out.
    fn has_gaps(&self) -> bool {
        self.own.error.is_some()
            || self.agents.values().any(|agent| agent.error.is_some())
            || self.dungeons.iter().any(|one| one.error.is_some())
    }

    /// Nothing to do.
    fn is_calm(&self) -> bool {
        let mut dungeons = self.dungeons.iter();
        let waits = dungeons.any(|one| one.restart_needed == Some(true));
        !self.has_news() && !self.has_gaps() && !waits
    }
}

/// A command has ended, or the user comes back from a terminal. Only what was started here is
/// a reason to ask GitHub and npm.
pub fn changed(app: &mut App) {
    let mut started = std::mem::take(&mut app.updates.started);
    let count = started.len();
    started.retain(|about| job::is_working(app, about));
    let has_ended = started.len() < count;
    app.updates.started = started;
    if has_ended {
        load(app);
    } else {
        app.updates.old = true;
    }
}

fn run(app: &mut App, task: Task, tx: &mut Tx) {
    app.updates.started.retain(|about| *about != task.about);
    app.updates.started.push(task.about.clone());
    job::start(app, task, tx);
}

/// Runs when the screen is opened and when the user asks: see also [`changed`].
pub fn load(app: &mut App) {
    if app.cli.is_none() {
        return;
    }
    if app.updates.checking {
        app.updates.again = true;
        return;
    }
    (app.updates.checking, app.updates.old) = (true, false);
    // What has ended by now was seen on another screen.
    let mut started = std::mem::take(&mut app.updates.started);
    started.retain(|about| job::is_working(app, about));
    app.updates.started = started;
    app.read::<Versions>(&["update", "--check", "--json"], |app, found, _| {
        app.updates.checking = false;
        match found {
            Ok(found) => {
                (app.updates.found, app.updates.problem) = (Some(found), None);
                look_at_own_file(app);
            }
            Err(problem) => app.updates.problem = Some(problem),
        }
        if std::mem::take(&mut app.updates.again) {
            load(app);
        }
    });
}

/// An update of a release on this computer replaces this app's file too, but what runs stays
/// the old one. Ask the file.
fn look_at_own_file(app: &mut App) {
    app.updates.replaced = None;
    let installed = app.updates.found.as_ref().map(|found| &found.own.installed);
    if app.is_remote() || installed.is_none_or(|installed| *installed == OWN_VERSION) {
        return;
    }
    let Some(program) = app.program.clone() else {
        return;
    };
    let ui = app.ui();
    std::thread::spawn(move || {
        let version = version_of(&program).filter(|version| version != OWN_VERSION);
        ui.send(move |app, _| app.updates.replaced = version);
    });
}

fn version_of(program: &Path) -> Option<String> {
    let mut command = Command::new(program);
    let output = command
        .arg("--version")
        .stdin(Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    let version = text.trim().strip_prefix("dungeon-gui ")?;
    Some(version.to_owned())
}

/// Start the new app and close this one.
fn restart_app(app: &mut App, tx: &mut Tx) {
    if app.working().is_some() {
        return;
    }
    let Some(program) = app.program.clone() else {
        return;
    };
    match start(&program) {
        Ok(()) => tx.quit(),
        Err(e) => {
            app.problem = Some(format!(
                "The new app did not start: {e}. Close this window and open Dungeon again."
            ));
        }
    }
}

fn start(program: &PathBuf) -> std::io::Result<()> {
    let mut command = Command::new(program);
    command.stdin(Stdio::null());
    command.stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    command.spawn().map(drop)
}

fn update_own(app: &mut App, is_source: bool, tx: &mut Tx) {
    let (ask, doing, done) = if is_source {
        ("Rebuild Dungeon?", "Rebuilding Dungeon", "Rebuilt Dungeon.")
    } else {
        ("Update Dungeon?", "Updating Dungeon", "Updated Dungeon.")
    };
    let task = Task {
        about: UPDATE.into(),
        args: ["update", "self"].map(String::from).into(),
        asks: ask.into(),
        doing: doing.into(),
        done: done.into(),
    };
    run(app, task, tx);
}

fn update_agents(app: &mut App, name: &str, agents: &[String], tx: &mut Tx) {
    let called: Vec<String> = agents.iter().map(|agent| dungeon::agent(agent)).collect();
    let called = called.join(", ");
    let words = ["update", "agent"].map(String::from);
    let task = Task {
        about: name.into(),
        args: words.into_iter().chain(agents.iter().cloned()).collect(),
        asks: format!("Update {called} in \u{201c}{name}\u{201d}?"),
        doing: format!("Updating {called} in {name}"),
        done: format!("Updated {called} in {name}."),
    };
    run(app, task, tx);
}

fn update_all(app: &mut App, name: &str, tx: &mut Tx) {
    let task = Task {
        about: name.into(),
        args: vec!["update".into()],
        asks: format!("Update and restart \u{201c}{name}\u{201d}?"),
        doing: format!("Updating everything in {name}"),
        done: format!("Updated and restarted {name}."),
    };
    run(app, task, tx);
}

/// Without the agents.
fn update_system(name: &str) -> Task {
    Task {
        about: name.into(),
        args: ["update", "system"].map(String::from).into(),
        asks: format!("Update the system image of \u{201c}{name}\u{201d} and restart it?"),
        doing: format!("Updating the system image of {name}"),
        done: format!("Updated the system image of {name} and restarted it."),
    }
}

/// Dungeon applies what waits for a restart with it, and this command does not ask about that.
fn ask_update_system(app: &mut App, name: &str) {
    let task = update_system(name);
    app.confirm = Some(Confirm {
        title: format!("Update the system image of {name}?"),
        about: "This restarts the dungeon, so the changes that wait for a restart apply too. \
                To see them first, cancel and restart the dungeon."
            .into(),
        action: "Update and restart".into(),
        refuse: "Cancel",
        run: Rc::new(move |app, tx| run(app, task.clone(), tx)),
    });
}

fn restart(app: &mut App, name: &str, tx: &mut Tx) {
    let task = Task {
        about: name.into(),
        args: vec!["reload".into()],
        asks: format!("Restart \u{201c}{name}\u{201d}?"),
        doing: format!("Restarting {name}"),
        done: format!("Restarted {name}."),
    };
    run(app, task, tx);
}

/// How it is, and the way to look again.
pub fn toolbar(app: &App, k: &Kit, toolbar: Toolbar) -> Toolbar {
    let state = &app.updates;
    if app.cli.is_none() || (state.found.is_none() && state.problem.is_none()) {
        return toolbar;
    }
    let mut status = row().min_w(0.0).pl(NEAR).gap(NEAR).center_y();
    if state.checking {
        let spinner = Spinner::new().size(14.0).color(k.c.icon_muted);
        status = status.child(spinner.build(k).key("checking"));
    }
    let words = text(state.status()).font(k.ty.ui).color(k.c.text_muted);
    let status = status.child(words.truncate().key("updates-status"));
    let again = ui::button("Check again", Look::Plain).disabled(state.checking);
    let again = again
        .help("Asks GitHub and npm. The app does this only here.")
        .on_press(|app: &mut App, _: &mut Tx| load(app));
    toolbar
        .leading(status.role("status"))
        .trailing(again.build(k).key("check-again"))
}

impl State {
    fn status(&self) -> &'static str {
        match &self.found {
            _ if self.checking => "Looking for new versions\u{2026}",
            _ if self.problem.is_some() => "",
            _ if self.old => "This may be out of date",
            Some(found) if found.is_calm() => "Everything is up to date",
            Some(found) if found.has_news() => "There are new versions",
            Some(found) if found.has_gaps() => "Not everything could be checked",
            _ => "No new versions found",
        }
    }
}

pub fn view(app: &App, k: &Kit, layer: &mut Vec<El>) -> El {
    if app.cli.is_none() {
        return super::computers::welcome(app, k);
    }
    let state = &app.updates;
    if state.found.is_none() && state.problem.is_none() {
        return ui::loading(k, "Asking GitHub and npm for new versions");
    }
    let mut parts = Vec::new();
    if let Some(problem) = &state.problem {
        let (_, about) = super::computers::explain(problem);
        let title = "New versions could not be looked for";
        parts.push(ui::banner(k, title, &about, []).key("updates-problem"));
        if matches!(problem, Problem::TooOld | Problem::Missing) {
            parts.push(super::computers::install(app, k));
        }
    }
    // Also without an answer: an update can be what made the last check fail.
    parts
        .extend(job::panel(app, k, UPDATE).map(|panel| col().w_full().child(panel).key("own-job")));
    if let Some(found) = &state.found {
        parts.push(own(app, k, &found.own));
        if !found.dungeons.is_empty() {
            parts.push(dungeons(app, k, found, layer));
        }
    }
    ui::page(k, "updates", parts)
}

fn own(app: &App, k: &Kit, own: &Own) -> El {
    let is_source = own.install == "source";
    let newest = own.newest.as_deref().map(ui::line);
    let has_new = own.available == Some(true);
    let about = match &newest {
        Some(newest) if is_source => {
            format!("Built from source. The newest release is {newest}.")
        }
        None if is_source => "Built from source.".into(),
        _ if has_new && !own.can_update => {
            "Get it from its page and install it as you did before.".into()
        }
        _ => String::new(),
    };
    let mut actions = row().gap(NEAR).center_y();
    let notes = own.notes.clone().filter(|notes| notes.starts_with(NOTES));
    if let Some(notes) = notes.filter(|_| has_new || is_source) {
        let link = Link::new("What's new").on_press(move |app: &mut App, tx: &mut Tx| {
            if let Err(e) = tx.open_url(&notes) {
                app.problem = Some(format!("The page did not open: {e}"));
            }
        });
        actions = actions.child(link.build(k).key("whats-new"));
    }
    if own.can_update && (has_new || is_source) {
        let (label, look) = match is_source {
            true => ("Rebuild from your checkout", Look::Plain),
            false => ("Update", Look::Main),
        };
        let update = ui::button(label, look).disabled(job::is_working(app, UPDATE));
        let update = update.on_press(move |app: &mut App, tx: &mut Tx| {
            update_own(app, is_source, tx);
        });
        actions = actions.child(update.build(k).key("update-own"));
    }
    let installed = ui::line(&own.installed);
    let label = match newest.filter(|_| has_new) {
        Some(newest) => format!("Dungeon {installed} \u{2192} {newest}"),
        None => format!("Dungeon {installed}"),
    };
    let error = own.error.as_ref().map(|error| {
        let error = ui::note(k, sentences(error)).color(k.c.danger.fg);
        // The row above it is higher than its one line.
        error.wrap_anywhere().w_full().mt(-NEAR).pb(NEAR)
    });
    let row = col().w_full().child(ui::item(k, &label, &about, actions));
    let mut rows = vec![row.children(error)];
    if own.installed != OWN_VERSION {
        rows.push(own_app(app, k, &installed));
    }
    let place = app.computers.chosen().map(ToString::to_string);
    let place = place.unwrap_or_default();
    ui::section(k, &ui::line(&place), rows).key("own")
}

/// This app has another version than Dungeon.
fn own_app(app: &App, k: &Kit, installed: &str) -> El {
    let label = format!("This app {OWN_VERSION}");
    if let Some(replaced) = &app.updates.replaced {
        let busy = app.working().is_some();
        let about = match busy {
            true => "The new one is installed. Restart the app once its work here is done.".into(),
            false => format!(
                "{} is installed. Restart the app to use it.",
                ui::line(replaced)
            ),
        };
        let restart = ui::button("Restart the app", Look::Main).disabled(busy);
        let restart = restart.on_press(restart_app).build(k);
        return ui::item(k, &label, &about, restart.key("restart-app"));
    }
    let about = format!(
        "Dungeon there is {installed}. They are made for each other at the same version, so \
         something here may not work."
    );
    let about = match app.is_remote() {
        true => about,
        false => about.replace("Dungeon there", "Dungeon"),
    };
    ui::item(k, &label, &about, el())
}

fn dungeons(app: &App, k: &Kit, found: &Versions, layer: &mut Vec<El>) -> El {
    let shown = found.dungeons.iter().take(ui::MOST);
    let mut rows: Vec<El> = shown
        .map(|dungeon| of_dungeon(app, k, dungeon, &found.agents, layer))
        .collect();
    let more = ui::more(k, found.dungeons.len(), "dungeon");
    rows.extend(more.map(|more| ui::block([more])));
    let mut section = col().w_full().gap(NEAR);
    section = section.child(ui::section(k, "Dungeons", rows));
    // One site has them all, so they mostly fail in the same way.
    let errors = found
        .agents
        .values()
        .filter_map(|agent| agent.error.as_ref());
    let mut errors: Vec<String> = errors.map(|error| sentences(error)).collect();
    errors.dedup();
    section = section.children(errors.into_iter().map(|error| {
        let error = ui::note(k, error).color(k.c.danger.fg);
        error.wrap_anywhere().w_full()
    }));
    if found.dungeons.iter().any(Dungeon::is_built) {
        let about = "Updating agents does not restart a dungeon. Updating everything, or only \
                     the system image, takes minutes and does. Logins, sessions and files are \
                     kept.";
        section = section.child(ui::note(k, about).w_full().key("updates-about"));
    }
    section.key("dungeons")
}

impl Dungeon {
    fn is_running(&self) -> bool {
        self.state.as_deref() == Some("running")
    }

    /// Otherwise it gets the newest of everything when it starts.
    fn is_built(&self) -> bool {
        self.state.is_some() && (self.image_built.is_some() || self.is_running())
    }

    /// The agents for which `fits`, as `update agent` calls them.
    fn names(&self, fits: impl Fn(&Agent) -> bool) -> Vec<String> {
        let agents = self.agents.iter().filter(|agent| fits(agent));
        agents.map(|agent| agent.agent.clone()).collect()
    }
}

/// One dungeon: what it has, a button for what is new, and the rest in a menu.
fn of_dungeon(
    app: &App,
    k: &Kit,
    one: &Dungeon,
    newest: &BTreeMap<String, Newest>,
    layer: &mut Vec<El>,
) -> El {
    let name = one.name.as_str();
    let busy = job::is_working(app, name);
    let key = |what: &str| format!("{what}-{name}");
    let waits = one.restart_needed == Some(true);
    let old = one.names(|agent| agent.available == Some(true));
    let mut words = col().grow(1.0).min_w(0.0).gap(HAIR);
    let label = text(ui::line(name)).font(k.ty.ui_medium);
    words = words.child(label.color(k.c.text_base).truncate());
    if one.is_built() {
        words = words.child(has(k, one, newest));
    } else if one.state.is_some() {
        let about = "Not started yet. It gets the newest agents and system image then.";
        words = words.child(ui::note(k, about));
    }
    if waits {
        words = words.child(ui::note(k, "Changes wait for a restart").color(k.c.warning.fg));
    }
    if let Some(error) = &one.error {
        let error = ui::note(k, sentences(error)).color(k.c.danger.fg);
        words = words.child(error.wrap_anywhere().w_full().key(key("error")));
    }
    let mut buttons = row().gap(NEAR).center_y();
    let button = |what: &str, label: &str| {
        let button = ui::button(label, Look::Plain).disabled(busy);
        let label = format!("{label} in {}", ui::line(name));
        (button, label, key(what))
    };
    if !old.is_empty() {
        let (button, label, key) = button("update-agents", "Update agents");
        let (name, old) = (name.to_owned(), old.clone());
        let button = button.on_press(move |app: &mut App, tx: &mut Tx| {
            update_agents(app, &name, &old, tx);
        });
        buttons = buttons.child(button.build(k).label(label).key(key));
    } else if waits {
        let (button, _, key) = button("restart", "Restart");
        let (again, label) = (name.to_owned(), format!("Restart {}", ui::line(name)));
        let button = button.on_press(move |app: &mut App, tx: &mut Tx| restart(app, &again, tx));
        buttons = buttons.child(button.build(k).label(label).key(key));
    }
    if one.is_built() {
        buttons = buttons.child(menu(app, k, one, busy, layer));
    }
    let line = row()
        .w_full()
        .min_h(k.text_size(ROW))
        .py(NEAR)
        .gap(GAP)
        .center_y();
    let line = line.child(words).child(buttons);
    let panel = job::panel(app, k, name);
    let panel = panel.map(|panel| col().w_full().pb(NEAR).child(panel));
    let all = col().w_full().child(line).children(panel);
    all.key(key("updates"))
}

/// Its agents and the age of its system image, on one line if there is room. What is new
/// stands out.
fn has(k: &Kit, one: &Dungeon, newest: &BTreeMap<String, Newest>) -> El {
    let (mut shown, mut new) = (String::new(), Vec::new());
    let mut add = |part: &str, is_new: bool| {
        if !shown.is_empty() {
            shown.push_str(" \u{b7} ");
        }
        let start = shown.len();
        shown.push_str(part);
        new.extend(is_new.then(|| Span::new(start, shown.len()).color(k.c.text_base)));
    };
    for agent in &one.agents {
        let name = dungeon::agent(&agent.agent);
        let installed = agent.installed.as_deref().map(ui::line);
        let found = newest.get(&agent.agent);
        let found = found.and_then(|newest| newest.newest.as_deref());
        match (installed, agent.available, found) {
            (Some(installed), Some(true), Some(found)) => {
                let part = format!("{name} {installed} \u{2192} {}", ui::line(found));
                add(&part, true);
            }
            (Some(installed), ..) => add(&format!("{name} {installed}"), false),
            (None, ..) => add(&name, false),
        }
    }
    match one.agents.len() {
        0 => add("No agents yet", false),
        _ if one.is_running() => {}
        1 => add("Version known only while it runs", false),
        _ => add("Versions known only while it runs", false),
    }
    let built = one.image_built.as_deref();
    if let Some(built) = built.and_then(|built| age(built, today())) {
        add(&format!("System image built {built}"), false);
    }
    let words = rich(shown, new).font(ui::note_font(k));
    words.color(k.c.text_faint).w_full()
}

/// What takes longer, and what is not new as far as anyone knows.
fn menu(app: &App, k: &Kit, one: &Dungeon, busy: bool, layer: &mut Vec<El>) -> El {
    type Pick = fn(&mut App, &str, &[String], &mut Tx);
    let name = one.name.as_str();
    let is_new = |agent: &Agent| agent.available == Some(true);
    let unknown = one.names(|agent| agent.available.is_none());
    let item = |what: &str, label: &str, pick: Pick| {
        let (name, unknown) = (name.to_owned(), unknown.clone());
        let item = MenuItem::new(label).key(format!("{what}-{name}"));
        item.disabled(busy)
            .on_select_tx(move |app: &mut App, tx: &mut Tx| {
                app.updates.menu = None;
                pick(app, &name, &unknown, tx);
            })
    };
    let waits = one.restart_needed == Some(true);
    let (toggled, label) = (name.to_owned(), format!("More for {}", ui::line(name)));
    let mut menu = Menu::new(format!("menu-{name}"))
        .label(label.clone())
        .placement(rune_kit::Placement::BottomEnd)
        .open(app.updates.menu.as_deref() == Some(name))
        .on_toggle(move |app: &mut App| {
            let menu = &mut app.updates.menu;
            *menu = (menu.as_ref() != Some(&toggled)).then(|| toggled.clone());
        })
        .on_close(|app: &mut App| app.updates.menu = None)
        .trigger(ui::more_button(k, label).key(format!("more-{name}")));
    let has_button = one.agents.iter().any(is_new);
    if !has_button && !unknown.is_empty() {
        let label = match one.is_running() {
            true => "Update agents",
            false => "Start it and update agents",
        };
        menu = menu.item(item("update-agents", label, update_agents));
    }
    menu = menu.item(item(
        "update-all",
        "Update everything",
        |app, name, _, tx| {
            update_all(app, name, tx);
        },
    ));
    let image = "Update only the system image";
    menu = menu.item(match waits {
        true => item("update-system", image, |app, name, _, _| {
            ask_update_system(app, name)
        }),
        false => item("update-system", image, |app, name, _, tx| {
            run(app, update_system(name), tx);
        }),
    });
    if waits && has_button {
        let label = "Restart to apply changes";
        menu = menu.item(item("restart", label, |app, name, _, tx| {
            restart(app, name, tx);
        }));
    }
    menu.build(k, layer)
}

/// An error of Dungeon, which has no last period.
fn sentences(error: &str) -> String {
    let error = ui::line(error.trim());
    // A program's or a file's name stays as it is.
    let first = error.split(' ').next().unwrap_or_default();
    let is_name = first == "npm" || first.contains('.');
    let error = if is_name { error } else { ui::sentence(&error) };
    match error.ends_with('.') {
        true => error,
        false => format!("{error}."),
    }
}

/// Days since 1970.
fn today() -> i64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |now| (now.as_secs() / 86_400) as i64)
}

/// How long ago "2026-12-30T15:54:45Z" is, in words.
fn age(time: &str, today: i64) -> Option<String> {
    let mut parts = time.get(..10)?.splitn(3, '-').map(str::parse::<i64>);
    let mut next = || parts.next()?.ok();
    let (year, month, day) = (next()?, next()?, next()?);
    if !(1970..=9999).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // Years that start in March have their leap day last.
    let (year, month) = match month {
        1 | 2 => (year - 1, month + 9),
        _ => (year, month - 3),
    };
    let days = year * 365 + year / 4 - year / 100 + year / 400 + (month * 153 + 2) / 5 + day;
    let ago = today - (days - 719_469);
    Some(match ago {
        // Also a clock that is a little behind.
        ..=0 => "today".into(),
        1 => "yesterday".into(),
        2..=59 => format!("{ago} days ago"),
        60..=729 => format!("{} months ago", ago / 30),
        _ => format!("{} years ago", ago / 365),
    })
}

#[cfg(feature = "tooling")]
pub enum Scene {
    Nothing,
    Errors,
    OldApp,
    Menu,
    Working,
}

#[cfg(feature = "tooling")]
pub fn scene(app: &mut App, scene: Scene) {
    use crate::fake::{Fake, Reply, VERSIONS, show};
    let json = match scene {
        Scene::Nothing => current(),
        Scene::Errors => unreachable_sites(),
        Scene::OldApp => VERSIONS
            .replace(&format!("\"{OWN_VERSION}\""), "\"99.1.0\"")
            .replacen("true", "false", 1),
        Scene::Menu | Scene::Working => VERSIONS.into(),
    };
    let wait = vec![Reply::Line("step 3/12  00:41".into()), Reply::Hang];
    show(
        app,
        Fake::new()
            .answers("update --check", &json)
            .on("system", wait, 0),
    );
    app.program = None;
    app.open(crate::screens::Screen::Updates);
    // After the answer, which would clear it.
    app.ui().send(move |app, tx| match scene {
        Scene::OldApp => app.updates.replaced = Some("99.1.0".into()),
        Scene::Menu => app.updates.menu = Some("work".into()),
        Scene::Working => run(app, update_system("scratch"), tx),
        _ => {}
    });
}

/// Everything is the newest.
#[cfg(any(test, feature = "tooling"))]
fn current() -> String {
    let json = crate::fake::VERSIONS.replace("99.1.0", OWN_VERSION);
    let json = json.replace("2.6.7", "2.7.0");
    let json = json.replace("\"available\":true", "\"available\":false");
    json.replace("\"restart_needed\":true", "\"restart_needed\":false")
}

/// Neither GitHub nor npm answers, and one dungeon cannot be used.
#[cfg(any(test, feature = "tooling"))]
fn unreachable_sites() -> String {
    let error = |site: &str| {
        format!(
            "\"error\":\"{site} could not be reached. Check your internet connection and try again\""
        )
    };
    let json = crate::fake::VERSIONS
        .replace("\"newest\":\"99.1.0\",\"available\":true", "\"newest\":null,\"available\":null")
        .replace("v99.1.0\",\"error\":null", &format!("v99.1.0\",{}", error("GitHub")))
        .replace("\"available\":true", "\"available\":null")
        .replace("\"available\":false", "\"available\":null")
        .replace(
            "\"state\":\"stopped\",\"agents\":[{\"agent\":\"codex\",\"installed\":null,\"available\":null}],\n      \"image_built\":\"2026-11-02T08:00:00Z\",\"restart_needed\":false,\"error\":null",
            "\"state\":null,\"agents\":[],\"image_built\":null,\"restart_needed\":null,\"error\":\"config.json cannot be read: EOF while parsing\"",
        );
    let mut json = json;
    for version in ["2.7.0", "2.1.358", "0.180.0"] {
        let newest = format!("\"newest\":\"{version}\",\"error\":null");
        json = json.replace(&newest, &format!("\"newest\":null,{}", error("npm")));
    }
    json
}

#[cfg(test)]
mod tests {
    use rune::Runtime;

    use super::*;
    use crate::app::testing::{app, runtime, says, settle, show};
    use crate::cli::Kind;
    use crate::fake::{Fake, Reply, VERSIONS};
    use crate::screens::Screen;

    const CHECK: &str = "update --check --json";

    fn open(fake: Fake) -> Runtime<App> {
        let mut runtime = runtime(app(fake));
        show(&mut runtime, Screen::Updates);
        runtime
    }

    fn press(runtime: &mut Runtime<App>, key: &str) {
        runtime.click(key);
        settle(runtime);
    }

    fn changes(runtime: &Runtime<App>) -> Vec<String> {
        let ran = runtime.state.fake().ran();
        ran.into_iter()
            .filter(|args| !args.ends_with("--json"))
            .collect()
    }

    #[test]
    fn it_looks_only_when_asked_and_after_a_change() {
        let mut runtime = runtime(app(Fake::new()));
        let count = |runtime: &Runtime<App>| runtime.state.fake().count(CHECK);
        assert_eq!(count(&runtime), 0);
        assert!(!runtime.state.updates.has_news());
        show(&mut runtime, Screen::Updates);
        for _ in 0..30 {
            runtime.frame(1.0);
        }
        assert_eq!(count(&runtime), 1);
        press(&mut runtime, "check-again");
        assert_eq!(count(&runtime), 2);
        press(&mut runtime, "update-agents-work");
        assert_eq!(count(&runtime), 3);
        // What happens elsewhere only makes the answer old.
        let task = Task {
            about: "work".into(),
            args: vec!["start".into()],
            asks: String::new(),
            doing: "Starting work".into(),
            done: "Started work.".into(),
        };
        runtime.update(|app, tx| job::start(app, task, tx));
        settle(&mut runtime);
        assert_eq!(count(&runtime), 3);
        assert!(says(&runtime).contains("This may be out of date"));
        press(&mut runtime, "check-again");
        assert_eq!(count(&runtime), 4);
        assert!(!says(&runtime).contains("This may be out of date"));
        show(&mut runtime, Screen::Dungeons);
        assert_eq!(count(&runtime), 4);
        // The mark in the sidebar stays.
        let names = runtime.elements().into_iter();
        let mut names = names.filter_map(|element| element.label);
        assert!(names.any(|name| name == "Updates, new versions found"));
        runtime.update(|app, _| app.computer_changed());
        assert!(!runtime.state.updates.has_news());
    }

    /// Choose `what` in the menu of a dungeon.
    fn pick(runtime: &mut Runtime<App>, name: &str, what: &str) {
        press(runtime, &format!("more-{name}"));
        press(runtime, &format!("{what}-{name}"));
    }

    #[test]
    fn each_button_runs_its_own_command() {
        let mut runtime = open(Fake::new());
        let shown = says(&runtime);
        for words in [
            &format!("Dungeon {OWN_VERSION} \u{2192} 99.1.0"),
            "OpenCode 2.6.7 \u{2192} 2.7.0 \u{b7} Claude Code 2.1.358 \u{b7} System image built",
            "only while it runs",
            "Not started yet",
            "takes minutes and does. Logins, sessions and files are kept.",
        ] {
            assert!(shown.contains(words), "{words}: {shown}");
        }
        // Dungeon builds the last one when it starts.
        for key in ["update-agents-scratch", "restart-scratch", "more-new"] {
            assert!(runtime.find(key).is_none(), "{key}");
        }
        press(&mut runtime, "update-own");
        press(&mut runtime, "update-agents-work");
        for (name, what) in [
            ("work", "update-all"),
            ("work", "restart"),
            ("scratch", "update-agents"),
            ("scratch", "update-all"),
            ("scratch", "update-system"),
        ] {
            pick(&mut runtime, name, what);
        }
        let wanted = [
            "update self",
            "--dungeon=work update agent opencode",
            "--dungeon=work update",
            "--dungeon=work reload",
            "--dungeon=scratch update agent codex",
            "--dungeon=scratch update",
            "--dungeon=scratch update system",
        ];
        assert_eq!(changes(&runtime), wanted);
    }

    #[test]
    fn a_new_image_alone_asks_before_it_applies_changes_that_wait() {
        let mut runtime = open(Fake::new());
        pick(&mut runtime, "work", "update-system");
        assert!(says(&runtime).contains("changes that wait for a restart apply too"));
        press(&mut runtime, "question-refuse");
        assert!(changes(&runtime).is_empty());
        pick(&mut runtime, "work", "update-system");
        press(&mut runtime, "question-agree");
        assert_eq!(changes(&runtime), ["--dungeon=work update system"]);
    }

    #[test]
    fn a_restart_has_the_button_when_no_agent_is_new() {
        let json = VERSIONS.replace("2.6.7\",\"available\":true", "2.7.0\",\"available\":false");
        let mut runtime = open(Fake::new().answers(CHECK, &json));
        press(&mut runtime, "restart-work");
        assert_eq!(changes(&runtime), ["--dungeon=work reload"]);
    }

    #[test]
    fn work_that_would_stop_is_asked_about_and_a_no_is_told() {
        let script = vec![
            Reply::Line(
                "warning: Work is still running in the dungeon and would be stopped:".into(),
            ),
            Reply::Line("  - claude".into()),
            Reply::Ask(Kind::Loss, "stop this work and restart the dungeon"),
            Reply::Error("cancelled; the dungeon keeps running as before".into()),
        ];
        for (what, title) in [
            ("update-all", "Update and restart \u{201c}scratch\u{201d}"),
            (
                "update-system",
                "Update the system image of \u{201c}scratch\u{201d} and restart it",
            ),
        ] {
            let mut runtime = open(Fake::new().on("update", script.clone(), 0));
            pick(&mut runtime, "scratch", what);
            let shown = says(&runtime);
            assert!(
                shown.contains(title) && shown.contains("- claude"),
                "{shown}"
            );
            press(&mut runtime, "question-refuse");
            assert!(says(&runtime).contains("keeps running as before"));
        }
    }

    #[test]
    fn whats_new_opens_only_dungeons_own_page() {
        let mut runtime = open(Fake::new());
        press(&mut runtime, "whats-new");
        let wanted = format!("{NOTES}tag/v99.1.0");
        assert_eq!(runtime.take_url_requests(), [wanted]);
        let elsewhere = VERSIONS.replace("https://github.com/", "https://github.com.evil/");
        let runtime = open(Fake::new().answers(CHECK, &elsewhere));
        assert!(runtime.find("whats-new").is_none());
    }

    #[test]
    fn a_source_install_is_rebuilt_and_another_one_is_updated_by_hand() {
        let source = VERSIONS
            .replacen("\"available\":true", "\"available\":null", 1)
            .replace("\"release\"", "\"source\"");
        let mut runtime = open(Fake::new().answers(CHECK, &source));
        let shown = says(&runtime);
        assert!(
            shown.contains("Built from source. The newest release is 99.1.0."),
            "{shown}"
        );
        assert!(shown.contains("Rebuild from your checkout"), "{shown}");
        press(&mut runtime, "update-own");
        assert_eq!(changes(&runtime), ["update self"]);

        let other = VERSIONS.replace(
            "\"release\",\"can_update\":true",
            "\"other\",\"can_update\":false",
        );
        let runtime = open(Fake::new().answers(CHECK, &other));
        assert!(runtime.find("update-own").is_none());
        assert!(says(&runtime).contains("as you did before"));
    }

    #[test]
    fn errors_are_told_where_they_belong_and_the_rest_stays() {
        let runtime = open(Fake::new().answers(CHECK, &unreachable_sites()));
        let shown = says(&runtime);
        for words in [
            "GitHub could not be reached",
            "npm could not be reached",
            "OpenCode 2.6.7",
            "config.json cannot be read",
            "Not everything could be checked",
        ] {
            assert!(shown.contains(words), "{words}: {shown}");
        }
        assert!(!shown.contains("up to date"));
        assert!(runtime.find("update-own").is_none());
        assert!(runtime.find("more-scratch").is_none());
    }

    #[test]
    fn a_failed_check_keeps_the_last_answer() {
        let mut runtime = open(Fake::new());
        runtime.update(|app, _| {
            app.updates.problem = Some(Problem::TooOld);
        });
        settle(&mut runtime);
        let shown = says(&runtime);
        assert!(
            shown.contains("too old for this app") && shown.contains("2.6.7"),
            "{shown}"
        );
        let broken = open(Fake::new().answers(CHECK, "{}"));
        assert!(says(&broken).contains("cannot read"));
    }

    #[test]
    fn nothing_new_is_one_calm_line() {
        let runtime = open(Fake::new().answers(CHECK, &current()));
        let shown = says(&runtime);
        assert!(shown.contains("Everything is up to date"), "{shown}");
        for words in ["available", "This app", "wait for", "\u{2192}"] {
            assert!(!shown.contains(words), "{words}: {shown}");
        }
        assert!(!runtime.state.updates.has_news());
    }

    #[test]
    fn an_app_of_another_version_says_so_and_restarts_once_it_is_replaced() {
        let newer = VERSIONS.replace(
            &format!("\"installed\":\"{OWN_VERSION}\",\"newest\":\"99.1.0\",\"available\":true"),
            "\"installed\":\"99.1.0\",\"newest\":\"99.1.0\",\"available\":false",
        );
        let hang = Fake::new()
            .answers(CHECK, &newer)
            .on("reload", vec![Reply::Hang], 0);
        let mut runtime = open(hang);
        assert!(says(&runtime).contains("made for each other at the same version"));
        assert!(runtime.find("restart-app").is_none());
        runtime.update(|app, _| app.updates.replaced = Some("99.1.0".into()));
        settle(&mut runtime);
        assert!(runtime.find("restart-app").is_some());
        // Not while something works.
        pick(&mut runtime, "work", "restart");
        assert!(says(&runtime).contains("once its work here is done"));
    }

    #[test]
    fn the_app_does_not_restart_while_settings_are_saved() {
        let hang = Fake::new().on("set", vec![Reply::Hang], 0);
        let mut runtime = open(hang);
        runtime.update(|app, tx| {
            app.program = Some("/no/such/app".into());
            let of = crate::screens::settings::state::Of::Every;
            let place = crate::screens::settings::state::Place::new(app, of, "image").unwrap();
            crate::screens::settings::state::set(app, place, "x", "x".into());
            restart_app(app, tx);
            assert!(app.problem.is_none());
            app.settings = Default::default();
            restart_app(app, tx);
            assert!(app.problem.is_some());
        });
    }

    #[cfg(unix)]
    #[test]
    fn the_replaced_app_is_asked_for_its_version() {
        let folder = tempfile::tempdir().unwrap();
        let new = crate::fake::script(folder.path(), "dungeon-gui", "echo dungeon-gui 9.1.0");
        assert_eq!(version_of(&new).as_deref(), Some("9.1.0"));
        let other = crate::fake::script(folder.path(), "other", "echo something else");
        assert_eq!(version_of(&other), None);
        assert_eq!(version_of(Path::new("/no/such/app")), None);
    }

    #[test]
    fn the_age_of_an_image_is_in_words() {
        // 2027-01-01.
        let today = 20_819;
        for (time, words) in [
            ("2027-01-02T00:00:00Z", Some("today")),
            ("2027-01-01T00:00:00Z", Some("today")),
            ("2026-12-31T23:59:59.5Z", Some("yesterday")),
            ("2026-12-02T08:00:00Z", Some("30 days ago")),
            ("2026-02-28", Some("10 months ago")),
            ("2024-02-29", Some("2 years ago")),
            ("2026-13-01", None),
            ("\u{1b}[31m2026-12-01", None),
            ("", None),
        ] {
            assert_eq!(age(time, today).as_deref(), words, "{time}");
        }
    }
}
