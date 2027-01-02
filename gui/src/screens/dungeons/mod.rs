//! Your dungeons: their rows in the sidebar, and the page of the chosen one, which has a tab for
//! each thing people come for:
//!
//! | To change | Look in |
//! | --- | --- |
//! | What is known about the dungeon, and when it is read | `facts.rs` |
//! | Shared folders, opening an agent or a shell | `folders.rs` |
//! | What changed in a safe copy, applying and deleting it | `changes.rs` |
//! | VS Code, running a command, previewing a web app | `run.rs` |
//! | Charts of what it uses | `usage.rs` |
//! | Signing in, installing and updating agents | `agents.rs` |
//! | The user's OpenCode settings in the dungeon | `opencode.rs` |
//! | Desktop apps and other computers | `connect.rs` |
//! | SSH values, configuration and keys | `ssh.rs` |
//! | Limits, deleting | `details.rs` |
//! | The check for problems | `check.rs` |
//! | What it keeps on disk | `disk.rs` |
//! | Starting, stopping, changes that wait | here |

mod agents;
mod changes;
mod check;
mod connect;
mod details;
mod disk;
mod facts;
pub(crate) mod folders;
mod opencode;
mod run;
mod ssh;
mod usage;

use std::rc::Rc;

use rune::{El, Tx, col, row, text};
use rune_kit::shell::{SidebarRow, Toolbar};
use rune_kit::{Callout, Kit, Loader, Menu, MenuItem, Placement, SegmentedControl, SegmentedLook};

use crate::app::App;
use crate::dungeon::Dungeon;
use crate::job::{self, Task};
use crate::look::{EDGE, HAIR, INSET, NEAR, SIDEBAR_ROW, TIGHT};
use crate::screens::Screen;
use crate::ui::{self, Confirm, Look};

#[derive(Default)]
pub struct State {
    /// By name: a dungeon that goes away must not make a button act on another one.
    pub selected: Option<String>,
    /// The agent to open, when there are several.
    pub agent: Option<String>,
    page: Page,
    usage: usage::State,
    disk: disk::State,
    /// Counts what was asked about dungeons.
    turn: u32,
}

/// What the page of one dungeon shows. Another dungeon starts with a new one.
#[derive(Default)]
struct Page {
    name: String,
    reading: facts::Reading,
    tab: Tab,
    /// The folder whose menu is open, by [`folders::id`]: the list can change below it.
    menu: Option<String>,
    form: folders::Form,
    /// The safe copy whose changes are shown.
    changes: Option<changes::Changes>,
    /// It shows below the folders, where that for sharing one does.
    run: run::Form,
    guide: Option<connect::Guide>,
    opencode: opencode::State,
    ssh: ssh::State,
    /// What the check for problems said.
    checked: Option<check::Checked>,
}

/// A part of the page.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
enum Tab {
    #[default]
    Work,
    Agents,
    Connect,
    Details,
}

const TABS: [(Tab, &str); 4] = [
    (Tab::Work, "Folders"),
    (Tab::Agents, "Agents"),
    (Tab::Connect, "Connect"),
    (Tab::Details, "Details"),
];

impl Page {
    /// A command has ended: what was printed before it can be wrong.
    fn changed(&mut self) {
        self.checked = None;
        self.ssh.changed();
    }

    /// Whether a form is open, which has the main button then.
    fn asks(&self, dungeon: &Dungeon) -> bool {
        match self.tab {
            Tab::Work => self.form.open || self.run.is_open(dungeon),
            Tab::Agents => self.opencode.asks(),
            Tab::Connect => self.ssh.asks(),
            Tab::Details => false,
        }
    }
}

impl State {
    fn next_turn(&mut self) -> u32 {
        self.turn += 1;
        self.turn
    }

    /// The list was read. The first time, show the first dungeon.
    pub fn listed(&mut self, dungeons: &[Dungeon], first: bool) {
        if self.selected.is_none() && first {
            self.selected = dungeons.first().map(|dungeon| dungeon.name.clone());
        }
    }
}

/// The screen was opened, a command has ended or the user asks: read about the chosen dungeon.
pub fn load(app: &mut App) {
    let every = App::reads_every(app.is_remote());
    app.dungeons.usage.resumed(every);
    app.dungeons.disk.changed();
    let Some(name) = app.dungeons.selected.clone() else {
        return;
    };
    if app.dungeons.page.name != name {
        app.dungeons.page = Page {
            name: name.clone(),
            ..Page::default()
        };
    }
    app.dungeons.page.changed();
    // It may have been deleted.
    if !app.ready || app.list.iter().any(|dungeon| dungeon.name == name) {
        facts::read(app);
        changes::read_again(app);
        if app.dungeons.page.tab == Tab::Details {
            disk::read(app, &name);
        }
    }
}

/// The list was read, which happens every few seconds.
pub fn list_read(app: &mut App) {
    let Some(dungeon) = selected(app) else {
        return;
    };
    let page = &app.dungeons.page;
    let running = dungeon.is_running().then(|| dungeon.name.clone());
    if page.name != dungeon.name || page.reading.is_old(dungeon) {
        load(app);
    }
    if let Some(name) = running.filter(|_| app.dungeons.page.tab == Tab::Work) {
        usage::read(app, &name);
    }
}

fn selected(app: &App) -> Option<&Dungeon> {
    let name = app.dungeons.selected.as_ref()?;
    app.list.iter().find(|dungeon| dungeon.name == *name)
}

pub fn title(app: &App) -> String {
    selected(app).map_or_else(|| "Dungeons".into(), |dungeon| ui::line(&dungeon.name))
}

pub fn sidebar(app: &App, k: &Kit) -> Vec<El> {
    let rows = app.list.iter().take(ui::MOST).map(|dungeon| {
        let name = dungeon.name.clone();
        let chosen =
            app.screen == Screen::Dungeons && app.dungeons.selected.as_ref() == Some(&name);
        let waiting = dungeon.needs_restart();
        let status = if waiting {
            "Restart needed".to_owned()
        } else {
            dungeon.status()
        };
        let label = format!("{}, {}", ui::line(&name), ui::line(&status));
        let key = format!("dungeon-{name}");
        let mut row = SidebarRow::new(ui::line(&name))
            .avatar(ui::dot(k, dungeon))
            .height(k.text_size(SIDEBAR_ROW))
            .selected(chosen)
            .on_select(move |app: &mut App, _: &mut Tx| {
                app.dungeons.selected = Some(name.clone());
                app.open(Screen::Dungeons);
            });
        if job::is_working(app, &dungeon.name) {
            row = row.trailing(Loader::new().build(k));
        } else if waiting || dungeon.state.is_none() {
            // The dot tells the usual states apart.
            row = row.detail(ui::line(&status));
        }
        let row = k.focus_ring(row.build(k), 2.0, -2.0).label(label);
        row.help(ui::line(&status)).key(key)
    });
    rows.chain(ui::more(k, app.list.len(), "dungeon")).collect()
}

fn task(name: &str, args: &[&str], verb: [&str; 3]) -> Task {
    let [ask, doing, done] = verb;
    Task {
        about: name.into(),
        args: args.iter().map(ToString::to_string).collect(),
        asks: format!("{ask} \u{201c}{name}\u{201d}?"),
        doing: format!("{doing} {name}"),
        done: format!("{done} {name}."),
    }
}

fn start(app: &mut App, name: &str, tx: &mut Tx) {
    let task = task(name, &["start"], ["Start", "Starting", "Started"]);
    job::start(app, task, tx);
}

pub fn restart(app: &mut App, name: &str, tx: &mut Tx) {
    let verb = ["Restart", "Restarting", "Restarted"];
    let task = task(name, &["reload"], verb);
    job::start(app, task, tx);
}

/// Dungeon asks only when agents are kept running without a window, so this does.
fn stop(app: &mut App, name: &str, _: &mut Tx) {
    let mut about = "Agents and shells in it end. Logins, sessions and files are kept.".to_owned();
    if let Some(running) = selected(app).and_then(|dungeon| running(app, dungeon)) {
        about.push_str(&format!("\nRunning now: {running}"));
    }
    let task = task(name, &["stop"], ["Stop", "Stopping", "Stopped"]);
    app.confirm = Some(Confirm {
        title: task.asks.clone(),
        about,
        action: "Stop".into(),
        refuse: "Cancel",
        run: Rc::new(move |app, tx| {
            job::start(app, task.clone(), tx);
        }),
    });
}

/// Dungeon asks, after it has said what is lost.
fn delete(app: &mut App, name: &str, tx: &mut Tx) {
    let verb = ["Delete", "Deleting", "Deleted"];
    let task = task(name, &["destroy"], verb);
    job::start(app, task, tx);
}

/// What works in it now, on one line.
fn running(app: &App, dungeon: &Dungeon) -> Option<String> {
    let running = facts::of(app, dungeon)?.running.as_ref()?;
    (dungeon.is_running() && !running.is_empty()).then(|| ui::line(&running.join(", ")))
}

/// Changes that are listed before a restart. Dungeon lists all when it asks.
const WAITING: usize = 5;

type Press = fn(&mut App, &str, &mut Tx);

fn act(k: &Kit, name: &str, label: &str, look: Look, off: bool, press: Press) -> El {
    let about = name.to_owned();
    let button = ui::button(label, look).disabled(off);
    let button = button.on_press(move |app: &mut App, tx: &mut Tx| press(app, &about, tx));
    button.build(k).key(label.to_lowercase())
}

/// A menu of what is done seldom, behind three dots.
struct More {
    menu: Menu,
    off: bool,
}

impl More {
    /// `id` is this menu's alone. `off`: nothing in it can be chosen now.
    fn new(app: &App, k: &Kit, id: &str, label: &str, off: bool) -> Self {
        let trigger = ui::more_button(k, label.to_owned()).key(format!("more-{id}"));
        let toggled = id.to_owned();
        let menu = Menu::new(format!("menu-{id}"))
            .label(label)
            .placement(Placement::BottomEnd)
            .open(app.dungeons.page.menu.as_deref() == Some(id))
            .on_toggle(move |app: &mut App| {
                let menu = &mut app.dungeons.page.menu;
                *menu = (menu.as_ref() != Some(&toggled)).then(|| toggled.clone());
            })
            .on_close(|app: &mut App| app.dungeons.page.menu = None)
            .trigger(trigger);
        Self { menu, off }
    }

    fn item(mut self, key: &str, label: &str, pick: impl Fn(&mut App, &mut Tx) + 'static) -> Self {
        let item = MenuItem::new(label).key(key).disabled(self.off);
        let item = item.on_select_tx(move |app: &mut App, tx: &mut Tx| {
            app.dungeons.page.menu = None;
            pick(app, tx);
        });
        self.menu = self.menu.item(item);
        self
    }

    fn build(self, k: &Kit, layer: &mut Vec<El>) -> El {
        self.menu.build(k, layer)
    }
}

pub fn view(app: &App, k: &Kit, layer: &mut Vec<El>) -> El {
    if app.cli.is_none() {
        return super::computers::welcome(app, k);
    }
    if let Some(problem) = &app.unreadable
        && app.list.is_empty()
    {
        return super::computers::trouble(app, k, problem);
    }
    if !app.ready {
        return ui::loading(k, "Looking for your dungeons");
    }
    let failed = job::without_page(app, k, None);
    match selected(app) {
        Some(dungeon) => detail(app, k, dungeon, failed, layer),
        None if failed.is_empty() => nothing(app, k),
        None => ui::page(k, "failed", failed.into_iter().chain([nothing(app, k)])),
    }
}

fn nothing(app: &App, k: &Kit) -> El {
    if app.list.is_empty() {
        let create = ui::button("Create your first dungeon", Look::Main);
        let create = create.on_press(|app: &mut App, _: &mut Tx| app.open(Screen::Create));
        return ui::empty(
            k,
            "No dungeons yet",
            "A dungeon is a container for your coding agents. They see only the folders you \
             share with it, and it keeps their logins and sessions.",
            [create.build(k).key("create-first")],
        );
    }
    ui::empty(k, "No dungeon chosen", "Choose one on the left.", [])
}

/// `parts`: what comes first.
fn detail(app: &App, k: &Kit, dungeon: &Dungeon, mut parts: Vec<El>, layer: &mut Vec<El>) -> El {
    let name = dungeon.name.as_str();
    let busy = job::is_working(app, name);
    let page = &app.dungeons.page;
    if let Some(problem) = &app.unreadable {
        let title = super::computers::title(app, problem);
        let (_, about) = super::computers::explain(problem);
        let about = format!("{about}\nWhat you see here may be out of date.");
        parts.push(ui::banner(k, &title, &about, [try_again(k)]).key("unreadable"));
    }
    parts.extend(job::panel(app, k, name));
    if let Some(error) = &dungeon.error {
        parts.push(unusable(k, name, error));
    }
    if !busy {
        parts.extend(restart_notice(app, k, dungeon));
    }
    // Without a state, every command would only repeat the error.
    if dungeon.state.is_some() {
        parts.push(match page.tab {
            Tab::Work => col()
                .w_full()
                .gap(EDGE)
                .child(folders::view(app, k, dungeon, busy, layer))
                .children(usage::view(app, k, dungeon)),
            Tab::Agents => several(agents::view(app, k, dungeon, busy, layer)),
            Tab::Connect => several(connect::view(app, k, dungeon, busy, layer)),
            Tab::Details => several(details::view(app, k, dungeon, busy)),
        });
    }
    parts.extend(details::less(app, k, dungeon));
    let key = format!("detail-{name}-{:?}", page.tab);
    let content = ui::page(k, &key, parts);
    if dungeon.state.is_none() {
        return content;
    }
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(tabs(k, page.tab))
        .child(content)
}

fn try_again(k: &Kit) -> El {
    let again = ui::button("Try again", Look::Plain);
    let again = again.on_press(|app: &mut App, _: &mut Tx| app.try_again());
    again.build(k).key("try-again")
}

/// Why Dungeon can do nothing with it, and what the user can.
fn unusable(k: &Kit, name: &str, error: &str) -> El {
    let mut about = error.to_owned();
    // No command repairs this file, and its error starts with where it is.
    if error.contains("config.json") {
        about.push_str("\nCorrect this file, or put back a copy of it.");
    }
    let title = format!("Dungeon cannot use \u{201c}{}\u{201d}", ui::line(name));
    ui::banner(k, &title, &about, [try_again(k)]).key("dungeon-error")
}

/// The sections of a tab.
fn several(parts: Vec<El>) -> El {
    col().w_full().gap(EDGE).children(parts)
}

fn show_tab(app: &mut App, tab: Tab) {
    app.dungeons.page.tab = tab;
    app.dungeons.page.menu = None;
    let every = App::reads_every(app.is_remote());
    match tab {
        Tab::Work => app.dungeons.usage.resumed(every),
        Tab::Details => {
            let name = app.dungeons.page.name.clone();
            disk::read(app, &name);
        }
        Tab::Agents | Tab::Connect => {}
    }
}

fn tabs(k: &Kit, chosen: Tab) -> El {
    let names = TABS.map(|(_, name)| name);
    let at = TABS.iter().position(|(tab, _)| *tab == chosen);
    let look = SegmentedLook {
        track_fill: rune::Color::TRANSPARENT,
        indicator_fill: k.c.layer_04,
        ..SegmentedLook::flat(k)
    };
    let mut tabs = SegmentedControl::new(&names, at)
        .key("tabs")
        .fit()
        .scrolls(false)
        .look(look);
    for (at, (tab, _)) in TABS.iter().enumerate() {
        tabs = tabs.segment_key(at, format!("{tab:?}").to_lowercase());
    }
    let tabs =
        tabs.label("About this dungeon")
            .as_tabs()
            .on_pick(|app: &mut App, at, _: &mut Tx| {
                show_tab(app, TABS[at].0);
            });
    // The words start where the page does.
    row()
        .w_full()
        .px(EDGE - INSET)
        .pt(NEAR)
        .child(tabs.build(k))
}

/// Why it should be restarted, and what that would change and stop: limits that it does not have,
/// which are for safety, and changes that wait. Dungeon says what is kept before it restarts. A
/// new version can have made the changes, so they are not called the user's.
fn restart_notice(app: &App, k: &Kit, dungeon: &Dungeon) -> Option<El> {
    let missing = details::missing(app, dungeon);
    let waits = dungeon.needs_restart();
    let (callout, title) = match missing {
        Some(_) => (
            Callout::danger().role("alert"),
            "Some limits are not in effect",
        ),
        None if waits => (Callout::warning(), "Changes are waiting for a restart"),
        None => return None,
    };
    let words = |words: &str, color| {
        let words = text(words.to_owned()).font(k.ty.ui).color(color);
        words.wrap_anywhere().w_full()
    };
    let mut lines = col().w_full().gap(TIGHT);
    if let Some(about) = missing {
        let also = if waits { ", with these changes:" } else { "." };
        let about = format!("{about} A restart sets them again{also}");
        lines = lines.child(words(&about, k.c.text_base));
    }
    let changes = facts::of(app, dungeon).map(|facts| facts.restart.changes.as_slice());
    let changes = changes.filter(|_| waits).unwrap_or_default();
    let shown = changes.iter().take(WAITING);
    lines = lines.children(shown.map(|change| words(&ui::line(change), k.c.text_base)));
    if let Some(more) = changes.len().checked_sub(WAITING).filter(|more| *more > 0) {
        lines = lines.child(words(&format!("and {more} more"), k.c.text_base));
    }
    lines = lines.children(stops(app, dungeon).map(|stops| words(&stops, k.c.text_muted)));
    let restart = act(k, &dungeon.name, "Restart", Look::Plain, false, restart);
    let callout = callout.title(title).child(lines).trailing(restart);
    Some(ui::notice(k, callout).key("restart-notice"))
}

/// What a restart would end.
fn stops(app: &App, dungeon: &Dungeon) -> Option<String> {
    let stops = "A restart stops running agents and shells";
    match facts::of(app, dungeon).map(|facts| &facts.running) {
        _ if !dungeon.is_running() => None,
        Some(Some(running)) if running.is_empty() => None,
        _ => Some(match running(app, dungeon) {
            Some(running) => format!("{stops}: {running}"),
            None => format!("{stops}."),
        }),
    }
}

/// How the chosen dungeon is, and starting and stopping it.
pub fn toolbar(app: &App, k: &Kit, toolbar: Toolbar) -> Toolbar {
    let Some(dungeon) = selected(app).filter(|_| app.cli.is_some()) else {
        return toolbar;
    };
    let name = dungeon.name.as_str();
    let busy = job::is_working(app, name);
    let status = text(ui::line(&dungeon.status())).font(k.ty.ui);
    let status = row()
        .min_w(0.0)
        .pl(NEAR)
        .gap(HAIR)
        .center_y()
        .child(ui::dot(k, dungeon))
        .child(status.color(k.c.text_muted).truncate().key("status"));
    let toolbar = toolbar.leading(status);
    let stop = || act(k, name, "Stop", Look::Plain, busy, stop);
    if dungeon.state.is_none() {
        toolbar
    } else if dungeon.is_running() {
        // When it is needed, the button is beside the reason.
        if dungeon.needs_restart() || details::missing(app, dungeon).is_some() {
            return toolbar.trailing(stop());
        }
        let restart = act(k, name, "Restart", Look::Plain, busy, restart);
        let both = row().gap(NEAR).child(restart).child(stop());
        toolbar.trailing(both)
    } else if dungeon.needs_restart() {
        // Dungeon starts it only together with its changes.
        toolbar
    } else {
        let look = match app.dungeons.page.asks(dungeon) {
            true => Look::Plain,
            false => Look::Main,
        };
        toolbar.trailing(act(k, name, "Start", look, busy, start))
    }
}

#[cfg(feature = "tooling")]
pub enum Scene {
    Usual,
    /// As most are: nothing waits.
    Calm,
    StoppedFolders,
    Working,
    Question,
    /// More than is kept of it.
    LongQuestion,
    Failed,
    /// A dungeon that is not in the list.
    Elsewhere,
    /// Nothing waits, and nothing is known beyond the list.
    Older,
    Menu,
    Share,
    Changes,
    /// The form for a command.
    Run,
    Preview,
    /// The preview was opened.
    Previewing,
    Agents,
    /// Codex is signed in, and its menu is open.
    AgentMenu,
    /// Choosing which OpenCode settings to copy.
    OpenCode,
    Connect,
    ConnectRemote,
    /// The values, the configuration and adding a key.
    Ssh,
    /// Adding a key on another computer.
    SshElsewhere,
    KeyRemove,
    Details,
    Stopped,
    /// Everything that can be wrong at once.
    Wrong,
    /// Limits are not in effect, and nothing else waits.
    Limits,
    /// The size of the disk cannot be read.
    Unmeasured,
}

#[cfg(feature = "tooling")]
pub fn scene(app: &mut App, scene: Scene) {
    use crate::cli::{Kind, Problem};
    use crate::fake::{Fake, LIST, Reply, STATUS, show};
    const WORK: &str = "--dungeon=work status --json";
    const DIFF: &str = "== modified: src/main.rs\n@@ -1,4 +1,5 @@\n fn main() {\n-    println!(\"hi\");\n\
        +    let name = std::env::args().nth(1);\n+    println!(\"hi {name:?}\");\n }\n\n== added: \
        notes.md\n@@ -0,0 +1 @@\n+Ideas\n\nM\tsrc/main.rs\nA\tnotes.md\n";
    const CHECKED: &str = "-- This computer\n[ok] `ssh` is installed\n[ok] your settings can be read\n\n\
        -- Dungeon \"work\"\n[ok] podman works\n[failed] some changes are waiting for a restart\n\
        \u{20}   Review and apply them with `dungeon -d work reload`.\n\n[failed] 1 problem found.\n";
    const CONFIG: &str = "Host dungeon-work.desk dungeon-work\n  HostName 127.0.0.1\n  Port 42022\n  \
        User dungeon\n  IdentityFile \"/home/me/.config/dungeon/envs/work/id_ed25519\"\n  \
        IdentitiesOnly yes\n  StrictHostKeyChecking yes\n";
    let line = |text: &str| Reply::Line(text.into());
    let output = |text: &str| Reply::Output(text.into());
    let calm = (
        LIST.replacen("\"restart_needed\":true", "\"restart_needed\":false", 1),
        STATUS.replacen("\"needed\":true", "\"needed\":false", 1),
    );
    let quiet = || Fake::new().lists(Ok(&calm.0)).answers(WORK, &calm.1);
    let fake = match scene {
        Scene::Usual => Fake::new(),
        Scene::Working => Fake::new().on(
            "reload",
            vec![
                line("Building the system image ..."),
                line("step 3/12  00:41"),
                Reply::Hang,
            ],
            0,
        ),
        Scene::Question => Fake::new().on(
            "destroy",
            vec![
                line(
                    "This permanently deletes dungeon \"work\": its logins, sessions, agents, settings",
                ),
                line("and safe copies, including changes in them you have not applied."),
                line("Your shared folders stay as they are."),
                Reply::Ask(Kind::Loss, "delete it"),
                line(""),
            ],
            1,
        ),
        Scene::LongQuestion => {
            let mut script = vec![line("These changes in the safe copy are lost:")];
            script.extend((0..6).map(|_| line(&"M src/main.rs  ".repeat(4000))));
            script.push(Reply::Ask(Kind::Loss, "delete it"));
            Fake::new().on("destroy", script, 0)
        }
        Scene::Elsewhere => {
            let error = Reply::Error("the volume is still in use".into());
            quiet().on("destroy", vec![error], 1)
        }
        Scene::Failed => Fake::new().on(
            "reload",
            vec![
                line("Starting dungeon \"work\" ..."),
                line("Error: crun: write /sys/fs/cgroup: No space left on device"),
                Reply::Error("Podman cannot start it: no space left on device".into()),
            ],
            1,
        ),
        Scene::Older => Fake::new().lists(Ok(&calm.0)).refuses(WORK, Problem::TooOld),
        Scene::Wrong => {
            let wrong = STATUS
                .replacen("\"exists\":true", "\"exists\":false", 1)
                .replace("\"in_effect\":true", "\"in_effect\":false")
                .replace("\"reachable\":true", "\"reachable\":false");
            Fake::new().answers(WORK, &wrong)
        }
        Scene::Changes => {
            let packed = format!("+{}\n\nM\t", "let packed=1;".repeat(200));
            let long = DIFF.replacen("\nM\t", &packed, 1);
            quiet().answers("diff -- trial", &long)
        }
        Scene::Limits => {
            let status = calm
                .1
                .replace("\"in_effect\":true", "\"in_effect\":false");
            quiet().answers(WORK, &status)
        }
        Scene::Connect => {
            let lines = [
                "sh -c '",
                "# Connect this computer to dungeon work. Safe to run again.",
                "set -eu",
                "umask 077",
                "dir=\"$HOME/.ssh\"",
                "mkdir -p \"$dir\"",
                "touch \"$dir/config\"",
                "echo \"Connected to dungeon work.\"",
                "'",
            ];
            quiet().on("connect", lines.map(output).into(), 0)
        }
        Scene::ConnectRemote => {
            let eval = |at| {
                format!(
                    "eval \"$(ssh me@{at} '/home/me/.local/bin/dungeon -d work connect remote --script')\""
                )
            };
            let lines = vec![
                line("-- Paste this line"),
                line("Run it in a terminal on that computer (on Windows, Git Bash)."),
                line(""),
                output(&eval("desk")),
                line(""),
                line("If that computer does not find the name, use the address:"),
                line(""),
                line(&eval("192.168.1.20")),
                line(""),
            ];
            quiet().on("connect", lines, 0)
        }
        Scene::AgentMenu => {
            let codex = calm.1.replace(
                "\"selected\":false,\"installed\":false,\"version\":null,\n      \"signed_in\":null",
                "\"selected\":true,\"installed\":true,\"version\":\"0.180.0\",\"signed_in\":true",
            );
            quiet().answers(WORK, &codex)
        }
        Scene::Details => quiet().answers("doctor", CHECKED),
        Scene::Ssh => quiet().answers("ssh-config", CONFIG),
        Scene::Unmeasured => {
            let why = Problem::Said("podman did not answer within a minute".into());
            quiet().refuses("usage --json --disk", why)
        }
        _ => quiet(),
    };
    if let Scene::SshElsewhere = scene {
        let host = crate::computers::Host::new("me@workstation").expect("a good name");
        // Not the user's own list.
        let prefs = rune::prefs::Prefs::memory();
        app.computers = crate::computers::Computers::new(prefs, None, true);
        let _ = app.computers.add(host);
    }
    show(app, fake);
    let name = match scene {
        Scene::Stopped | Scene::StoppedFolders => "scratch",
        _ => "work",
    };
    app.dungeons.selected = Some(name.into());
    load(app);
    usage::scene(app, "work");
    let tx = &mut Tx::default();
    let page = &mut app.dungeons.page;
    match scene {
        Scene::Usual | Scene::Calm | Scene::Limits | Scene::StoppedFolders => {}
        Scene::Question | Scene::LongQuestion => delete(app, name, tx),
        Scene::Elsewhere => delete(app, "play", tx),
        Scene::Working | Scene::Failed => restart(app, name, tx),
        Scene::Older => page.tab = Tab::Agents,
        Scene::Wrong => page.tab = Tab::Connect,
        Scene::Menu => page.menu = Some("live-app".into()),
        Scene::Share => page.form.open = true,
        Scene::Changes => changes::read(app, name, "trial"),
        Scene::Run => {
            let list: Vec<Dungeon> = serde_json::from_str(LIST).unwrap_or_default();
            run::ask(app, list.first().and_then(|work| work.folders.first()), tx);
        }
        Scene::Preview => run::ask_port(app, tx),
        Scene::Previewing => run::scene(app, name, tx),
        Scene::Agents | Scene::Stopped => page.tab = Tab::Agents,
        Scene::AgentMenu => {
            page.tab = Tab::Agents;
            page.menu = Some("agent-codex".into());
        }
        Scene::OpenCode => {
            page.tab = Tab::Agents;
            page.opencode = opencode::State::choosing(&["AGENTS.md", "agents", "commands"]);
        }
        Scene::Connect | Scene::ConnectRemote => {
            page.tab = Tab::Connect;
            connect::connect(app, name, matches!(scene, Scene::ConnectRemote), false, tx);
        }
        Scene::Ssh => {
            page.tab = Tab::Connect;
            page.ssh.open = true;
            ssh::ask_key(app, false, tx);
            ssh::read_config(app, name);
        }
        Scene::SshElsewhere | Scene::KeyRemove => {
            page.tab = Tab::Connect;
            page.ssh.open = true;
            ssh::scene(app, name, matches!(scene, Scene::KeyRemove), tx);
        }
        Scene::Unmeasured => show_tab(app, Tab::Details),
        Scene::Details => {
            show_tab(app, Tab::Details);
            check::start(app, name);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::folders::Access;
    use super::*;
    use crate::app::testing::{app, key_of_focus, launched, runtime, says, settle};
    use crate::cli::{Kind, Problem};
    use crate::fake::{Fake, LIST, Reply, STATUS};

    fn choose(runtime: &mut rune::Runtime<App>, name: &str) {
        runtime.click(&format!("dungeon-{name}"));
        settle(runtime);
    }

    /// The commands that change something.
    fn changes(runtime: &rune::Runtime<App>) -> Vec<String> {
        let ran = runtime.state.fake().ran();
        let reads = [
            "list --json",
            "status --json",
            "usage --json",
            "usage --json --disk",
            " diff ",
            " doctor",
            " ssh-config",
        ];
        ran.into_iter()
            .filter(|args| !reads.iter().any(|read| args.contains(read)))
            .collect()
    }

    fn open(runtime: &mut rune::Runtime<App>, tab: Tab) {
        runtime.update(|app, _| show_tab(app, tab));
        settle(runtime);
    }

    /// Scroll to `key` and click on it.
    fn press(runtime: &mut rune::Runtime<App>, key: &str) {
        runtime.update(|_, tx| tx.scroll_into_view(key));
        settle(runtime);
        runtime.click(key);
    }

    /// Choose `item` from the menu of the folder at `at`.
    fn pick(runtime: &mut rune::Runtime<App>, at: usize, item: &str) {
        runtime.click(&format!("more-{at}"));
        settle(runtime);
        runtime.click(item);
        settle(runtime);
    }

    /// What was opened in terminals: the arguments and the folder.
    fn opened(runtime: &rune::Runtime<App>) -> Vec<(String, String)> {
        let text = |launch: &crate::terminal::Launch| {
            let args = launch.args.iter().map(|arg| arg.to_string_lossy());
            let args: Vec<_> = args.collect();
            (args.join(" "), launch.folder.display().to_string())
        };
        launched(runtime).iter().map(text).collect()
    }

    #[test]
    fn only_what_applies_is_offered() {
        let mut runtime = runtime(app(Fake::new()));
        for (name, offered, missing) in [
            (
                "work",
                &["stop", "open-2", "restart-notice", "changes-1"][..],
                &["start"][..],
            ),
            (
                "scratch",
                &["start", "open", "agents", "details"],
                &["stop", "restart"],
            ),
            ("new", &["start", "open-0"], &["stop", "restart"]),
            (
                "broken",
                &["dungeon-error"],
                &["start", "stop", "details", "open"],
            ),
        ] {
            choose(&mut runtime, name);
            for key in offered {
                assert!(runtime.find(key).is_some(), "{name}: {key}");
            }
            for key in missing {
                assert!(runtime.find(key).is_none(), "{name}: {key}");
            }
        }
        let shown = says(&runtime);
        assert!(
            shown.contains("Dungeon cannot use \u{201c}broken\u{201d}"),
            "{shown}"
        );
        assert!(shown.contains("envs/broken/config.json: EOF"), "{shown}");
        assert!(shown.contains("Correct this file"), "{shown}");
        assert!(
            !shown.contains('\u{1b}') && !shown.contains("[2J"),
            "{shown}"
        );
    }

    #[test]
    fn a_failure_is_called_by_what_failed() {
        let fails = vec![Reply::Error("no space left".into())];
        let mut runtime = runtime(app(Fake::new().on("reload", fails, 1)));
        runtime.click("restart");
        settle(&mut runtime);
        let shown = says(&runtime);
        assert!(
            shown.contains("Could not restart \u{201c}work\u{201d}"),
            "{shown}"
        );
    }

    #[test]
    fn changes_hide_with_the_button_that_shows_them_and_are_read_again_after_a_command() {
        let mut runtime = runtime(app(Fake::new().answers("diff", "M\tx\n")));
        let read = |runtime: &rune::Runtime<App>| {
            let fake = runtime.state.fake();
            fake.count("--dungeon=work diff -- trial")
        };
        runtime.click("changes-1");
        settle(&mut runtime);
        assert!(says(&runtime).contains("Hide changes"));
        runtime.state.fake().set_answer("diff", "M\tx\nA\ty\n");
        runtime.update(|app, _| app.changed());
        settle(&mut runtime);
        assert!(says(&runtime).contains("1 file added, 1 changed"));
        runtime.click("changes-1");
        settle(&mut runtime);
        assert!(runtime.find("changes").is_none());
        runtime.update(|app, _| app.changed());
        settle(&mut runtime);
        assert_eq!(read(&runtime), 2);
    }

    #[test]
    fn stopping_asks_here_first_and_the_safe_answer_has_the_focus() {
        let mut runtime = runtime(app(Fake::new()));
        runtime.click("stop");
        settle(&mut runtime);
        assert_eq!(key_of_focus(&runtime).as_deref(), Some("question-refuse"));
        runtime.click("question-refuse");
        settle(&mut runtime);
        assert_eq!(changes(&runtime), [""; 0]);
        runtime.click("stop");
        settle(&mut runtime);
        runtime.click("question-agree");
        settle(&mut runtime);
        assert_eq!(changes(&runtime), ["--dungeon=work stop"]);
        assert!(says(&runtime).contains("Stopped work."));
    }

    #[test]
    fn dungeon_asks_before_it_deletes_and_nothing_else_is_chosen_after() {
        let ask = vec![Reply::Ask(Kind::Loss, "delete it")];
        let mut runtime = runtime(app(Fake::new().on("destroy", ask, 0)));
        open(&mut runtime, Tab::Details);
        press(&mut runtime, "delete");
        settle(&mut runtime);
        assert!(says(&runtime).contains("Delete \u{201c}work\u{201d} on this computer?"));
        assert!(says(&runtime).contains("Delete it"));
        let others = LIST.replacen("\"work\"", "\"other\"", 1);
        runtime.state.fake().set_list(Ok(&others));
        runtime.click("question-agree");
        settle(&mut runtime);
        assert_eq!(changes(&runtime), ["--dungeon=work destroy"]);
        assert!(says(&runtime).contains("No dungeon chosen"));
    }

    #[test]
    fn an_agent_opens_in_the_folder_and_a_safe_copy_as_a_copy() {
        let mut runtime = runtime(app(Fake::new()));
        runtime.click("open-0");
        runtime.update(|app, _| app.dungeons.agent = Some("claude".into()));
        settle(&mut runtime);
        runtime.click("open-1");
        choose(&mut runtime, "scratch");
        runtime.click("open");
        let opened = opened(&runtime);
        let app = "/home/me/src/app".to_owned();
        assert_eq!(
            opened[0],
            ("--dungeon=work --agent=opencode".into(), app.clone())
        );
        assert_eq!(
            opened[1],
            ("--dungeon=work --agent=claude --safe".into(), app)
        );
        assert_eq!(opened[2].0, "--dungeon=scratch --agent=codex");
    }

    #[test]
    fn a_failed_read_keeps_the_list_and_says_so() {
        let mut runtime = runtime(app(Fake::new()));
        let wrong = Problem::Said("config.toml has a mistake".into());
        runtime.state.fake().set_list(Err(wrong));
        runtime.update(|app, _| app.refresh());
        settle(&mut runtime);
        let shown = says(&runtime);
        assert!(shown.contains("config.toml has a mistake"), "{shown}");
        assert!(shown.contains("src/app"), "{shown}");
    }

    #[test]
    fn without_dungeons_one_can_be_created() {
        let mut runtime = runtime(app(Fake::new().lists(Ok("[]"))));
        runtime.click("create-first");
        assert_eq!(runtime.state.screen, Screen::Create);
    }

    #[test]
    fn a_restart_says_what_changes_and_what_it_stops() {
        let mut runtime = runtime(app(Fake::new()));
        let shown = says(&runtime);
        assert!(
            shown.contains("| The safe copy trial is added |"),
            "{shown}"
        );
        assert!(
            shown.contains("A restart stops running agents and shells: claude (running 01:02)"),
            "{shown}"
        );
        runtime.click("stop");
        settle(&mut runtime);
        assert!(says(&runtime).contains("Running now: claude (running 01:02)"));
        runtime.click("question-refuse");
        settle(&mut runtime);
        runtime.click("restart");
        assert_eq!(changes(&runtime), ["--dungeon=work reload"]);
    }

    #[test]
    fn without_status_the_page_works_and_says_why_it_shows_less() {
        let old = Fake::new().refuses("status --json", Problem::TooOld);
        let mut runtime = runtime(app(old));
        assert!(runtime.find("less").is_some());
        assert!(runtime.find("restart-notice").is_some());
        runtime.click("open-0");
        assert_eq!(launched(&runtime).len(), 1);
        open(&mut runtime, Tab::Agents);
        for key in ["login-claude", "install-codex"] {
            assert!(runtime.find(key).is_some(), "{key}");
        }
    }

    #[test]
    fn a_folder_is_shared_for_editing_reading_or_as_a_copy() {
        for (access, wanted) in [
            (Access::Edit, "--dungeon=work share -- /srv/-a b"),
            (
                Access::Read,
                "--dungeon=work share --read-only -- /srv/-a b",
            ),
        ] {
            let mut runtime = runtime(app(Fake::new()));
            runtime.click("share");
            settle(&mut runtime);
            runtime.click("share-go");
            settle(&mut runtime);
            assert!(says(&runtime).contains("Choose a folder."));
            runtime.update(|app, _| app.dungeons.page.form = form("/srv/-a b", access));
            settle(&mut runtime);
            runtime.click("share-go");
            settle(&mut runtime);
            assert_eq!(changes(&runtime), [wanted]);
            assert!(says(&runtime).contains("Shared /srv/-a b."));
            assert!(runtime.find("share-go").is_none());
        }
        let mut runtime = runtime(app(Fake::new()));
        runtime.update(|app, _| app.dungeons.page.form = form("/srv/new", Access::Copy));
        settle(&mut runtime);
        runtime.click("share-go");
        let args = "--dungeon=work --agent=opencode --safe".to_owned();
        assert_eq!(opened(&runtime), [(args, "/srv/new".to_owned())]);
        assert_eq!(changes(&runtime), [""; 0]);
    }

    fn form(folder: &str, access: Access) -> folders::Form {
        let mut form = folders::Form::new(access);
        form.folder = rune::TextEdit::new(folder);
        form
    }

    #[test]
    fn a_shared_folder_can_have_its_own_name() {
        let mut runtime = runtime(app(Fake::new()));
        runtime.click("share");
        settle(&mut runtime);
        press(&mut runtime, "share-name-it");
        settle(&mut runtime);
        runtime.update(|app, _| {
            let form = &mut app.dungeons.page.form;
            form.folder = rune::TextEdit::new("/srv/app");
            form.name = Some(rune::TextEdit::new(" -app 2 "));
        });
        settle(&mut runtime);
        press(&mut runtime, "share-go");
        settle(&mut runtime);
        let wanted = ["--dungeon=work share --name=-app 2 -- /srv/app"];
        assert_eq!(changes(&runtime), wanted);
        // The access of a folder changes without touching its name.
        pick(&mut runtime, 0, "access");
        assert!(!changes(&runtime)[1].contains("--name"));
    }

    fn type_in(runtime: &mut rune::Runtime<App>, key: &str, words: &str) {
        press(runtime, key);
        runtime.paste(words);
        settle(runtime);
    }

    #[test]
    fn a_command_runs_in_the_chosen_folder_as_it_was_typed() {
        let mut runtime = runtime(app(Fake::new()));
        pick(&mut runtime, 2, "run-here");
        assert!(says(&runtime).contains("Command to run in ~/src/docs:"));
        press(&mut runtime, "run-go");
        settle(&mut runtime);
        assert!(says(&runtime).contains("Type a command."));
        let typed = "grep \"a  b\" * | wc -l";
        type_in(&mut runtime, "run-command", typed);
        runtime.key(rune::Key::Enter.into());
        settle(&mut runtime);
        let launch = launched(&runtime)[0].clone();
        let wanted = ["--dungeon=work", "exec", "--", "bash", "-lc", "--", typed];
        assert_eq!(launch.args, wanted);
        assert!(launch.stays && launch.folder.ends_with("src/docs"));
        assert!(runtime.find("run-go").is_none());
        // Another Enter must not press what is beside it.
        assert_eq!(key_of_focus(&runtime).as_deref(), Some("run-more"));
        // In no folder, and an agent that is not there.
        runtime.click("run-more");
        settle(&mut runtime);
        runtime.click("run");
        settle(&mut runtime);
        type_in(&mut runtime, "run-command", "codex exec hi");
        press(&mut runtime, "run-go");
        settle(&mut runtime);
        assert!(says(&runtime).contains("Codex is not installed in this dungeon."));
        assert_eq!(launched(&runtime).len(), 1);
    }

    fn open_preview(runtime: &mut rune::Runtime<App>, port: &str, here: &str) {
        runtime.click("run-more");
        settle(runtime);
        runtime.click("preview");
        settle(runtime);
        type_in(runtime, "preview-port", port);
        type_in(runtime, "preview-here", here);
        press(runtime, "run-go");
        settle(runtime);
    }

    #[test]
    fn a_web_app_is_previewed_on_this_computer() {
        for (port, here, args, address) in [
            (
                "3000",
                "",
                "--dungeon=work tunnel 3000",
                "http://127.0.0.1:3000",
            ),
            (
                "3000",
                "13000",
                "--dungeon=work tunnel 3000 --local-port=13000",
                "http://127.0.0.1:13000",
            ),
        ] {
            let mut runtime = runtime(app(Fake::new()));
            open_preview(&mut runtime, port, here);
            assert_eq!(opened(&runtime)[0].0, args);
            assert!(says(&runtime).contains(address));
            press(&mut runtime, "preview-browse");
            assert_eq!(runtime.take_url_requests(), [address]);
        }
        for (port, here) in [("", ""), ("0", ""), ("70000", ""), ("3000", "x")] {
            let mut runtime = runtime(app(Fake::new()));
            open_preview(&mut runtime, port, here);
            assert!(
                says(&runtime).contains("A port is a number"),
                "{port} {here}"
            );
            assert!(opened(&runtime).is_empty());
        }
    }

    #[test]
    fn a_dungeon_that_is_stopped_has_nothing_to_preview() {
        let mut runtime = runtime(app(Fake::new()));
        choose(&mut runtime, "scratch");
        runtime.click("run-more");
        settle(&mut runtime);
        runtime.click("preview");
        settle(&mut runtime);
        assert!(runtime.find("run-form").is_none());
    }

    #[cfg(not(windows))]
    #[test]
    fn a_folder_or_a_copy_opens_in_vs_code_on_this_computer() {
        let why = Reply::Error("VS Code's `code` command is not on PATH".into());
        let mut missing = runtime(app(Fake::new().on("code", vec![why], 1)));
        pick(&mut missing, 0, "in-code");
        assert!(says(&missing).contains("command is not on PATH"));
        let mut runtime = runtime(app(Fake::new()));
        pick(&mut runtime, 0, "in-code");
        assert!(says(&runtime).contains("set it up once: see Connect"));
        pick(&mut runtime, 1, "in-code");
        let wanted = [
            "--dungeon=work code -- /home/me/src/app",
            "--dungeon=work code -- /workspace/trial",
        ];
        assert_eq!(changes(&runtime), wanted);
    }

    #[test]
    fn what_opens_only_on_this_computer_is_not_offered_for_another() {
        let mut runtime = runtime(app(Fake::new()));
        runtime.update(|app, _| {
            let host = crate::computers::Host::new("box").unwrap();
            app.computers.add(host).unwrap();
        });
        settle(&mut runtime);
        runtime.click("more-0");
        settle(&mut runtime);
        assert!(runtime.find("run-here").is_some() && runtime.find("in-code").is_none());
        runtime.update(|app, _| app.dungeons.page.menu = None);
        settle(&mut runtime);
        runtime.click("run-more");
        settle(&mut runtime);
        assert!(runtime.find("run").is_some() && runtime.find("preview").is_none());
    }

    #[test]
    fn a_folder_that_did_not_get_shared_stays_typed() {
        let fails = vec![Reply::Error("no such folder".into())];
        let mut runtime = runtime(app(Fake::new().on("share", fails, 1)));
        runtime.update(|app, _| app.dungeons.page.form = form("/srv/typo", Access::Edit));
        settle(&mut runtime);
        runtime.click("share-go");
        settle(&mut runtime);
        assert!(says(&runtime).contains("No such folder"));
        assert_eq!(runtime.state.dungeons.page.form.folder.text, "/srv/typo");
    }

    #[test]
    fn an_open_menu_stays_with_its_folder() {
        let mut runtime = runtime(app(Fake::new()));
        runtime.click("more-2");
        settle(&mut runtime);
        // The list is read, and a folder above is gone.
        runtime.update(|app, _| drop(app.list[0].folders.remove(0)));
        settle(&mut runtime);
        runtime.click("unshare");
        settle(&mut runtime);
        assert!(says(&runtime).contains("Stop sharing ~/src/docs?"));
    }

    #[test]
    fn a_list_without_end_is_cut_and_says_so() {
        let folders: Vec<String> = (0..205)
            .map(|at| format!(r#"{{"path":"/f/{at}","name":"{at}","mode":"live"}}"#))
            .collect();
        let dungeon = |at: usize| {
            format!(
                r#"{{"name":"d{at}","engine":"podman","state":"running","restart_needed":false,
                "folders":[{}],"agents":[],"ssh_port":null,"error":null}}"#,
                if at == 0 {
                    folders.join(",")
                } else {
                    String::new()
                }
            )
        };
        let list: Vec<String> = (0..203).map(dungeon).collect();
        let list = format!("[{}]", list.join(","));
        let runtime = runtime(app(Fake::new().lists(Ok(&list))));
        let shown = says(&runtime);
        assert!(shown.contains("3 more dungeons not shown here."));
        assert!(shown.contains("5 more folders not shown here."));
        assert!(!shown.contains("/f/201") && !shown.contains("d202"));
    }

    #[test]
    fn access_changes_by_path_and_dungeon_asks() {
        let ask = vec![Reply::Ask(Kind::Confirm, "share it")];
        let mut runtime = runtime(app(Fake::new().on("share", ask, 0)));
        pick(&mut runtime, 0, "access");
        assert!(says(&runtime).contains("Let agents only read ~/src/app in"));
        runtime.click("question-agree");
        settle(&mut runtime);
        pick(&mut runtime, 2, "access");
        assert!(says(&runtime).contains("Let agents edit ~/src/docs in"));
        let wanted = [
            "--dungeon=work share --read-only -- /home/me/src/app",
            "--dungeon=work share -- /home/me/src/docs",
        ];
        assert_eq!(changes(&runtime), wanted);
    }

    #[test]
    fn the_app_asks_before_it_stops_sharing() {
        let mut runtime = runtime(app(Fake::new()));
        pick(&mut runtime, 2, "unshare");
        assert!(says(&runtime).contains("Stop sharing ~/src/docs?"));
        assert_eq!(changes(&runtime), [""; 0]);
        runtime.click("question-agree");
        settle(&mut runtime);
        let wanted = ["--dungeon=work unshare -- /home/me/src/docs"];
        assert_eq!(changes(&runtime), wanted);
    }

    #[test]
    fn changes_in_a_safe_copy_are_shown_applied_and_deleted_by_its_name() {
        // A name can start with a dash.
        let (list, status) = (
            LIST.replace("\"trial\"", "\"-y\""),
            STATUS.replace("\"trial\"", "\"-y\""),
        );
        let fake = Fake::new()
            .lists(Ok(&list))
            .answers("--dungeon=work status", &status)
            .answers("diff", "M\tsrc/main.rs\n")
            .on(
                "apply",
                vec![Reply::Line("[ok] Branch dungeon/-y is there.".into())],
                0,
            );
        let mut runtime = runtime(app(fake));
        assert!(says(&runtime).contains("3 changes are not in your folder yet"));
        runtime.click("changes-1");
        settle(&mut runtime);
        assert_eq!(runtime.state.fake().count("--dungeon=work diff -- -y"), 1);
        assert!(says(&runtime).contains("1 file changed | Apply changes…"));
        runtime.click("changes-apply");
        settle(&mut runtime);
        // What it says at the end matters.
        let shown = says(&runtime);
        assert!(shown.contains("Branch dungeon/-y is there."), "{shown}");
        assert!(runtime.find("changes-text").is_none());
        pick(&mut runtime, 1, "discard");
        let wanted = ["--dungeon=work apply -- -y", "--dungeon=work discard -- -y"];
        assert_eq!(changes(&runtime), wanted);
    }

    #[test]
    fn a_shell_opens_in_the_dungeon_a_folder_or_a_copy() {
        let mut runtime = runtime(app(Fake::new()));
        runtime.click("open-shell");
        pick(&mut runtime, 2, "shell-here");
        // The folder of this copy is shared too: a shell would open there instead.
        runtime.click("more-1");
        settle(&mut runtime);
        assert!(runtime.find("discard").is_some() && runtime.find("shell-here").is_none());
        runtime.update(|app, _| {
            app.dungeons.page.menu = None;
            app.list[0].folders.remove(0);
        });
        settle(&mut runtime);
        pick(&mut runtime, 0, "shell-here");
        let opened = opened(&runtime);
        assert_eq!(opened.len(), 3, "{opened:?}");
        assert!(
            opened
                .iter()
                .all(|(args, _)| args == "--dungeon=work shell")
        );
        assert_eq!(opened[1].1, "/home/me/src/docs");
        assert_eq!(opened[2].1, "/home/me/src/app");
    }

    #[test]
    fn a_shared_folder_is_not_offered_to_be_copied() {
        let mut runtime = runtime(app(Fake::new()));
        runtime.update(|app, _| {
            app.dungeons.page.form = form("/home/me/src/docs/more", Access::Copy);
        });
        settle(&mut runtime);
        press(&mut runtime, "share-go");
        settle(&mut runtime);
        assert!(says(&runtime).contains("a copy would not protect it"));
        assert!(opened(&runtime).is_empty());
    }

    #[test]
    fn a_folder_that_is_gone_can_only_be_given_up() {
        let gone = STATUS.replacen("\"exists\":true", "\"exists\":false", 1);
        let mut runtime = runtime(app(Fake::new().answers("work status", &gone)));
        assert!(says(&runtime).contains("This folder is gone."));
        assert!(runtime.find("open-0").is_none());
        runtime.click("more-0");
        settle(&mut runtime);
        assert!(runtime.find("unshare").is_some() && runtime.find("access").is_none());
    }

    #[test]
    fn agents_are_signed_in_in_a_terminal_and_installed_here() {
        let mut runtime = runtime(app(Fake::new()));
        open(&mut runtime, Tab::Agents);
        let shown = says(&runtime);
        assert!(shown.contains("Not signed in, version 2.1.358"), "{shown}");
        press(&mut runtime, "login-claude");
        assert_eq!(opened(&runtime)[0].0, "--dungeon=work login claude");
        let read = "--dungeon=work status --json";
        let before = runtime.state.fake().count(read);
        runtime.update(|app, _| app.came_back());
        settle(&mut runtime);
        runtime.update(|app, _| app.came_back());
        settle(&mut runtime);
        assert_eq!(runtime.state.fake().count(read), before + 1);
        press(&mut runtime, "install-codex");
        settle(&mut runtime);
        assert_eq!(changes(&runtime), ["--dungeon=work update agent codex"]);
    }

    /// Choose `item` from the menu of `id`.
    fn choose_from(runtime: &mut rune::Runtime<App>, id: &str, item: &str) {
        press(runtime, &format!("more-{id}"));
        settle(runtime);
        runtime.click(item);
        settle(runtime);
    }

    #[test]
    fn an_agent_can_be_updated_and_signed_in_again_or_without_a_code() {
        let codex = STATUS.replace(
            "\"selected\":false,\"installed\":false",
            "\"selected\":true,\"installed\":true",
        );
        let codex = codex.replace("\"signed_in\":false", "\"signed_in\":true");
        let mut runtime = runtime(app(Fake::new().answers("work status", &codex)));
        open(&mut runtime, Tab::Agents);
        // Who is signed in is not asked to do it.
        assert!(runtime.find("login-claude").is_none());
        choose_from(&mut runtime, "agent-claude", "login-again");
        choose_from(&mut runtime, "agent-codex", "login-browser");
        let opened: Vec<String> = opened(&runtime).into_iter().map(|(args, _)| args).collect();
        let wanted = [
            "--dungeon=work login claude",
            "--dungeon=work login codex --browser",
        ];
        assert_eq!(opened, wanted);
        choose_from(&mut runtime, "agent-codex", "update-agent");
        assert_eq!(changes(&runtime), ["--dungeon=work update agent codex"]);
        assert!(says(&runtime).contains("Codex is up to date."));
    }

    #[test]
    fn opencode_settings_are_chosen_by_name_and_dungeon_asks() {
        let review = vec![
            Reply::Line("Agents can read everything listed here.".into()),
            Reply::Ask(Kind::Confirm, "copy these settings"),
            Reply::Line("An agent is still working:".into()),
            Reply::Ask(Kind::Loss, "stop it and restart the dungeon"),
        ];
        let mut runtime = runtime(app(Fake::new().on("import", review, 0)));
        open(&mut runtime, Tab::Agents);
        press(&mut runtime, "opencode-copy");
        settle(&mut runtime);
        // It follows, so what is new is ticked too, but never what has to be asked for.
        press(&mut runtime, "opencode-plugins");
        press(&mut runtime, "opencode-agents");
        settle(&mut runtime);
        press(&mut runtime, "opencode-go");
        settle(&mut runtime);
        let args = "--dungeon=work import opencode -- AGENTS.md commands plugins";
        assert_eq!(changes(&runtime), [args]);
        assert!(says(&runtime).contains("Agents can read everything listed here."));
        runtime.click("question-agree");
        settle(&mut runtime);
        assert!(says(&runtime).contains("An agent is still working:"));
        assert!(runtime.find("opencode-go").is_some());
        runtime.click("question-agree");
        settle(&mut runtime);
        assert!(runtime.find("opencode-go").is_none());
        assert!(says(&runtime).contains("Copied your OpenCode settings."));
    }

    #[test]
    fn the_copy_of_opencode_settings_is_removed_only_after_a_question() {
        let mut runtime = runtime(app(Fake::new()));
        open(&mut runtime, Tab::Agents);
        press(&mut runtime, "more-opencode");
        settle(&mut runtime);
        // It follows already.
        assert!(runtime.find("opencode-follow").is_none());
        runtime.click("opencode-remove");
        settle(&mut runtime);
        assert_eq!(changes(&runtime), [""; 0]);
        runtime.click("question-agree");
        settle(&mut runtime);
        let args = "--dungeon=work import opencode --remove";
        assert_eq!(changes(&runtime), [args]);
    }

    #[test]
    fn a_copy_that_is_kept_can_follow_again_in_a_terminal() {
        let kept = STATUS.replace("\"mode\":\"follow\"", "\"mode\":\"copy\"");
        let mut runtime = runtime(app(Fake::new().answers("work status", &kept)));
        open(&mut runtime, Tab::Agents);
        assert!(says(&runtime).contains("It stays as it is when yours change."));
        choose_from(&mut runtime, "opencode", "opencode-follow");
        let args = "--dungeon=work --agent=opencode --config=follow";
        assert_eq!(opened(&runtime)[0].0, args);
    }

    #[test]
    fn opencode_settings_are_offered_only_where_dungeon_can_copy_them() {
        let now =
            "\"available\":[\"AGENTS.md\",\"opencode.json\",\"agents\",\"commands\",\"plugins\"]";
        let shows = |status: &str| {
            let mut runtime = runtime(app(Fake::new().answers("work status", status)));
            open(&mut runtime, Tab::Agents);
            runtime
        };
        assert!(STATUS.contains(now));
        // One before this was known: it takes the usual ones.
        let mut old = shows(&STATUS.replace(now, "\"other\":1"));
        press(&mut old, "opencode-copy");
        settle(&mut old);
        assert_eq!(changes(&old), ["--dungeon=work import opencode"]);
        let none = shows(&STATUS.replace(now, "\"available\":[]"));
        assert!(none.find("opencode-copy").is_none());
        let shared = shows(&STATUS.replace("\"shared\":false", "\"shared\":true"));
        assert!(says(&shared).contains("Your settings folder is shared"));
        assert!(shared.find("opencode-copy").is_none() && shared.find("more-opencode").is_none());
        let without = STATUS.replacen(
            "\"selected\":true,\"installed\":true",
            "\"selected\":false,\"installed\":false",
            1,
        );
        assert!(!says(&shows(&without)).contains("OpenCode settings"));
    }

    #[test]
    fn ssh_values_and_the_configuration_are_there_to_copy() {
        let config = "Host dungeon-work\n  Port 42022\n";
        let mut runtime = runtime(app(Fake::new().answers("ssh-config", config)));
        open(&mut runtime, Tab::Connect);
        assert!(!says(&runtime).contains("42022"));
        press(&mut runtime, "ssh-trigger");
        settle(&mut runtime);
        let shown = says(&runtime);
        for value in [
            "dungeon-work.desk",
            "127.0.0.1",
            "42022",
            "SHA256:synthetic",
        ] {
            assert!(shown.contains(value), "{value}: {shown}");
        }
        if cfg!(windows) {
            // Its `ssh` cannot use it.
            assert!(runtime.find("ssh-config").is_none());
            return;
        }
        press(&mut runtime, "ssh-config");
        settle(&mut runtime);
        assert_eq!(runtime.state.fake().count("--dungeon=work ssh-config"), 1);
        assert!(says(&runtime).contains(config.trim_end()));
        assert!(runtime.find("ssh-hosts").is_some());
    }

    /// The form for a key, with a file typed.
    fn name_key(runtime: &mut rune::Runtime<App>, removes: bool, file: &str) {
        runtime.update(|app, tx| ssh::ask_key(app, removes, tx));
        settle(runtime);
        runtime.paste(file);
        settle(runtime);
        press(runtime, "ssh-go");
        settle(runtime);
    }

    #[test]
    fn a_key_is_added_from_its_public_file_only() {
        let mut runtime = runtime(app(Fake::new()));
        open(&mut runtime, Tab::Connect);
        press(&mut runtime, "ssh-trigger");
        settle(&mut runtime);
        press(&mut runtime, "key-add");
        settle(&mut runtime);
        assert!(says(&runtime).contains("Whoever has this key can use the dungeon's logins"));
        for wrong in ["", "~/.ssh/id_ed25519", "id.pub"] {
            name_key(&mut runtime, false, wrong);
            assert!(runtime.find("ssh-wrong").is_some(), "{wrong}");
        }
        assert_eq!(changes(&runtime), [""; 0]);
        name_key(&mut runtime, false, "/home/me/.ssh/id.pub");
        let args = "--dungeon=work key --add /home/me/.ssh/id.pub";
        assert_eq!(changes(&runtime), [args]);
        assert!(says(&runtime).contains("This key can connect now."));
        assert!(runtime.find("ssh-go").is_none());
    }

    #[test]
    fn taking_access_away_is_asked_first_because_dungeon_does_not() {
        let keys = STATUS.replace("\"extra_keys\":0", "\"extra_keys\":2");
        let said = Reply::Line("Key SHA256:synthetic was not allowed.".into());
        let fake = Fake::new().answers("work status", &keys);
        let mut runtime = runtime(app(fake.on("--remove", vec![said], 0)));
        open(&mut runtime, Tab::Connect);
        press(&mut runtime, "ssh-trigger");
        settle(&mut runtime);
        let mut wanted = Vec::new();
        for (item, args) in [
            ("key-remove", "--remove /home/me/.ssh/id.pub"),
            ("key-clear", "--clear-extra"),
            ("key-rotate", "--rotate"),
        ] {
            choose_from(&mut runtime, "ssh-keys", item);
            if item == "key-remove" {
                name_key(&mut runtime, true, "/home/me/.ssh/id.pub");
            }
            assert_eq!(changes(&runtime), wanted, "{item}");
            if item == "key-remove" {
                let shown = says(&runtime);
                assert!(shown.contains("Remove this key from “work”?"), "{shown}");
                assert!(shown.contains("/home/me/.ssh/id.pub\n"), "{shown}");
            }
            runtime.click("question-agree");
            settle(&mut runtime);
            wanted.push(format!("--dungeon=work key {args}"));
            assert_eq!(changes(&runtime), wanted);
            if item == "key-remove" {
                let said = "Key SHA256:synthetic was not allowed.";
                assert!(says(&runtime).contains(said), "{}", says(&runtime));
            }
        }
    }

    #[test]
    fn what_to_paste_is_shown_whole_and_can_be_undone() {
        let script = ["sh -c '", "  echo \"a  b\"", "'"];
        let replies = script.map(|line| Reply::Output(line.into()));
        let mut runtime = runtime(app(Fake::new().on("connect", replies.into(), 0)));
        open(&mut runtime, Tab::Connect);
        for key in [
            "connect-local",
            "guide-undo",
            "connect-remote",
            "guide-undo",
        ] {
            press(&mut runtime, key);
            settle(&mut runtime);
            assert!(says(&runtime).contains("sh -c '\n  echo \"a  b\"\n'"));
        }
        let wanted = [
            "--dungeon=work connect local",
            "--dungeon=work connect local --undo",
            "--dungeon=work connect remote",
            "--dungeon=work connect remote --undo",
        ];
        assert_eq!(changes(&runtime), wanted);
        // The instructions are the answer, not a message that it worked.
        assert!(job::of(&runtime.state, "work").is_none());
    }

    #[test]
    fn details_check_for_problems_and_lead_to_the_settings() {
        // It fails when it finds one.
        let found =
            Problem::Said("-- This computer\n[failed] some changes wait\n    Restart it.".into());
        let mut runtime = runtime(app(Fake::new().refuses("doctor", found)));
        open(&mut runtime, Tab::Details);
        press(&mut runtime, "check");
        settle(&mut runtime);
        assert_eq!(runtime.state.fake().count("--dungeon=work doctor"), 1);
        let shown = says(&runtime);
        assert!(shown.contains("Some changes wait | Restart it."), "{shown}");
        assert!(shown.contains("The internet | Allowed"), "{shown}");
        press(&mut runtime, "settings…");
        assert_eq!(runtime.state.screen, Screen::Settings);
    }

    #[test]
    fn what_was_printed_before_a_command_goes_when_it_ends() {
        let fake = Fake::new()
            .answers("doctor", "-- This computer\n[ok] podman works\n")
            .answers("ssh-config", "Host dungeon-work\n");
        let mut runtime = runtime(app(fake));
        open(&mut runtime, Tab::Connect);
        press(&mut runtime, "ssh-trigger");
        settle(&mut runtime);
        runtime.update(|app, _| ssh::read_config(app, "work"));
        settle(&mut runtime);
        assert!(says(&runtime).contains("Host dungeon-work"));
        open(&mut runtime, Tab::Details);
        press(&mut runtime, "check");
        settle(&mut runtime);
        assert!(says(&runtime).contains("Podman works"));
        runtime.update(|app, tx| restart(app, "work", tx));
        settle(&mut runtime);
        assert!(!says(&runtime).contains("Podman works"));
        open(&mut runtime, Tab::Connect);
        assert!(!says(&runtime).contains("Host dungeon-work"));
    }

    #[test]
    fn enter_runs_nothing_while_a_command_changes_the_dungeon() {
        let mut runtime = runtime(app(Fake::new().on("reload", vec![Reply::Hang], 0)));
        pick(&mut runtime, 0, "run-here");
        type_in(&mut runtime, "run-command", "npm test");
        runtime.update(|app, tx| restart(app, "work", tx));
        settle(&mut runtime);
        runtime.key(rune::Key::Enter.into());
        settle(&mut runtime);
        assert!(opened(&runtime).is_empty());
        assert!(runtime.find("run-go").is_some());
    }

    #[test]
    fn keys_of_another_computer_are_told_apart_from_those_of_this_one() {
        let keys = STATUS.replace("\"extra_keys\":0", "\"extra_keys\":1");
        let mut runtime = runtime(app(Fake::new().answers("work status", &keys)));
        runtime.update(|app, _| {
            let host = crate::computers::Host::new("box").unwrap();
            app.computers.add(host).unwrap();
        });
        settle(&mut runtime);
        open(&mut runtime, Tab::Connect);
        press(&mut runtime, "ssh-trigger");
        settle(&mut runtime);
        press(&mut runtime, "key-add");
        settle(&mut runtime);
        let shown = says(&runtime);
        assert!(shown.contains("Public key on box"), "{shown}");
        assert!(shown.contains("use “From another computer”"), "{shown}");
        choose_from(&mut runtime, "ssh-keys", "key-clear");
        let shown = says(&runtime);
        assert!(shown.contains("includes this computer"), "{shown}");
        assert!(shown.contains("for apps on box."), "{shown}");
    }

    #[test]
    fn a_late_answer_of_the_file_dialog_does_not_open_the_form_again() {
        let mut runtime = runtime(app(Fake::new()));
        open(&mut runtime, Tab::Connect);
        press(&mut runtime, "ssh-trigger");
        settle(&mut runtime);
        let mut form = |close: bool| {
            press(&mut runtime, "key-add");
            settle(&mut runtime);
            press(&mut runtime, "ssh-file-choose");
            if close {
                press(&mut runtime, "ssh-cancel");
            }
            let file = Some("/home/me/.ssh/id.pub".into());
            runtime.resolve_file_dialog(file).unwrap();
            settle(&mut runtime);
            says(&runtime).contains("/home/me/.ssh/id.pub")
        };
        assert!(!form(true));
        assert!(form(false));
    }

    #[test]
    fn a_copy_without_changes_has_nothing_to_apply() {
        let mut runtime = runtime(app(Fake::new().answers("diff", "")));
        runtime.click("changes-1");
        settle(&mut runtime);
        assert!(says(&runtime).contains("No files changed"));
        assert!(runtime.find("changes-apply").is_none());
    }

    #[test]
    fn a_configuration_that_windows_cannot_use_is_not_offered() {
        let file = "/home/me/.config/dungeon/envs/work/id_ed25519";
        assert!(STATUS.contains(file));
        let windows = STATUS.replace(file, r"C:\\Users\\Me\\.ssh\\dungeon\\default");
        let mut runtime = runtime(app(Fake::new().answers("work status", &windows)));
        open(&mut runtime, Tab::Connect);
        press(&mut runtime, "ssh-trigger");
        settle(&mut runtime);
        assert!(says(&runtime).contains(r"C:\Users\Me\.ssh\dungeon\default"));
        assert!(runtime.find("key-add").is_some() && runtime.find("ssh-config").is_none());
    }

    #[test]
    fn an_open_form_has_the_only_main_button() {
        let mut runtime = runtime(app(Fake::new()));
        choose(&mut runtime, "scratch");
        let asks = |app: &App| app.dungeons.page.asks(selected(app).unwrap());
        assert!(!asks(&runtime.state));
        runtime.click("run-more");
        settle(&mut runtime);
        runtime.click("run");
        settle(&mut runtime);
        assert!(asks(&runtime.state));
        open(&mut runtime, Tab::Connect);
        assert!(!asks(&runtime.state));
    }

    #[test]
    fn limits_that_are_not_in_effect_are_told_first() {
        let status = STATUS.replace("\"in_effect\":true", "\"in_effect\":false");
        let calm = LIST.replacen("\"restart_needed\":true", "\"restart_needed\":false", 1);
        for list in [LIST, &calm] {
            let fake = Fake::new().lists(Ok(list)).answers("work status", &status);
            let mut runtime = runtime(app(fake));
            let shown = says(&runtime);
            assert!(shown.contains("Some limits are not in effect"), "{shown}");
            // One notice and one button, with what waits if something does.
            assert!(!shown.contains("Changes are waiting"), "{shown}");
            assert_eq!(shown.contains("The safe copy trial is added"), list == LIST);
            assert!(shown.contains("A restart stops running agents and shells"));
            runtime.click("restart");
            assert_eq!(changes(&runtime), ["--dungeon=work reload"]);
        }
    }

    #[test]
    fn what_was_shown_of_one_dungeon_is_not_shown_of_another() {
        let mut runtime = runtime(app(Fake::new().answers("diff", "M\tx\n")));
        runtime.click("changes-1");
        open(&mut runtime, Tab::Agents);
        choose(&mut runtime, "scratch");
        let page = &runtime.state.dungeons.page;
        assert!(page.changes.is_none() && page.tab == Tab::Work);
        assert!(!says(&runtime).contains("A restart stops"));
    }
}
