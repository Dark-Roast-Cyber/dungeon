//! Your dungeons: their rows in the sidebar, and the chosen one with its folders, agents
//! and what can be done with it.

use std::rc::Rc;

use rune::{El, Tx, col, row, text};
use rune_kit::shell::{RowStatus, SidebarRow};
use rune_kit::{Callout, Kit, SegmentedControl};

use crate::app::App;
use crate::dungeon::{self, Dungeon, Folder};
use crate::job::{self, Task};
use crate::look::{NEAR, SIDEBAR_ROW};
use crate::screens::Screen;
use crate::ui::{self, Confirm, Look};

#[derive(Default)]
pub struct State {
    /// By name: a dungeon that goes away must not make a button act on another one.
    pub selected: Option<String>,
    /// The agent to open, when there are several.
    pub agent: Option<String>,
}

impl State {
    /// The list was read. The first time, show the first dungeon.
    pub fn listed(&mut self, dungeons: &[Dungeon], first: bool) {
        if self.selected.is_none() && first {
            self.selected = dungeons.first().map(|dungeon| dungeon.name.clone());
        }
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
    let rows = app.list.iter().map(|dungeon| {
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
                app.screen = Screen::Dungeons;
                app.dungeons.selected = Some(name.clone());
            });
        if job::is_working(app, &dungeon.name) {
            row = row.status(RowStatus::Busy);
        } else {
            row = row.detail(ui::line(&status));
        }
        k.focus_ring(row.build(k), 2.0, -2.0).label(label).key(key)
    });
    rows.collect()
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

fn start(app: &mut App, name: &str, tx: &mut Tx) {
    job::start(
        app,
        task(name, &["start"], ["Start", "Starting", "Started"]),
        tx,
    );
}

fn restart(app: &mut App, name: &str, tx: &mut Tx) {
    let verb = ["Restart", "Restarting", "Restarted"];
    job::start(app, task(name, &["reload"], verb), tx);
}

/// Dungeon asks only when agents are kept running without a window, so this does.
fn stop(app: &mut App, name: &str, _: &mut Tx) {
    let about = name.to_owned();
    app.confirm = Some(Confirm {
        title: format!("Stop {name}?"),
        about: "Agents and shells in it end. Logins, sessions and files are kept.".into(),
        action: "Stop".into(),
        refuse: "Cancel",
        run: Rc::new(move |app, tx| {
            let verb = ["Stop", "Stopping", "Stopped"];
            job::start(app, task(&about, &["stop"], verb), tx);
        }),
    });
}

/// Dungeon asks, after it has said what is lost.
fn delete(app: &mut App, name: &str, tx: &mut Tx) {
    let verb = ["Delete", "Deleting", "Deleted"];
    job::start(app, task(name, &["destroy"], verb), tx);
}

/// The agent that opens: the chosen one if this dungeon has it, else its first.
fn agent<'a>(app: &'a App, dungeon: &'a Dungeon) -> Option<&'a str> {
    let chosen = app.dungeons.agent.as_ref();
    let chosen = chosen.filter(|agent| dungeon.agents.contains(agent));
    chosen.or(dungeon.agents.first()).map(String::as_str)
}

fn open(app: &mut App, name: &str, folder: Option<&Folder>) {
    let Some(dungeon) = app.list.iter().find(|dungeon| dungeon.name == name) else {
        return;
    };
    let mut args = vec![format!("--dungeon={name}")];
    args.extend(agent(app, dungeon).map(|agent| format!("--agent={agent}")));
    if folder.is_some_and(Folder::is_copy) {
        args.push("--safe".into());
    }
    let place = folder.map(|folder| folder.place(app.is_remote()));
    app.terminal(&args, place.as_deref());
}

type Press = fn(&mut App, &str, &mut Tx);

fn act(k: &Kit, name: &str, label: &str, look: Look, off: bool, press: Press) -> El {
    let about = name.to_owned();
    let button = ui::button(label, look).disabled(off);
    let button = button.on_press(move |app: &mut App, tx: &mut Tx| press(app, &about, tx));
    button.build(k).key(label.to_lowercase())
}

pub fn view(app: &App, k: &Kit) -> El {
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
    if let Some(dungeon) = selected(app) {
        return detail(app, k, dungeon);
    }
    if app.list.is_empty() {
        let create = ui::button("Create your first dungeon", Look::Main);
        let create = create.on_press(|app: &mut App, _: &mut Tx| app.screen = Screen::Create);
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

fn detail(app: &App, k: &Kit, dungeon: &Dungeon) -> El {
    let name = dungeon.name.as_str();
    let busy = job::is_working(app, name);
    let mut parts = vec![head(k, dungeon, busy)];
    if let Some(problem) = &app.unreadable {
        let (title, about) = super::computers::explain(problem);
        let about = format!("{about}\nWhat you see here may be out of date.");
        let again = ui::button("Try again", Look::Plain);
        let again = again.on_press(|app: &mut App, _: &mut Tx| app.try_again());
        let again = again.build(k).key("try-again");
        parts.push(ui::banner(k, title, &about, [again]).key("unreadable"));
    }
    parts.extend(job::panel(app, k, name));
    if let Some(error) = &dungeon.error {
        let title = "Dungeon cannot use this one";
        parts.push(ui::banner(k, title, error, []).key("dungeon-error"));
    }
    if dungeon.needs_restart() && !busy {
        let about = "They apply once you restart it. Logins, sessions and files are kept.";
        let restart = act(k, name, "Restart", Look::Plain, false, restart);
        let callout = Callout::warning().title("Changes are waiting for a restart");
        parts.push(
            callout
                .description(about)
                .action(restart)
                .build(k)
                .key("waiting"),
        );
    }
    // Without a state, every command would only repeat the error.
    if dungeon.state.is_some() {
        parts.push(folders(app, k, dungeon, busy));
        let command = format!("dungeon -d {name}");
        parts.push(
            col()
                .w_full()
                .gap(NEAR)
                .child(ui::note(k, "The same in a terminal:"))
                .child(ui::copyable(k, "command", "the command", &command)),
        );
        let about = "Its logins, sessions, agents and safe copies go. Your shared folders stay.";
        let delete = act(k, name, "Delete…", Look::Danger, busy, delete);
        let row = ui::item(k, "Delete this dungeon", about, delete.key("delete"));
        parts.push(ui::section(k, "", [row]));
    }
    ui::page(k, &format!("detail-{name}"), parts)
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

/// Where agents can work, each with a button that opens one there.
fn folders(app: &App, k: &Kit, dungeon: &Dungeon, busy: bool) -> El {
    let agent = agent(app, dungeon).map_or_else(|| "an agent".into(), dungeon::agent);
    let button = |key: String, place: &str, look, folder: Option<Folder>| {
        let name = dungeon.name.clone();
        let button = ui::button("Open", look).disabled(busy);
        let button = button.on_press(move |app: &mut App, _: &mut Tx| {
            open(app, &name, folder.as_ref());
        });
        let label = format!("Open {agent} in {place}");
        button.help(label.clone()).build(k).label(label).key(key)
    };
    let mut rows = Vec::new();
    if dungeon.agents.len() > 1 {
        let names: Vec<String> = dungeon.agents.iter().map(|a| dungeon::agent(a)).collect();
        let agents = dungeon.agents.clone();
        let at = names.iter().position(|name| *name == agent);
        let choice = SegmentedControl::new(&names, at)
            .key("agent")
            .label("Agent")
            .fit();
        let choice = choice.on_pick(move |app: &mut App, at, _: &mut Tx| {
            app.dungeons.agent = agents.get(at).cloned();
        });
        rows.push(ui::item(
            k,
            "Agent",
            "Opens in a terminal window.",
            choice.build(k),
        ));
    }
    for (at, folder) in dungeon.folders.iter().enumerate() {
        let mut place = ui::line(&app.tilde(&folder.path));
        if !folder
            .path
            .file_name()
            .is_some_and(|name| *name == *folder.name)
        {
            place = format!("{place} as {}", ui::line(&folder.name));
        }
        let look = if at == 0 { Look::Main } else { Look::Plain };
        let open = button(format!("open-{at}"), &place, look, Some(folder.clone()));
        rows.push(ui::item(k, &place, &ui::line(folder.about()), open));
    }
    if dungeon.folders.is_empty() {
        let about = "Agents cannot see any of your files yet.";
        let open = button("open".into(), "the dungeon", Look::Main, None);
        rows.push(ui::item(k, "No shared folders", about, open));
    }
    ui::section(k, "Work in it", rows)
}

#[cfg(feature = "tooling")]
pub enum Scene {
    Working,
    Question,
    Failed,
}

#[cfg(feature = "tooling")]
pub fn scene(app: &mut App, scene: Scene) {
    use crate::cli::Kind;
    use crate::fake::{Fake, Reply, show};
    let line = |text: &str| Reply::Line(text.into());
    let replies = match scene {
        Scene::Working => vec![
            line("Building the system image ..."),
            line("step 3/12  00:41"),
            Reply::Hang,
        ],
        Scene::Question => vec![
            line(
                "This permanently deletes dungeon \"work\": its logins, sessions, agents, settings",
            ),
            line("and safe copies, including changes in them you have not applied."),
            line("Your shared folders stay as they are."),
            Reply::Ask(Kind::Loss, "delete it"),
            line(""),
        ],
        Scene::Failed => vec![line(
            "dungeon: Podman cannot start it: no space left on device",
        )],
    };
    let word = match scene {
        Scene::Question => "destroy",
        _ => "reload",
    };
    show(app, Fake::new().on(word, replies, 1));
    let tx = &mut Tx::default();
    match scene {
        Scene::Question => delete(app, "work", tx),
        _ => restart(app, "work", tx),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::{app, key_of_focus, launched, runtime, says, settle};
    use crate::cli::{Kind, Problem};
    use crate::fake::{Fake, LIST, Reply};

    fn choose(runtime: &mut rune::Runtime<App>, name: &str) {
        runtime.click(&format!("dungeon-{name}"));
        settle(runtime);
    }

    /// The commands that change something.
    fn changes(runtime: &rune::Runtime<App>) -> Vec<String> {
        let ran = runtime.state.fake().ran();
        ran.into_iter()
            .filter(|args| args != "list --json")
            .collect()
    }

    #[test]
    fn only_what_applies_is_offered() {
        let mut runtime = runtime(app(Fake::new()));
        for (name, offered, missing) in [
            (
                "work",
                &["restart", "stop", "delete", "open-2"][..],
                &["start"][..],
            ),
            (
                "scratch",
                &["start", "open", "delete"],
                &["stop", "restart"],
            ),
            ("new", &["start", "open-0"], &["stop", "restart"]),
            (
                "broken",
                &["dungeon-error"],
                &["start", "stop", "delete", "open"],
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
        runtime.click("delete");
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
        let opened: Vec<(String, String)> = launched(&runtime)
            .iter()
            .map(|launch| {
                let args: Vec<_> = launch
                    .args
                    .iter()
                    .map(|arg| arg.to_string_lossy())
                    .collect();
                (args.join(" "), launch.folder.display().to_string())
            })
            .collect();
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
        assert!(
            shown.contains("~/src/app") || shown.contains("/home/me/src/app"),
            "{shown}"
        );
    }

    #[test]
    fn without_dungeons_one_can_be_created() {
        let mut runtime = runtime(app(Fake::new().lists(Ok("[]"))));
        runtime.click("create-first");
        assert_eq!(runtime.state.screen, Screen::Create);
    }
}
