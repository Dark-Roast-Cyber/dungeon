//! The agents of a dungeon: their versions, signing in, installing and updating them.

use rune::{El, Tx, row};
use rune_kit::Kit;

use super::facts::{self, Agent, Facts};
use super::{More, opencode, task};
use crate::app::App;
use crate::dungeon::{self, Dungeon};
use crate::job;
use crate::look::NEAR;
use crate::ui::{self, Look};

/// The names that `login` and `update agent` take.
const KNOWN: [&str; 3] = ["opencode", "claude", "codex"];

/// What `dungeon login` takes instead of a code, where an organization has switched codes off.
const BROWSER: &str = "--browser";

/// An agent that the user did not choose, where it is not known whether it is there anyway.
const ELSEWHERE: &str = "Not used in this dungeon";

fn sign_in(app: &mut App, name: &str, agent: &str, how: Option<&str>) {
    let mut args = vec![format!("--dungeon={name}"), "login".into(), agent.into()];
    args.extend(how.map(Into::into));
    app.terminal(&args, None);
}

/// Dungeon installs an agent and updates it with the same command.
fn install(app: &mut App, name: &str, agent: &str, is_there: bool, tx: &mut Tx) {
    let shown = dungeon::agent(agent);
    let mut task = task(name, &["update", "agent", agent], [""; 3]);
    (task.asks, task.doing, task.done) = if is_there {
        (
            format!("Update {shown}?"),
            format!("Updating {shown}"),
            format!("{shown} is up to date."),
        )
    } else {
        (
            format!("Install {shown}?"),
            format!("Installing {shown}"),
            format!("Installed {shown}. Sign in to use it."),
        )
    };
    job::start(app, task, tx);
}

/// What is known of it. Dungeon cannot tell whether OpenCode is signed in.
fn about(agent: &Agent, running: bool) -> String {
    match (agent.installed, agent.selected) {
        (Some(true), _) => {
            let login = match agent.signed_in {
                Some(true) => Some("Signed in".to_owned()),
                Some(false) => Some("Not signed in".to_owned()),
                None => None,
            };
            let version = agent.version.as_ref();
            let version = version.map(|version| format!("version {}", ui::line(version)));
            let known: Vec<String> = login.into_iter().chain(version).collect();
            ui::sentence(&known.join(", "))
        }
        (None, Some(true)) if running => "Could not be checked".into(),
        // More is known only while it runs.
        (None, Some(true)) => String::new(),
        (Some(false), _) => "Not installed".into(),
        (None, _) => ELSEWHERE.into(),
    }
}

pub fn view(app: &App, k: &Kit, dungeon: &Dungeon, busy: bool, layer: &mut Vec<El>) -> Vec<El> {
    let facts = facts::of(app, dungeon);
    let rows = match facts {
        Some(facts) => rows(app, k, dungeon, facts, busy, layer),
        None => from_list(app, k, dungeon, busy, layer),
    };
    let agents = ui::section(k, "Agents", rows);
    let settings = facts.and_then(|facts| opencode::view(app, k, dungeon, facts, busy, layer));
    std::iter::once(agents).chain(settings).collect()
}

fn rows(
    app: &App,
    k: &Kit,
    dungeon: &Dungeon,
    facts: &Facts,
    busy: bool,
    layer: &mut Vec<El>,
) -> Vec<El> {
    let known = |agent: &&Agent| KNOWN.contains(&agent.agent.as_str());
    let row = |agent: &Agent| {
        let signed_in = agent.signed_in == Some(true);
        let control = if agent.is_there() {
            controls(app, k, dungeon, &agent.agent, signed_in, busy, layer)
        } else {
            install_button(k, dungeon, &agent.agent, busy)
        };
        let name = dungeon::agent(&agent.agent);
        ui::item(k, &name, &about(agent, dungeon.is_running()), control)
    };
    facts.agents.iter().filter(known).map(row).collect()
}

/// What can be done without knowing more than the list.
fn from_list(app: &App, k: &Kit, dungeon: &Dungeon, busy: bool, layer: &mut Vec<El>) -> Vec<El> {
    let row = |agent: &str| {
        let there = dungeon.agents.iter().any(|a| a == agent);
        let (about, control) = if there {
            let controls = controls(app, k, dungeon, agent, false, busy, layer);
            ("", controls)
        } else {
            (ELSEWHERE, install_button(k, dungeon, agent, busy))
        };
        ui::item(k, &dungeon::agent(agent), about, control)
    };
    KNOWN.into_iter().map(row).collect()
}

/// For an agent that is there.
fn controls(
    app: &App,
    k: &Kit,
    dungeon: &Dungeon,
    agent: &str,
    signed_in: bool,
    busy: bool,
    layer: &mut Vec<El>,
) -> El {
    let shown = dungeon::agent(agent);
    let mut controls = row().gap(NEAR).center_y();
    let about = format!("More for {shown}");
    let mut more = More::new(app, k, &format!("agent-{agent}"), &about, busy);
    let item = |how: Option<&'static str>| {
        let (name, which) = (dungeon.name.clone(), agent.to_owned());
        move |app: &mut App, _: &mut Tx| sign_in(app, &name, &which, how)
    };
    if signed_in {
        more = more.item("login-again", "Sign in again", item(None));
    } else {
        let button = ui::button("Sign in", Look::Plain)
            .disabled(busy)
            .help("Opens a terminal. The login stays in the dungeon.")
            .on_press(item(None));
        let button = button.build(k);
        let button = button.label(format!("Sign in to {shown}, in a terminal"));
        controls = controls.child(button.key(format!("login-{agent}")));
    }
    if agent == "codex" {
        let label = "Sign in without a device code";
        more = more.item("login-browser", label, item(Some(BROWSER)));
    }
    let (name, which) = (dungeon.name.clone(), agent.to_owned());
    more = more.item("update-agent", "Update", move |app, tx| {
        install(app, &name, &which, true, tx);
    });
    controls.child(more.build(k, layer))
}

fn install_button(k: &Kit, dungeon: &Dungeon, agent: &str, busy: bool) -> El {
    let label = format!("Install {}", dungeon::agent(agent));
    let (name, which) = (dungeon.name.clone(), agent.to_owned());
    let button = ui::button("Install", Look::Plain)
        .disabled(busy)
        .on_press(move |app: &mut App, tx: &mut Tx| install(app, &name, &which, false, tx));
    let button = button.build(k).label(label);
    button.key(format!("install-{agent}"))
}
