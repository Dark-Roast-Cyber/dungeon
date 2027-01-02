//! A new dungeon: a form, and then its commands one after the other. Dungeon asks its own
//! questions on the way, such as whether to share a folder.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rune::{El, TextEdit, Tx, col, row, text};
use rune_kit::{Checkbox, IconButton, IconButtonVariant, Kit, SegmentedControl, glyphs};
use serde::Deserialize;
use serde_json::Value;

use crate::app::App;
use crate::cli::{Printed, Problem};
use crate::dungeon::{self, Dungeon};
use crate::job::{self, Next, Sequence, Step, Then};
use crate::look::{EDGE, FIELD, GAP, HAIR, NEAR, TIGHT};
use crate::screens::Screen;
use crate::ui::{self, Look};

pub const TITLE: &str = "New dungeon";

/// As `dungeon update agent` names them.
const AGENTS: [&str; 3] = ["opencode", "claude", "codex"];
const INTERNET: &str = "network.internet";
const NETWORK: [&str; 3] = ["network.localhost", "network.local_network", INTERNET];
/// Each with the option of `init` that turns it on.
const LIMITS: [(&str, &str); 2] = [
    ("limits.git_guard", "--git-guard"),
    ("limits.no_nested_containers", "--no-nested-containers"),
];
const PROCESSES: &str = "limits.pids_limit";
/// The width of a field for a number.
const SHORT: f32 = 120.0;
/// The fewest that Dungeon takes.
const LEAST_PROCESSES: u32 = 64;

pub struct State {
    name: TextEdit,
    folders: Vec<Folder>,
    /// None until the user changes them: then the default agent is chosen.
    agents: Option<Vec<&'static str>>,
    /// "More options" is open.
    more: bool,
    /// By key of the setting, those the user flipped.
    switches: BTreeMap<&'static str, bool>,
    processes: TextEdit,
    engine: Engine,
    image: TextEdit,
    port: TextEdit,
    /// Show what is wrong: the user has pressed Create.
    tried: bool,
    config: Option<Result<Config, Problem>>,
    /// The dungeon whose commands run or have stopped.
    creating: Option<String>,
}

struct Folder {
    id: u32,
    path: TextEdit,
    access: Access,
}

impl Folder {
    fn new(id: u32) -> Self {
        let path = TextEdit::default();
        let access = Access::Edit;
        Self { id, path, access }
    }
}

/// What agents can do in a folder.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Access {
    Edit,
    Read,
    /// A safe copy. Dungeon makes one only to open an agent in it, so that comes last.
    Copy,
}

/// The ways to share a folder, each in words and what it means.
const ACCESS: [(Access, &str, &str); 3] = [
    (Access::Edit, "Edit it", "Agents edit your real files."),
    (
        Access::Read,
        "Only read it",
        "Agents can read your files, not change them.",
    ),
    (
        Access::Copy,
        "Work on a copy",
        "Your files stay as they are until you apply changes. The copy is made when an agent \
         opens, in a terminal.",
    ),
];

impl Default for State {
    fn default() -> Self {
        Self {
            name: TextEdit::default(),
            folders: vec![Folder::new(0)],
            agents: None,
            more: false,
            switches: BTreeMap::new(),
            processes: TextEdit::default(),
            engine: Engine::Auto,
            image: TextEdit::default(),
            port: TextEdit::default(),
            tried: false,
            config: None,
            creating: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Engine {
    Auto,
    Podman,
    Docker,
}

/// What this needs of `config --json`.
#[derive(Deserialize)]
struct Config {
    error: Option<String>,
    settings: Vec<Setting>,
    dungeons: Vec<Own>,
}

#[derive(Deserialize)]
struct Setting {
    key: String,
    effective: Value,
    title: String,
    help: String,
}

/// The settings file can name a dungeon that does not exist yet.
#[derive(Deserialize)]
struct Own {
    name: String,
    settings: Vec<OfOwn>,
}

#[derive(Deserialize)]
struct OfOwn {
    key: String,
    effective: Value,
}

/// Runs when the screen is opened, and after each step.
pub fn load(app: &mut App) {
    let creating = app.create.creating.clone();
    let job = creating.as_ref().and_then(|name| job::of(app, name));
    // From here on the dungeon exists, so the form is for the next one.
    if job.is_some_and(|job| job.steps_done() > 0) {
        app.create = State {
            creating,
            ..State::default()
        };
    }
    app.read(&["config", "--json"], |app, config, _| {
        app.create.config = Some(config);
    });
}

impl State {
    fn config(&self) -> Option<&Config> {
        self.config.as_ref()?.as_ref().ok()
    }

    fn setting(&self, key: &str) -> Option<&Setting> {
        let mut settings = self.config()?.settings.iter();
        settings.find(|setting| setting.key == key)
    }

    /// What the settings file gives the new dungeon, before the user flips anything.
    fn usual(&self, key: &str) -> Option<&Value> {
        let name = self.name.text.trim();
        let mut own = self.config()?.dungeons.iter();
        let own = own.find(|own| own.name == name);
        let own = own.and_then(|own| own.settings.iter().find(|setting| setting.key == key));
        let value = own.map(|setting| &setting.effective);
        value.or_else(|| Some(&self.setting(key)?.effective))
    }

    fn usually_on(&self, key: &str) -> Option<bool> {
        self.usual(key)?.as_bool()
    }

    fn is_on(&self, key: &str) -> Option<bool> {
        let flipped = self.switches.get(key).copied();
        flipped.or_else(|| self.usually_on(key))
    }

    /// In the order of [`AGENTS`]. The user's own unless changed; without one, the first, as
    /// Dungeon proposes.
    fn agents(&self) -> Vec<&'static str> {
        if let Some(agents) = &self.agents {
            return agents.clone();
        }
        let agent = self.setting("agent").and_then(|s| s.effective.as_str());
        let more = self.setting("agents").and_then(|s| s.effective.as_array());
        let more = more.into_iter().flatten().filter_map(Value::as_str);
        let wanted: Vec<&str> = more.chain(agent).collect();
        let known = AGENTS.into_iter().filter(|agent| wanted.contains(agent));
        let known: Vec<&str> = known.collect();
        if known.is_empty() {
            vec![AGENTS[0]]
        } else {
            known
        }
    }

    /// The one that opens first.
    fn first_agent(&self) -> Option<&'static str> {
        let agents = self.agents();
        let usual = self.setting("agent").and_then(|s| s.effective.as_str());
        let usual = agents.iter().find(|agent| Some(**agent) == usual);
        usual.or(agents.first()).copied()
    }
}

/// Where something is wrong in the form.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Field {
    Name,
    Folder(u32),
    Internet,
    Processes,
    Engine,
    Image,
    Port,
}

impl Field {
    /// The key of its control.
    fn key(self) -> String {
        match self {
            Self::Name => "create-name".into(),
            Self::Folder(id) => format!("create-folder-{id}"),
            Self::Internet => INTERNET.into(),
            Self::Processes => "create-processes".into(),
            Self::Engine => "create-engine".into(),
            Self::Image => "create-image".into(),
            Self::Port => "create-port".into(),
        }
    }
}

/// As `validate_name` in Dungeon's `src/env.rs`, and not one that exists.
fn check_name(name: &str, dungeons: &[Dungeon]) -> Result<(), String> {
    let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
    if name.is_empty() {
        return Err("Give it a name, such as work.".into());
    }
    if name.len() > 32 || !name.starts_with(plain) || !name.chars().all(|c| plain(c) || c == '-') {
        return Err(
            "Use up to 32 lowercase letters, digits and dashes, and no dash at the start.".into(),
        );
    }
    if dungeons.iter().any(|dungeon| dungeon.name == name) {
        return Err(format!("You already have a dungeon {name}."));
    }
    Ok(())
}

/// As `validate_image` in Dungeon's `src/env.rs`.
fn is_image(image: &str) -> bool {
    let known = |c: char| c.is_ascii_alphanumeric() || "./:@_-".contains(c);
    image.len() <= 255 && !image.starts_with('-') && image.chars().all(known)
}

/// Whether the last step can make this safe `copy`: it opens one agent in the `first` one.
fn check_copy(
    app: &App,
    shares: &[(String, Access)],
    (copy, _): &(String, Access),
    first: Option<&String>,
) -> Result<(), String> {
    if app.create.agents().is_empty() {
        return Err("A copy is made when an agent opens in it, so choose an agent below.".into());
    }
    if first != Some(copy) {
        return Err("One copy can be made here. Make others once the dungeon exists.".into());
    }
    // Dungeon refuses it: agents reach the real files.
    let real = |(path, access): &&(String, Access)| {
        *access != Access::Copy && Path::new(copy).starts_with(path)
    };
    match shares.iter().find(real) {
        Some((path, _)) => {
            let shared = app.tilde(Path::new(path));
            Err(format!("Agents already see this folder, in {shared}."))
        }
        None => Ok(()),
    }
}

/// The commands for what is in the form, or everything that is wrong with it.
fn plan(app: &App) -> Result<Sequence, Vec<(Field, String)>> {
    let state = &app.create;
    let name = state.name.text.trim();
    let mut wrong = Vec::new();
    if let Err(why) = check_name(name, &app.list) {
        wrong.push((Field::Name, why));
    }

    let mut shares: Vec<(String, Access)> = Vec::new();
    let mut ids = Vec::new();
    for folder in &state.folders {
        if folder.path.text.trim().is_empty() {
            continue;
        }
        match app.typed_folder(&folder.path.text) {
            Ok(path) if shares.iter().any(|(other, _)| *other == path) => {
                wrong.push((
                    Field::Folder(folder.id),
                    "This folder is here twice.".into(),
                ));
            }
            Ok(path) => {
                shares.push((path, folder.access));
                ids.push(folder.id);
            }
            Err(why) => wrong.push((Field::Folder(folder.id), why)),
        }
    }
    let is_copy = |(_, access): &&(String, Access)| *access == Access::Copy;
    let copy = shares.iter().find(is_copy).map(|(path, _)| path.clone());
    for (at, share) in shares
        .iter()
        .enumerate()
        .filter(|(_, share)| is_copy(share))
    {
        if let Err(why) = check_copy(app, &shares, share, copy.as_ref()) {
            wrong.push((Field::Folder(ids[at]), why));
        }
    }

    let agents = state.agents();
    if !agents.is_empty() && state.is_on(INTERNET) == Some(false) {
        let why = "Agents are installed from the internet. Leave it on for now and turn it off \
                   later, or choose no agents.";
        wrong.push((Field::Internet, why.into()));
    }
    // With automatic, only Podman is asked for: Docker would refuse once the dungeon exists.
    let is_limited = NETWORK.iter().any(|key| state.is_on(key) == Some(false));
    let engine = match state.engine {
        Engine::Docker if is_limited => {
            let why = "Network limits need Podman.";
            wrong.push((Field::Engine, why.into()));
            None
        }
        Engine::Docker => Some("--engine=docker"),
        Engine::Auto if !is_limited => None,
        Engine::Auto | Engine::Podman => Some("--engine=podman"),
    };
    let processes = state.processes.text.trim();
    let most = processes.parse().ok();
    let most = most.filter(|most: &u32| *most >= LEAST_PROCESSES);
    if most.is_none() && !processes.is_empty() {
        let why = format!("Use a number from {LEAST_PROCESSES}, or leave it empty.");
        wrong.push((Field::Processes, why));
    }
    let image = state.image.text.trim();
    if !is_image(image) {
        let why = "This is not the name of an image, such as localhost/my-dungeon:dev.";
        wrong.push((Field::Image, why.into()));
    }
    let port = state.port.text.trim();
    let number = port.parse::<u16>().ok().filter(|port| *port >= 1024);
    if number.is_none() && !port.is_empty() {
        let why = "Use a number from 1024 to 65535.";
        wrong.push((Field::Port, why.into()));
    }
    let mut others = app.list.iter().filter(|other| other.ssh_port == number);
    if let (Some(_), Some(other)) = (number, others.next()) {
        let why = format!("{} uses this port.", ui::line(&other.name));
        wrong.push((Field::Port, why));
    }
    if !wrong.is_empty() {
        return Err(wrong);
    }

    let step = |args: Vec<String>, asks: String, doing: String, done: String| Step {
        args,
        asks,
        doing,
        done,
    };
    let mut init = vec!["init".to_owned()];
    init.extend(engine.map(String::from));
    if !image.is_empty() {
        init.push(format!("--image={image}"));
    }
    init.extend(number.map(|port| format!("--ssh-port={port}")));
    init.extend(most.map(|most| format!("--pids-limit={most}")));
    let mut settings = Vec::new();
    let changed = |key: &str| {
        let chosen = state.switches.get(key).copied();
        chosen.filter(|chosen| Some(*chosen) != state.usually_on(key))
    };
    for (key, option) in LIMITS {
        match changed(key) {
            // `init` sets it before the dungeon exists.
            Some(true) => init.push(option.into()),
            Some(false) => settings.push((key, false)),
            None => {}
        }
    }
    for key in NETWORK {
        settings.extend(changed(key).map(|on| (key, on)));
    }
    let mut steps = vec![step(
        init,
        format!("Create \u{201c}{name}\u{201d}?"),
        format!("Creating {name}"),
        format!("Created {name}"),
    )];
    for (key, on) in settings {
        let title = state.setting(key).map_or(key, |setting| &setting.title);
        let on = if on { "on" } else { "off" };
        steps.push(step(
            ["config", "set", key, on].map(String::from).into(),
            format!("Change a setting of \u{201c}{name}\u{201d}?"),
            format!("Turning {on} \u{201c}{title}\u{201d}"),
            format!("Turned {on} \u{201c}{title}\u{201d}"),
        ));
    }
    for (path, access) in &shares {
        let shown = app.tilde(Path::new(path));
        let mut args = vec!["share".to_owned(), path.clone()];
        let access = match access {
            Access::Edit => "",
            Access::Read => {
                args.push("--read-only".into());
                ", read-only"
            }
            Access::Copy => continue,
        };
        steps.push(step(
            args,
            format!("Share {shown} with \u{201c}{name}\u{201d}?"),
            format!("Sharing {shown}{access}"),
            format!("Shared {shown}{access}"),
        ));
    }
    let called: Vec<String> = agents.iter().map(|agent| dungeon::agent(agent)).collect();
    let called = called.join(", ");
    // Either way this builds the system image, if there is none yet.
    steps.push(if agents.is_empty() {
        let (doing, done) = (format!("Starting {name}"), format!("Started {name}"));
        step(
            vec!["up".into()],
            format!("Start \u{201c}{name}\u{201d}?"),
            doing,
            done,
        )
    } else {
        let words = ["update", "agent"].into_iter().chain(agents);
        step(
            words.map(String::from).collect(),
            format!("Install {called} in \u{201c}{name}\u{201d}?"),
            format!("Starting {name} and installing {called}"),
            format!("Started {name} and installed {called}"),
        )
    });
    let next = state.first_agent().map(|agent| {
        let called = dungeon::agent(agent);
        let mut args = vec![format!("--dungeon={name}"), format!("--agent={agent}")];
        let mut about = format!("{called} opens in a terminal window.");
        if let Some(copy) = &copy {
            args.push("--safe".into());
            let shown = app.tilde(Path::new(copy));
            about = format!(
                "{called} opens in a terminal window, where Dungeon asks before it makes the \
                 safe copy of {shown}."
            );
        }
        about.push_str(" The first time, you sign in there.");
        let first = shares.first().map(|(path, _)| path);
        Next {
            about,
            action: format!("Open {called}"),
            args,
            folder: copy.as_ref().or(first).map(PathBuf::from),
        }
    });
    Ok(Sequence {
        about: name.into(),
        steps,
        done: format!("{name} is ready"),
        next,
        then: Then {
            run: Some(finished),
            ..Then::default()
        },
    })
}

#[cfg(test)]
pub fn fill_and_create(app: &mut App, name: &str, folder: &str, tx: &mut Tx) {
    app.create.name = TextEdit::new(name);
    app.create.folders[0].path = TextEdit::new(folder);
    create(app, tx);
}

fn create(app: &mut App, tx: &mut Tx) {
    app.create.tried = true;
    match plan(app) {
        Ok(sequence) => {
            app.create.creating = Some(sequence.about.clone());
            job::start_all(app, sequence, tx);
        }
        Err(wrong) => {
            let hidden =
                |(field, _): &(Field, String)| !matches!(field, Field::Name | Field::Folder(_));
            app.create.more |= wrong.iter().any(hidden);
            if let Some((field, _)) = wrong.first() {
                tx.focus_when_shown_and_reveal(field.key(), true);
            }
        }
    }
}

/// Go to the new dungeon, unless the user has gone elsewhere meanwhile.
fn finished(app: &mut App, name: &str, _: &Printed) {
    if app.create.creating.as_deref() != Some(name) {
        return;
    }
    app.create = State::default();
    if app.screen == Screen::Create {
        show(app, name);
    }
}

fn show(app: &mut App, name: &str) {
    app.dungeons.selected = Some(name.to_owned());
    app.open(Screen::Dungeons);
}

pub fn view(app: &App, k: &Kit) -> El {
    if app.cli.is_none() {
        return super::computers::welcome(app, k);
    }
    let creating = app.create.creating.as_deref();
    let creating = creating.filter(|name| job::of(app, name).is_some());
    let failed = job::without_page(app, k, creating);
    match creating {
        Some(name) => progress(app, k, name, failed),
        None => form(app, k, failed),
    }
}

/// `parts`: what comes first.
fn progress(app: &App, k: &Kit, name: &str, mut parts: Vec<El>) -> El {
    parts.extend(job::panel(app, k, name));
    if job::is_working(app, name) {
        let others = app.list.iter().filter(|dungeon| dungeon.name != name);
        let mut words = String::new();
        if is_first(others) {
            words.push_str(FIRST);
            words.push(' ');
        }
        words.push_str("Keep this window open. You can use the rest of it meanwhile.");
        parts.push(ui::note(k, words));
        return ui::page(k, "creating", parts);
    }
    let about = name.to_owned();
    let has_begun = job::of(app, name).is_some_and(|job| job.steps_done() > 0);
    if has_begun && app.list.iter().any(|dungeon| dungeon.name == name) {
        let words = format!("{name} exists already, with everything that is done above.");
        let words = ui::prose(k, words).grow(1.0).min_w(0.0);
        let go = ui::button(format!("Go to {name}"), Look::Plain);
        let go = go.on_press(move |app: &mut App, _: &mut Tx| {
            app.create = State::default();
            show(app, &about);
        });
        let go = go.build(k).key("create-show");
        parts.push(row().w_full().gap(GAP).center_y().child(words).child(go));
    } else {
        let back = ui::button("Back to the form", Look::Plain);
        let back = back.on_press(|app: &mut App, _: &mut Tx| app.create.creating = None);
        parts.push(row().child(back.build(k).key("create-back")));
    }
    ui::page(k, "creating", parts)
}

const FIRST: &str = "The first dungeon takes several minutes, because its system image is built.";

/// Whether none of `dungeons` was ever started: then there is no system image yet.
fn is_first<'a>(mut dungeons: impl Iterator<Item = &'a Dungeon>) -> bool {
    !dungeons.any(|dungeon| matches!(dungeon.state.as_deref(), Some("running" | "stopped")))
}

fn form(app: &App, k: &Kit, mut parts: Vec<El>) -> El {
    let state = &app.create;
    let wrong = match state.tried {
        true => plan(app).err().unwrap_or_default(),
        false => Vec::new(),
    };
    let wrong = |field: Field| {
        let mut wrong = wrong.iter();
        let why = wrong.find_map(|(at, why)| (*at == field).then_some(why.as_str()));
        why.map(|why| ui::mistake(k, why))
    };
    let problem = match &state.config {
        Some(Err(problem)) => Some(super::computers::explain(problem).1),
        Some(Ok(config)) => config.error.clone(),
        None => None,
    };
    if let Some(problem) = problem {
        let title = "Your settings cannot be read";
        parts.push(ui::banner(k, title, &problem, []).key("create-settings"));
    }
    let name = ui::field(k, "create-name", "Name", "work", &state.name, |app| {
        &mut app.create.name
    });
    let name = [Some(row().w_full().child(name)), wrong(Field::Name)];
    let more = ui::disclosure(k, "More options", state.more, |app, _| {
        app.create.more = !app.create.more;
    });
    let more = row().child(more.key("create-more"));
    let mut rows = vec![
        ui::form_row(k, "Name", "", name.into_iter().flatten()),
        folders(app, k, &wrong),
        ui::form_row(k, "Agents", "", [agents(state, k)]),
        ui::form_row(k, "", "", [more]).key("form-more"),
    ];
    if state.more {
        rows.extend(options(state, k, &wrong));
    }
    // Without the user's settings it would choose another agent than theirs.
    let go = ui::button("Create", Look::Main).disabled(state.config.is_none());
    let go = go.on_press(create).build(k).key("create-go");
    let mut go = row().w_full().gap(GAP).center_y().child(go);
    if is_first(app.list.iter()) {
        go = go.child(ui::note(k, FIRST).grow(1.0).min_w(0.0));
    }
    let go = ui::form_row(k, "", "", [go]).key("form-create");
    parts.push(col().w_full().child(ui::list(k, rows)).child(go));
    ui::page(k, "create", parts)
}

fn folders(app: &App, k: &Kit, wrong: &impl Fn(Field) -> Option<El>) -> El {
    let state = &app.create;
    let mut parts: Vec<El> = Vec::new();
    for folder in &state.folders {
        let id = folder.id;
        let key = Field::Folder(id).key();
        // An answer of the system's dialog can come after its row is gone.
        let path = ui::folder_field(app, k, &key, &folder.path, move |app| {
            let folders = &mut app.create.folders;
            let at = folders.iter().position(|folder| folder.id == id);
            let at = at.unwrap_or_else(|| {
                folders.push(Folder::new(id));
                folders.len() - 1
            });
            &mut folders[at].path
        });
        let chosen = ACCESS.iter().position(|(one, ..)| *one == folder.access);
        let access = SegmentedControl::new(&ACCESS.map(|(_, name, _)| name), chosen)
            .key(format!("create-access-{id}"))
            .label("What agents can do there")
            .fit()
            .on_pick(move |app: &mut App, at, _: &mut Tx| {
                let mut folders = app.create.folders.iter_mut();
                if let Some(folder) = folders.find(|folder| folder.id == id) {
                    folder.access = ACCESS[at].0;
                }
            });
        let mut line = row().w_full().justify_between().center_y();
        line = line.child(access.build(k));
        if state.folders.len() > 1 {
            let remove = IconButton::new(&glyphs::CLOSE).variant(IconButtonVariant::GhostMuted);
            let remove = remove.help("Remove this folder from the list");
            let remove = remove.on_press(move |app: &mut App, _: &mut Tx| {
                app.create.folders.retain(|folder| folder.id != id);
            });
            line = line.child(remove.build(k).key(format!("create-remove-{id}")));
        }
        let about = wrong(Field::Folder(id));
        let about = about.or_else(|| chosen.map(|at| ui::note(k, ACCESS[at].2)));
        let folder = col().w_full().gap(NEAR).child(path).child(line);
        parts.push(folder.children(about).pb(NEAR).key(format!("folder-{id}")));
    }
    let add = ui::button("Add another folder", Look::Plain);
    let add = add.on_press(|app: &mut App, tx: &mut Tx| {
        let ids = app.create.folders.iter().map(|folder| folder.id);
        let id = ids.max().map_or(0, |id| id + 1);
        app.create.folders.push(Folder::new(id));
        tx.focus_when_shown_and_reveal(Field::Folder(id).key(), true);
    });
    parts.push(row().child(add.build(k).key("create-add-folder")));
    ui::form_row(k, "Folders (optional)", "", parts)
}

fn agents(state: &State, k: &Kit) -> El {
    let chosen = state.agents();
    let boxes = AGENTS.into_iter().map(|agent| {
        let check = Checkbox::new(chosen.contains(&agent)).label(dungeon::agent(agent));
        let check = check.on_toggle(move |app: &mut App| {
            let mut chosen = app.create.agents();
            if chosen.contains(&agent) {
                chosen.retain(|other| *other != agent);
            } else {
                chosen.push(agent);
            }
            let all = AGENTS.into_iter().filter(|agent| chosen.contains(agent));
            app.create.agents = Some(all.collect());
        });
        check.build(k).key(format!("create-agent-{agent}"))
    });
    row().w_full().py(TIGHT).gap(EDGE).children(boxes)
}

fn options(state: &State, k: &Kit, wrong: &impl Fn(Field) -> Option<El>) -> Vec<El> {
    // What each does is told in Dungeon's own words.
    let switch = |key: &'static str| {
        let (setting, on) = (state.setting(key)?, state.is_on(key)?);
        let title = ui::line(&setting.title);
        let help = ui::caption(&title, &ui::line(&setting.help));
        let toggle = ui::toggle(k, key, &title, on, false, move |app: &mut App| {
            app.create.switches.insert(key, !on);
        });
        let title = text(title).font(k.ty.ui).color(k.c.text_base).wrap();
        let words = col().grow(1.0).min_w(0.0).gap(HAIR).child(title);
        let words = words.child(ui::note(k, help));
        let line = row().w_full().gap(GAP).child(words).child(toggle);
        let wrong = (key == INTERNET).then(|| wrong(Field::Internet)).flatten();
        Some(
            col()
                .w_full()
                .gap(TIGHT)
                .py(TIGHT)
                .child(line)
                .children(wrong),
        )
    };
    let mut rows = Vec::new();
    let network: Vec<El> = NETWORK.into_iter().filter_map(switch).collect();
    if !network.is_empty() {
        rows.push(ui::form_row(k, "What it can reach", "", network));
    }
    let limits: Vec<El> = LIMITS.iter().filter_map(|(key, _)| switch(key)).collect();
    if !limits.is_empty() {
        rows.push(ui::form_row(k, "Protection", "", limits));
    }

    // A control, and what is wrong with it or else what it is for.
    let option = |label: &str, width: f32, control: El, field: Field, about: &str| {
        let about = wrong(field).unwrap_or_else(|| ui::note(k, about));
        let control = row().w(k.text_size(width)).child(control);
        ui::form_row(k, label, "", [control, about])
    };
    if state.setting(PROCESSES).is_some() {
        let usual = state.usual(PROCESSES).and_then(Value::as_u64);
        let hint = usual.map_or_else(|| "Engine's own".into(), |most| most.to_string());
        let most = &state.processes;
        let most = ui::field(
            k,
            "create-processes",
            "Most processes",
            &hint,
            most,
            |app| &mut app.create.processes,
        );
        let about = "Programs and their threads at once, at least 64.";
        rows.push(option(
            "Most processes",
            SHORT,
            most,
            Field::Processes,
            about,
        ));
    }
    const ENGINES: [(Engine, &str); 3] = [
        (Engine::Auto, "Automatic"),
        (Engine::Podman, "Podman"),
        (Engine::Docker, "Docker"),
    ];
    let names = ENGINES.map(|(_, name)| name);
    let at = ENGINES.iter().position(|(one, _)| *one == state.engine);
    let engine = SegmentedControl::new(&names, at)
        .key("create-engine")
        .label("Container engine")
        .fit()
        .on_pick(|app: &mut App, at, _: &mut Tx| app.create.engine = ENGINES[at].0)
        .build(k);
    let about = "Automatic takes Podman if it works here, otherwise Docker.";
    rows.push(option(
        "Container engine",
        FIELD,
        engine,
        Field::Engine,
        about,
    ));
    let hint = state.setting("image").and_then(|s| s.effective.as_str());
    let hint = hint.map_or_else(|| "Dungeon's own".into(), ui::line);
    let image = ui::field(k, "create-image", "Image", &hint, &state.image, |app| {
        &mut app.create.image
    });
    let about = "One that you built from Dungeon's.";
    rows.push(option("System image", FIELD, image, Field::Image, about));
    let port = ui::field(
        k,
        "create-port",
        "SSH port",
        "Any free one",
        &state.port,
        |app| &mut app.create.port,
    );
    let about = "Apps reach the dungeon on this port.";
    rows.push(option("SSH port", SHORT, port, Field::Port, about));
    rows
}

#[cfg(feature = "tooling")]
pub enum Scene {
    More,
    /// A safe copy and a second folder, before Create.
    Copy,
    Wrong,
    Question,
    Working,
    Stopped,
    Done,
}

#[cfg(feature = "tooling")]
pub fn scene(app: &mut App, scene: Scene) {
    use crate::cli::Kind;
    use crate::fake::{Fake, LIST, Reply, STATUS, show};
    let line = |text: &str| Reply::Line(text.into());
    let question = vec![
        line("Share ~/src/app (read/write) with dungeon \"play\"."),
        line("warning: Agents edit your real files there, not a copy."),
        Reply::Ask(Kind::Confirm, "share it"),
        Reply::Error("cancelled; nothing changed".into()),
    ];
    let mut fake = Fake::new();
    if let Scene::Question = scene {
        fake = fake.on("share", question, 0);
    }
    if let Scene::Working = scene {
        let steps = vec![
            line("Building system image ..."),
            line("step 3/12  00:41"),
            Reply::Hang,
        ];
        fake = fake.on("update", steps, 0);
    }
    if let Scene::Stopped = scene {
        let output = vec![
            line("Installing claude ..."),
            line("npm error code ENOTFOUND"),
            line("npm error network This is a problem related to network connectivity."),
        ];
        fake = fake.on("update", output, 1);
    }
    if !matches!(scene, Scene::More | Scene::Copy | Scene::Wrong) {
        let folders = r#""folders":[{"path":"/home/me/src/app","name":"app","mode":"live"},
            {"path":"/home/me/src/docs","name":"docs","mode":"readonly"}],"agents":["claude"]"#;
        let new = LIST
            .replace("\"scratch\"", "\"play\"")
            .replace("\"folders\":[],\"agents\":[\"codex\"]", folders)
            .replace(
                "\"stopped\"",
                if let Scene::Done = scene {
                    "\"running\""
                } else {
                    "\"not started yet\""
                },
            );
        let status = STATUS
            .replace("\"name\":\"work\"", "\"name\":\"play\"")
            .replace("dungeon-work", "dungeon-play")
            .replacen("\"needed\":true", "\"needed\":false", 1);
        fake = fake.lists(Ok(&new));
        fake = fake.answers("--dungeon=play status --json", &status);
    }
    show(app, fake);
    app.open(Screen::Create);
    if let Scene::More = scene {
        app.create.more = true;
        return;
    }
    app.create.name = TextEdit::new("play");
    app.create.folders[0].path = TextEdit::new("~/src/app");
    if let Scene::Copy = scene {
        app.create.folders[0].access = Access::Copy;
        let mut second = Folder::new(1);
        second.path = TextEdit::new("/srv/docs");
        app.create.folders.push(second);
        return;
    }
    if let Scene::Wrong = scene {
        app.create.name = TextEdit::new("My Project");
        app.create.folders[0].path = TextEdit::new("src/app");
    } else {
        app.create.folders.push(Folder {
            id: 1,
            path: TextEdit::new("~/src/docs"),
            access: Access::Read,
        });
    }
    // After the settings have been read, as Create waits for them.
    app.ui().send(create);
}

#[cfg(test)]
mod tests {
    use rune::Runtime;

    use super::*;
    use crate::app::testing::{app, key_of_focus, launched, runtime, says, settle, show};
    use crate::cli::Kind;
    use crate::fake::{CONFIG, Fake, LIST, Reply};

    /// The commands that are not only for reading.
    fn changes(runtime: &Runtime<App>) -> Vec<String> {
        let ran = runtime.state.fake().ran();
        ran.into_iter()
            .filter(|args| !args.ends_with("--json"))
            .collect()
    }

    /// The form with a name and folders, and for each whether it is only to read.
    fn filled(fake: Fake, name: &str, folders: &[(&str, bool)]) -> Runtime<App> {
        let access = |read_only| {
            if read_only {
                Access::Read
            } else {
                Access::Edit
            }
        };
        let mut runtime = runtime(app(fake));
        show(&mut runtime, Screen::Create);
        runtime.update(|app, _| {
            app.create.name = TextEdit::new(name);
            let folders = folders
                .iter()
                .enumerate()
                .map(|(at, (path, read_only))| Folder {
                    id: at as u32,
                    path: TextEdit::new(*path),
                    access: access(*read_only),
                });
            app.create.folders = folders.collect();
        });
        settle(&mut runtime);
        runtime
    }

    fn press(runtime: &mut Runtime<App>, key: &str) {
        let shown = key.to_owned();
        runtime.update(|_, tx| tx.scroll_into_view(shown));
        settle(runtime);
        runtime.click(key);
        settle(runtime);
    }

    fn with_play() -> String {
        LIST.replace("\"scratch\"", "\"play\"")
    }

    const ASK: &[Reply] = &[Reply::Ask(Kind::Confirm, "share it")];
    /// Each share asks, and a no ends with Dungeon's words.
    fn asks() -> Fake {
        let mut script = ASK.to_vec();
        script.push(Reply::Error("cancelled; nothing changed".into()));
        Fake::new().on("share", script, 0)
    }

    #[test]
    fn only_a_name_is_needed_and_the_usual_agent_is_chosen() {
        let mut runtime = filled(Fake::new(), " play ", &[("", false)]);
        press(&mut runtime, "create-go");
        let wanted = ["--dungeon=play init", "--dungeon=play update agent claude"];
        assert_eq!(changes(&runtime), wanted);
    }

    #[test]
    fn everything_is_an_ordinary_command_in_this_order_and_nothing_is_agreed_to() {
        let mut runtime = filled(
            asks(),
            "play",
            &[("~/src/my app", false), ("/srv/docs", true)],
        );
        for key in [
            "create-more",
            "create-agent-opencode",
            "network.local_network",
            "limits.git_guard",
            "limits.no_nested_containers",
        ] {
            press(&mut runtime, key);
        }
        runtime.update(|app, _| {
            app.create.image = TextEdit::new("localhost/mine:dev");
            app.create.port = TextEdit::new("42999");
        });
        press(&mut runtime, "create-go");
        // Windows joins the home and the rest with its own separator.
        let slashes = |text: String| text.replace('\\', "/");
        assert_eq!(job::steps_told(&runtime).len(), 5);
        let now = slashes(job::steps_told(&runtime)[2].clone());
        assert_eq!(now, "Sharing ~/src/my app: now");
        runtime.state.fake().set_list(Ok(&with_play()));
        press(&mut runtime, "question-agree");
        press(&mut runtime, "question-agree");
        let wanted = [
            "--dungeon=play init --engine=podman --image=localhost/mine:dev --ssh-port=42999 \
             --git-guard --no-nested-containers",
            "--dungeon=play config set network.local_network off",
            "--dungeon=play share /home/me/src/my app",
            "--dungeon=play share /srv/docs --read-only",
            "--dungeon=play update agent opencode claude",
        ];
        let ran: Vec<String> = changes(&runtime).into_iter().map(slashes).collect();
        assert_eq!(ran, wanted);

        // Then the new dungeon, and what to do with it.
        assert_eq!(runtime.state.screen, Screen::Dungeons);
        assert_eq!(runtime.state.dungeons.selected.as_deref(), Some("play"));
        let shown = says(&runtime);
        assert!(shown.contains("play is ready"), "{shown}");
        assert!(shown.contains("Open Claude Code"), "{shown}");
        press(&mut runtime, "job-next");
        let launch = &launched(&runtime)[0];
        assert_eq!(launch.args, ["--dungeon=play", "--agent=claude"]);
        assert_eq!(launch.folder, Path::new("/home/me/src/my app"));
        show(&mut runtime, Screen::Create);
        assert!(runtime.state.create.name.text.is_empty());
    }

    #[test]
    fn what_cannot_work_is_told_before_anything_runs() {
        let long = "a".repeat(33);
        for (name, says_so) in [
            ("", "Give it a name"),
            ("Work", "lowercase letters"),
            ("-x", "no dash at the start"),
            ("a b", "lowercase letters"),
            (&long, "up to 32"),
            ("work", "You already have a dungeon work"),
        ] {
            let mut runtime = filled(Fake::new(), name, &[("~/a", false)]);
            press(&mut runtime, "create-go");
            let shown = says(&runtime);
            assert!(shown.contains(says_so), "{name}: {shown}");
            assert!(changes(&runtime).is_empty(), "{name}");
        }
        let mut runtime = filled(Fake::new(), "play", &[("src/a", false), ("/b", true)]);
        runtime.update(|app, _| {
            app.create.folders.push(Folder {
                id: 2,
                path: TextEdit::new("/b"),
                access: Access::Edit,
            });
            app.create.switches.insert(INTERNET, false);
            app.create.engine = Engine::Docker;
            app.create.image = TextEdit::new("--privileged");
            app.create.port = TextEdit::new("42022");
        });
        press(&mut runtime, "create-go");
        let wrong = plan(&runtime.state).err().unwrap();
        let fields: Vec<Field> = wrong.iter().map(|(field, _)| *field).collect();
        let wanted = [
            Field::Folder(0),
            Field::Folder(2),
            Field::Internet,
            Field::Engine,
            Field::Image,
            Field::Port,
        ];
        assert_eq!(fields, wanted);
        let shown = says(&runtime);
        for (_, why) in &wrong {
            assert!(shown.contains(why), "{why}: {shown}");
        }
        assert!(changes(&runtime).is_empty());
    }

    #[test]
    fn the_first_mistake_gets_the_focus() {
        let mut runtime = filled(Fake::new(), "", &[("", false)]);
        press(&mut runtime, "create-go");
        let focus = key_of_focus(&runtime);
        assert!(focus.is_some_and(|key| key != "create-go"));
    }

    #[test]
    fn a_no_stops_it_and_it_goes_on_from_there() {
        let mut runtime = filled(asks(), "play", &[("/a", false), ("/b", false)]);
        press(&mut runtime, "create-go");
        runtime.state.fake().set_list(Ok(&with_play()));
        press(&mut runtime, "question-agree");
        press(&mut runtime, "question-refuse");
        let before = changes(&runtime);
        assert_eq!(before.last().unwrap(), "--dungeon=play share /b");
        let shown = says(&runtime);
        for words in ["Cancelled; nothing changed", "play exists already"] {
            assert!(shown.contains(words), "{words}: {shown}");
        }
        let wanted = [
            "Created play: done",
            "Shared /a: done",
            "Sharing /b: not done",
            "Starting play and installing Claude Code: not done",
        ];
        assert_eq!(job::steps_told(&runtime), wanted);
        // It is there, with what was done.
        assert!(runtime.find("dungeon-play").is_some());
        press(&mut runtime, "job-again");
        press(&mut runtime, "question-agree");
        let after = changes(&runtime).split_off(before.len());
        let wanted = [
            "--dungeon=play share /b",
            "--dungeon=play update agent claude",
        ];
        assert_eq!(after, wanted);
        assert_eq!(runtime.state.screen, Screen::Dungeons);
    }

    #[test]
    fn a_failure_at_the_start_leads_back_to_the_form() {
        let error = vec![Reply::Error("no usable engine".into())];
        let mut runtime = filled(Fake::new().on("init", error, 1), "play", &[("/a", false)]);
        press(&mut runtime, "create-go");
        assert!(says(&runtime).contains("No usable engine"));
        assert_eq!(changes(&runtime), ["--dungeon=play init"]);
        press(&mut runtime, "create-back");
        assert_eq!(runtime.state.create.name.text, "play");
        assert_eq!(runtime.state.create.folders[0].path.text, "/a");
    }

    #[test]
    fn who_has_gone_elsewhere_stays_there() {
        let mut runtime = filled(asks(), "play", &[("/a", false)]);
        press(&mut runtime, "create-go");
        runtime.state.fake().set_list(Ok(&with_play()));
        runtime.update(|app, _| app.open(Screen::Settings));
        press(&mut runtime, "question-agree");
        assert_eq!(runtime.state.screen, Screen::Settings);
        show(&mut runtime, Screen::Create);
        assert!(runtime.find("create-name").is_some());
    }

    #[test]
    fn settings_that_already_apply_are_not_set_again() {
        // In general Git is guarded; for `play` the internet is off already.
        let config = CONFIG
            .replacen("\"effective\":false", "\"effective\":true", 1)
            .replace(
                "\"dungeons\":[]",
                r#""dungeons":[{"name":"play","exists":false,"settings":[
                    {"key":"network.internet","general":null,"own":false,"effective":false}]}]"#,
            );
        let fake = Fake::new().answers("config --json", &config);
        let mut runtime = filled(fake, "play", &[("", false)]);
        press(&mut runtime, "create-go");
        assert!(changes(&runtime).is_empty());
        for key in ["network.internet", "limits.git_guard"] {
            press(&mut runtime, key);
        }
        press(&mut runtime, "create-go");
        let wanted = [
            "--dungeon=play init",
            "--dungeon=play config set limits.git_guard off",
            "--dungeon=play config set network.internet on",
            "--dungeon=play update agent claude",
        ];
        assert_eq!(changes(&runtime), wanted);
    }

    #[test]
    fn folders_are_added_and_removed_and_a_late_answer_finds_its_own() {
        let mut runtime = filled(Fake::new(), "play", &[("/a", false)]);
        press(&mut runtime, "create-add-folder");
        runtime.update(|app, _| app.create.folders[1].path = TextEdit::new("/b"));
        press(&mut runtime, "create-remove-0");
        let folders = &runtime.state.create.folders;
        assert_eq!(folders.len(), 1);
        assert_eq!(folders[0].path.text, "/b");
        assert!(runtime.find("create-remove-1").is_none());
    }

    #[test]
    fn without_agents_it_is_only_started() {
        let mut runtime = filled(Fake::new(), "play", &[("", false)]);
        press(&mut runtime, "create-agent-claude");
        press(&mut runtime, "create-go");
        let wanted = ["--dungeon=play init", "--dungeon=play up"];
        assert_eq!(changes(&runtime), wanted);
    }

    #[test]
    fn a_limit_on_processes_is_set_before_it_exists() {
        for (typed, works) in [
            ("4096", true),
            (" 64 ", true),
            ("63", false),
            ("many", false),
        ] {
            let mut runtime = filled(Fake::new(), "play", &[("", false)]);
            runtime.update(|app, _| app.create.processes = TextEdit::new(typed));
            press(&mut runtime, "create-go");
            let limit = format!("--dungeon=play init --pids-limit={}", typed.trim());
            assert_eq!(changes(&runtime).first() == Some(&limit), works, "{typed}");
            let told = says(&runtime).contains("Use a number from 64");
            assert_eq!(told, !works, "{typed}");
        }
    }

    #[test]
    fn a_safe_copy_is_not_shared_and_is_made_when_the_agent_opens() {
        let folders = [("/srv/docs", true), ("~/src/app", false)];
        let mut runtime = filled(Fake::new(), "play", &folders);
        runtime.update(|app, _| app.create.folders[1].access = Access::Copy);
        runtime.state.fake().set_list(Ok(&with_play()));
        press(&mut runtime, "create-go");
        let wanted = [
            "--dungeon=play init",
            "--dungeon=play share /srv/docs --read-only",
            "--dungeon=play update agent claude",
        ];
        assert_eq!(changes(&runtime), wanted);
        assert!(says(&runtime).contains("asks before it makes the safe copy"));
        press(&mut runtime, "job-next");
        let launch = &launched(&runtime)[0];
        let wanted = ["--dungeon=play", "--agent=claude", "--safe"];
        assert_eq!(launch.args, wanted);
        assert!(launch.folder.ends_with("src/app"));
    }

    #[test]
    fn a_copy_that_dungeon_could_not_make_is_told_before_anything_runs() {
        let copies = |folders: &[(&str, Access)], agents: bool| {
            let mut app = app(Fake::new());
            app.create.name = TextEdit::new("play");
            let folders = folders.iter().enumerate();
            let folders = folders.map(|(id, (path, access))| Folder {
                id: id as u32,
                path: TextEdit::new(*path),
                access: *access,
            });
            app.create.folders = folders.collect();
            app.create.agents = (!agents).then(Vec::new);
            plan(&app).err().unwrap_or_default()
        };
        let (edit, copy) = (Access::Edit, Access::Copy);
        for (folders, agents, at, says) in [
            (vec![("/a", copy)], false, 0, "choose an agent"),
            (vec![("/a", copy), ("/b", copy)], true, 1, "One copy"),
            (
                vec![("/a", edit), ("/a/b", copy)],
                true,
                1,
                "see this folder",
            ),
        ] {
            let wrong = copies(&folders, agents);
            assert_eq!(wrong.len(), 1, "{wrong:?}");
            assert_eq!(wrong[0].0, Field::Folder(at));
            assert!(wrong[0].1.contains(says), "{wrong:?}");
        }
        assert!(copies(&[("/a", edit), ("/ab", copy)], true).is_empty());
    }

    #[test]
    fn that_it_takes_long_is_told_for_the_first() {
        for (list, told) in [("[]", true), (LIST, false)] {
            let mut runtime = runtime(app(Fake::new().lists(Ok(list))));
            show(&mut runtime, Screen::Create);
            let shown = says(&runtime);
            assert_eq!(shown.contains("takes several minutes"), told, "{shown}");
        }
    }

    #[test]
    fn tab_goes_through_the_form_from_top_to_bottom() {
        let mut runtime = filled(Fake::new(), "play", &[("", false)]);
        runtime.update(|_, tx| tx.focus("create-folder-0-choose", true));
        settle(&mut runtime);
        let mut keys = Vec::new();
        for _ in 0..8 {
            keys.extend(key_of_focus(&runtime));
            runtime.key(rune::Key::Tab.into());
            settle(&mut runtime);
        }
        let at = |key: &str| keys.iter().position(|other| other == key);
        let wanted = [
            "create-folder-0-choose",
            "create-add-folder",
            "create-agent-opencode",
            "create-agent-claude",
            "create-agent-codex",
            "create-more",
            "create-go",
        ];
        let found: Vec<_> = wanted.iter().map(|key| at(key)).collect();
        assert!(found.iter().all(Option::is_some), "{keys:?}");
        assert!(found.is_sorted(), "{keys:?}");
    }
}
