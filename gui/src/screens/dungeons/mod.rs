//! Your dungeons: their rows in the sidebar, and the page of the chosen one. What people do
//! daily is on top, and the rest in sections that open:
//!
//! | To change | Look in |
//! | --- | --- |
//! | What is known about the dungeon, and when it is read | `facts.rs` |
//! | Shared folders, safe copies, opening an agent or a shell | `folders.rs` |
//! | Signing in and installing agents | `agents.rs` |
//! | Desktop apps and other computers | `connect.rs` |
//! | SSH, limits, checks, deleting | `details.rs` |
//! | Starting, stopping, changes that wait | here |

mod agents;
mod connect;
mod details;
mod facts;
mod folders;

use std::rc::Rc;

use rune::{El, Tx, col, el, row, text};
use rune_kit::shell::{RowStatus, SidebarRow};
use rune_kit::{Callout, Collapsible, Kit};

use crate::app::App;
use crate::cli::Problem;
use crate::dungeon::Dungeon;
use crate::job::{self, Task, Then};
use crate::look::{HAIR, INSET, NEAR, ROW, SIDEBAR_ROW};
use crate::screens::Screen;
use crate::ui::{self, Confirm, Look, Output};

#[derive(Default)]
pub struct State {
    /// By name: a dungeon that goes away must not make a button act on another one.
    pub selected: Option<String>,
    /// The agent to open, when there are several.
    pub agent: Option<String>,
    page: Page,
    /// Counts what was asked about dungeons.
    turn: u32,
}

/// What the page of one dungeon shows. Another dungeon starts with a new one.
#[derive(Default)]
struct Page {
    name: String,
    reading: facts::Reading,
    /// The sections that are open.
    open: Vec<Place>,
    /// Where the last command was started, and its progress is shown.
    place: Option<Place>,
    /// The folder whose menu is open, by [`folders::id`]: the list can change below it.
    menu: Option<String>,
    form: folders::Form,
    /// The safe copy whose changes are shown.
    changes: Option<(String, Shown)>,
    guide: Option<connect::Guide>,
    /// What the check for problems said.
    checked: Option<Shown>,
}

/// A part of the page.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Place {
    Work,
    Agents,
    Connect,
    Details,
}

/// Text of a command that only reads.
enum Shown {
    Reading,
    Text(Output),
    Failed(Problem),
}

impl Shown {
    fn view(&self, k: &Kit, key: &str) -> El {
        match self {
            Self::Reading => ui::note(k, "One moment …").role("status"),
            Self::Text(text) => text.view(k, key),
            Self::Failed(problem) => ui::banner(k, "That did not work", &job::told(problem), []),
        }
    }
}

impl State {
    /// The list was read. The first time, show the first dungeon.
    pub fn listed(&mut self, dungeons: &[Dungeon], first: bool) {
        if self.selected.is_none() && first {
            self.selected = dungeons.first().map(|dungeon| dungeon.name.clone());
        }
    }
}

/// The screen was opened or a command has ended: read about the chosen dungeon.
pub fn load(app: &mut App) {
    let Some(name) = app.dungeons.selected.clone() else {
        return;
    };
    if app.dungeons.page.name != name {
        app.dungeons.page = Page {
            name: name.clone(),
            ..Page::default()
        };
    }
    // It may have been deleted.
    if !app.ready || app.list.iter().any(|dungeon| dungeon.name == name) {
        facts::read(app);
    }
}

/// The list was read, which happens every few seconds.
pub fn list_read(app: &mut App) {
    let Some(dungeon) = selected(app) else {
        return;
    };
    let page = &app.dungeons.page;
    if page.name != dungeon.name || page.reading.is_old(dungeon) {
        load(app);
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
            row = row.status(RowStatus::Busy);
        } else {
            row = row.detail(ui::line(&status));
        }
        k.focus_ring(row.build(k), 2.0, -2.0).label(label).key(key)
    });
    rows.chain(ui::more(k, app.list.len(), "dungeon")).collect()
}

fn task(name: &str, args: &[&str], verb: [&str; 3]) -> Task {
    let [ask, doing, done] = verb;
    Task {
        about: name.into(),
        args: args.iter().map(ToString::to_string).collect(),
        asks: format!("{ask} {name}?"),
        doing: format!("{doing} {name}"),
        done: format!("{done} {name}."),
    }
}

/// Start `task`, with its progress in `place`.
fn run(app: &mut App, place: Place, task: Task, tx: &mut Tx) {
    app.dungeons.page.place = Some(place);
    job::start(app, task, tx);
}

fn run_then(app: &mut App, place: Place, task: Task, then: Then, tx: &mut Tx) {
    app.dungeons.page.place = Some(place);
    job::start_then(app, task, then, tx);
}

fn start(app: &mut App, name: &str, tx: &mut Tx) {
    let task = task(name, &["start"], ["Start", "Starting", "Started"]);
    run(app, Place::Work, task, tx);
}

pub fn restart(app: &mut App, name: &str, tx: &mut Tx) {
    let verb = ["Restart", "Restarting", "Restarted"];
    let task = task(name, &["reload"], verb);
    run(app, Place::Work, task, tx);
}

/// Dungeon asks only when agents are kept running without a window, so this does.
fn stop(app: &mut App, name: &str, _: &mut Tx) {
    let mut about = "Agents and shells in it end. Logins, sessions and files are kept.".to_owned();
    if let Some(running) = selected(app).and_then(|dungeon| running(app, dungeon)) {
        about.push_str(&format!("\nRunning now: {running}"));
    }
    let task = task(name, &["stop"], ["Stop", "Stopping", "Stopped"]);
    app.confirm = Some(Confirm {
        title: format!("Stop {name}?"),
        about,
        action: "Stop".into(),
        refuse: "Cancel",
        run: Rc::new(move |app, tx| {
            run(app, Place::Work, task.clone(), tx);
        }),
    });
}

/// Dungeon asks, after it has said what is lost.
fn delete(app: &mut App, name: &str, tx: &mut Tx) {
    let verb = ["Delete", "Deleting", "Deleted"];
    let task = task(name, &["destroy"], verb);
    run(app, Place::Details, task, tx);
}

/// What works in it now, on one line.
fn running(app: &App, dungeon: &Dungeon) -> Option<String> {
    let running = facts::of(app, dungeon)?.running.as_ref()?;
    (dungeon.is_running() && !running.is_empty()).then(|| ui::line(&running.join(", ")))
}

type Press = fn(&mut App, &str, &mut Tx);

fn act(k: &Kit, name: &str, label: &str, look: Look, off: bool, press: Press) -> El {
    let about = name.to_owned();
    let button = ui::button(label, look).disabled(off);
    let button = button.on_press(move |app: &mut App, tx: &mut Tx| press(app, &about, tx));
    button.build(k).key(label.to_lowercase())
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
    parts.push(head(k, dungeon, busy));
    if let Some(problem) = &app.unreadable {
        let (title, about) = super::computers::explain(problem);
        let about = format!("{about}\nWhat you see here may be out of date.");
        let again = ui::button("Try again", Look::Plain);
        let again = again.on_press(|app: &mut App, _: &mut Tx| app.try_again());
        let again = again.build(k).key("try-again");
        parts.push(ui::banner(k, title, &about, [again]).key("unreadable"));
    }
    // A command's progress is where it was started, if that can be seen.
    let place = page.place.filter(|place| page.open.contains(place));
    let mut panel = job::panel(app, k, name);
    if place.is_none() {
        parts.extend(panel.take());
    }
    if let Some(error) = &dungeon.error {
        let title = "Dungeon cannot use this one";
        parts.push(ui::banner(k, title, error, []).key("dungeon-error"));
    }
    parts.extend(details::warning(app, k, dungeon, busy));
    if dungeon.needs_restart() && !busy {
        parts.push(waiting(app, k, dungeon));
    }
    // Without a state, every command would only repeat the error.
    if dungeon.state.is_some() {
        parts.push(folders::view(app, k, dungeon, busy, layer));
        let sections: [(Place, &str, String, Rows); 3] = [
            (
                Place::Agents,
                "Agents",
                agents::summary(app, dungeon),
                agents::view,
            ),
            (
                Place::Connect,
                "Use it in other apps",
                connect::summary(app, dungeon).into(),
                connect::view,
            ),
            (
                Place::Details,
                "Details",
                "Checks, settings, SSH and limits".into(),
                details::view,
            ),
        ];
        let mut folds = col().w_full().gap(NEAR);
        for (at, title, about, rows) in sections {
            let mut content = Vec::new();
            if page.open.contains(&at) {
                if place == Some(at) {
                    content.extend(panel.take().map(|panel| ui::block([panel])));
                }
                content.extend(rows(app, k, dungeon, busy));
            }
            folds = folds.child(fold(k, at, title, &about, content));
        }
        parts.push(folds);
    }
    parts.extend(details::less(app, k, dungeon));
    ui::page(k, &format!("detail-{name}"), parts)
}

type Rows = fn(&App, &Kit, &Dungeon, bool) -> Vec<El>;

/// A card that opens to show `rows`. Without any it is closed.
fn fold(k: &Kit, place: Place, title: &str, about: &str, rows: Vec<El>) -> El {
    let key = format!("{place:?}").to_lowercase();
    let (font, base) = (k.ty.ui_medium, k.c.text_base);
    let (name, note) = (title.to_owned(), ui::note(k, about).truncate());
    let words = move |_, _| {
        let name = text(name).font(font).color(base).truncate();
        // The header has an empty part that grows too, and would take half.
        let words = col().grow(1000.0).min_w(0.0).gap(HAIR);
        words.child(name).child(note)
    };
    let (head, content) = Collapsible::new(title, !rows.is_empty())
        .key(key.clone())
        .title_with(words)
        .arrow_always()
        .arrow_end()
        .grow_header()
        .radius(k.radius.lg)
        .focus_ring_inset()
        .on_toggle(move |app: &mut App| {
            let open = &mut app.dungeons.page.open;
            match open.iter().position(|at| *at == place) {
                Some(at) => drop(open.remove(at)),
                None => open.push(place),
            }
        })
        .child(el().w_full().h(1.0).fill(k.c.border_weak).a11y_hidden())
        .child(ui::rows(k, rows))
        .build_parts(k);
    let head = head.px(INSET).min_h(k.text_size(ROW));
    col()
        .key(key)
        .w_full()
        .radius(k.radius.lg)
        .fill(k.c.layer_01)
        .border(1.0, k.c.border_weak)
        .child(head)
        .children(content)
}

/// Changes that wait for a restart, and what a restart would stop.
fn waiting(app: &App, k: &Kit, dungeon: &Dungeon) -> El {
    let changes = facts::of(app, dungeon).map(|facts| facts.restart.changes.as_slice());
    let mut about: String = changes
        .unwrap_or_default()
        .iter()
        .map(|change| format!("• {}\n", ui::line(change)))
        .collect();
    about.push_str("They apply once you restart it. Logins, sessions and files are kept.");
    if let Some(running) = running(app, dungeon) {
        about.push_str(&format!("\nA restart stops: {running}"));
    }
    let restart = act(k, &dungeon.name, "Restart", Look::Plain, false, restart);
    Callout::warning()
        .title("Changes are waiting for a restart")
        .description(about)
        .wrap_anywhere()
        .action(restart)
        .build(k)
        .key("waiting")
}

fn head(k: &Kit, dungeon: &Dungeon, busy: bool) -> El {
    let name = dungeon.name.as_str();
    let status = text(ui::line(&dungeon.status())).font(k.ty.ui);
    let words = row()
        .grow(1.0)
        .min_w(0.0)
        .gap(crate::look::TIGHT)
        .center_y()
        .child(ui::dot(k, dungeon))
        .child(status.color(k.c.text_muted).truncate().key("status"));
    let head = row().w_full().gap(NEAR).center_y().child(words);
    if dungeon.state.is_none() {
        head
    } else if dungeon.is_running() {
        let stop = act(k, name, "Stop", Look::Plain, busy, stop);
        if dungeon.needs_restart() {
            return head.child(stop);
        }
        let restart = act(k, name, "Restart", Look::Plain, busy, restart);
        head.child(restart).child(stop)
    } else if dungeon.needs_restart() {
        // Dungeon starts it only together with its changes: the button is beside them.
        head
    } else {
        head.child(act(k, name, "Start", Look::Plain, busy, start))
    }
}

#[cfg(feature = "tooling")]
pub enum Scene {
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
    Agents,
    Connect,
    ConnectRemote,
    Details,
    Stopped,
    /// Everything that can be wrong at once.
    Wrong,
}

#[cfg(feature = "tooling")]
pub fn scene(app: &mut App, scene: Scene) {
    use crate::cli::Kind;
    use crate::fake::{Fake, LIST, Reply, STATUS, show};
    const WORK: &str = "--dungeon=work status --json";
    const DIFF: &str = "modified  src/main.rs\n@@ -1,4 +1,5 @@\n fn main() {\n-    println!(\"hi\");\n\
        +    let name = std::env::args().nth(1);\n+    println!(\"hi {name:?}\");\n }\n\nadded  \
        notes.md\n@@ -0,0 +1 @@\n+Ideas\n\nM\tsrc/main.rs\nA\tnotes.md\n";
    const CHECKED: &str = "-- This computer\n[ok] ssh is installed\n[ok] your settings can be read\n\n\
        -- Dungeon \"work\"\n[ok] podman works\n[failed] the dungeon runs with your current settings\n\
        \u{20}   Some changes are waiting for a restart.\n\n[failed] 1 problem found.\n";
    let line = |text: &str| Reply::Line(text.into());
    let output = |text: &str| Reply::Output(text.into());
    let calm = (
        LIST.replacen("\"restart_needed\":true", "\"restart_needed\":false", 1),
        STATUS.replacen("\"needed\":true", "\"needed\":false", 1),
    );
    let quiet = || Fake::new().lists(Ok(&calm.0)).answers(WORK, &calm.1);
    let fake = match scene {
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
            let long = format!("{DIFF}+{}\n", "let packed=1;".repeat(200));
            quiet().answers("diff -- trial", &long)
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
        Scene::Details => quiet().answers("doctor", CHECKED),
        Scene::Menu | Scene::Share | Scene::Agents | Scene::Stopped => quiet(),
    };
    show(app, fake);
    let name = match scene {
        Scene::Stopped => "scratch",
        _ => "work",
    };
    app.dungeons.selected = Some(name.into());
    load(app);
    let tx = &mut Tx::default();
    let page = &mut app.dungeons.page;
    match scene {
        Scene::Question | Scene::LongQuestion => delete(app, name, tx),
        Scene::Elsewhere => delete(app, "play", tx),
        Scene::Working | Scene::Failed => restart(app, name, tx),
        Scene::Older => page.open = vec![Place::Agents],
        Scene::Wrong => page.open = vec![Place::Connect],
        Scene::Menu => page.menu = Some("live-app".into()),
        Scene::Share => page.form.open = true,
        Scene::Changes => folders::see_changes(app, name, "trial"),
        Scene::Agents | Scene::Stopped => page.open = vec![Place::Agents],
        Scene::Connect | Scene::ConnectRemote => {
            page.open = vec![Place::Connect];
            connect::connect(app, name, matches!(scene, Scene::ConnectRemote), false, tx);
        }
        Scene::Details => {
            page.open = vec![Place::Details];
            details::check(app, name);
        }
    }
}

#[cfg(test)]
mod tests {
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
        let reads = ["list --json", "status --json", " diff ", " doctor"];
        ran.into_iter()
            .filter(|args| !reads.iter().any(|read| args.contains(read)))
            .collect()
    }

    /// Open only one section.
    fn open(runtime: &mut rune::Runtime<App>, place: Place) {
        runtime.update(|app, _| app.dungeons.page.open = vec![place]);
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
                &["stop", "open-2", "waiting", "changes-1"][..],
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
        assert!(!says(&runtime).contains('\u{1b}'));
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
        open(&mut runtime, Place::Details);
        press(&mut runtime, "delete");
        settle(&mut runtime);
        assert!(says(&runtime).contains("Delete work?"));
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
        assert!(shown.contains("• The safe copy trial is added"), "{shown}");
        assert!(
            shown.contains("A restart stops: claude (running 01:02)"),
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
        assert!(runtime.find("waiting").is_some());
        runtime.click("open-0");
        assert_eq!(launched(&runtime).len(), 1);
        open(&mut runtime, Place::Agents);
        for key in ["login-claude", "install-codex"] {
            assert!(runtime.find(key).is_some(), "{key}");
        }
    }

    #[test]
    fn a_folder_is_shared_for_editing_reading_or_as_a_copy() {
        for (access, wanted) in [
            (0, "--dungeon=work share -- /srv/-a b"),
            (1, "--dungeon=work share --read-only -- /srv/-a b"),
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
        runtime.update(|app, _| app.dungeons.page.form = form("/srv/new", 2));
        settle(&mut runtime);
        runtime.click("share-go");
        let args = "--dungeon=work --agent=opencode --safe".to_owned();
        assert_eq!(opened(&runtime), [(args, "/srv/new".to_owned())]);
        assert_eq!(changes(&runtime), [""; 0]);
    }

    fn form(folder: &str, access: usize) -> folders::Form {
        let mut form = folders::Form::new(access);
        form.folder = rune::TextEdit::new(folder);
        form
    }

    #[test]
    fn a_folder_that_did_not_get_shared_stays_typed() {
        let fails = vec![Reply::Error("no such folder".into())];
        let mut runtime = runtime(app(Fake::new().on("share", fails, 1)));
        runtime.update(|app, _| app.dungeons.page.form = form("/srv/typo", 0));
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
        assert!(says(&runtime).contains("Let agents only read ~/src/app?"));
        runtime.click("question-agree");
        settle(&mut runtime);
        pick(&mut runtime, 2, "access");
        assert!(says(&runtime).contains("Let agents edit ~/src/docs?"));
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
        assert!(says(&runtime).contains("M    src/main.rs"));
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
            app.dungeons.page.form = form("/home/me/src/docs/more", 2);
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
        open(&mut runtime, Place::Agents);
        let shown = says(&runtime);
        assert!(shown.contains("Version 2.1.358, not signed in"), "{shown}");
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

    #[test]
    fn what_to_paste_is_shown_whole_and_can_be_undone() {
        let script = ["sh -c '", "  echo \"a  b\"", "'"];
        let replies = script.map(|line| Reply::Output(line.into()));
        let mut runtime = runtime(app(Fake::new().on("connect", replies.into(), 0)));
        open(&mut runtime, Place::Connect);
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
        let found = Problem::Said("[failed] ssh is installed".into());
        let mut runtime = runtime(app(Fake::new().refuses("doctor", found)));
        open(&mut runtime, Place::Details);
        press(&mut runtime, "check");
        settle(&mut runtime);
        assert_eq!(runtime.state.fake().count("--dungeon=work doctor"), 1);
        let shown = says(&runtime);
        assert!(shown.contains("[failed] ssh is installed"), "{shown}");
        assert!(
            shown.contains("dungeon-work.desk") && shown.contains("42022"),
            "{shown}"
        );
        press(&mut runtime, "settings…");
        assert_eq!(runtime.state.screen, Screen::Settings);
    }

    #[test]
    fn limits_that_are_not_in_effect_are_told_first() {
        let status = STATUS.replace("\"in_effect\":true", "\"in_effect\":false");
        let runtime = runtime(app(Fake::new().answers("work status", &status)));
        assert!(runtime.find("limits-warning").is_some());
    }

    #[test]
    fn what_was_shown_of_one_dungeon_is_not_shown_of_another() {
        let mut runtime = runtime(app(Fake::new().answers("diff", "M\tx\n")));
        runtime.click("changes-1");
        open(&mut runtime, Place::Agents);
        choose(&mut runtime, "scratch");
        let page = &runtime.state.dungeons.page;
        assert!(page.changes.is_none() && page.open.is_empty());
        assert!(!says(&runtime).contains("A restart stops"));
    }
}
