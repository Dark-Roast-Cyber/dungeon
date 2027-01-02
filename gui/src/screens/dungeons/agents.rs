//! The agents of a dungeon: their versions, signing in, and installing one it does not have.

use rune::{El, Tx, el, row};
use rune_kit::Kit;

use super::facts::{self, Agent, Facts};
use super::{Place, run, task};
use crate::app::App;
use crate::dungeon::{self, Dungeon};
use crate::look::NEAR;
use crate::ui::{self, Look};

/// The names that `login` and `update agent` take.
const KNOWN: [&str; 3] = ["opencode", "claude", "codex"];

fn sign_in(app: &mut App, name: &str, agent: &str) {
    let args = [format!("--dungeon={name}"), "login".into(), agent.into()];
    app.terminal(&args, None);
}

fn install(app: &mut App, name: &str, agent: &str, tx: &mut Tx) {
    let shown = dungeon::agent(agent);
    let mut task = task(name, &["update", "agent", agent], [""; 3]);
    task.asks = format!("Install {shown}?");
    task.doing = format!("Installing {shown}");
    task.done = format!("Installed {shown}. Sign in to use it.");
    run(app, Place::Agents, task, tx);
}

/// For the closed section: who is there, and what is missing.
pub fn summary(app: &App, dungeon: &Dungeon) -> String {
    let known = facts::of(app, dungeon).filter(|_| dungeon.is_running());
    let Some(facts) = known else {
        let names: Vec<String> = dungeon.agents.iter().map(|a| dungeon::agent(a)).collect();
        return if names.is_empty() {
            "None yet".into()
        } else {
            names.join(", ")
        };
    };
    let installed = facts.agents.iter().filter(|a| a.installed == Some(true));
    let words = installed.map(|agent| match agent.signed_in {
        Some(false) => format!("{} (not signed in)", dungeon::agent(&agent.agent)),
        _ => dungeon::agent(&agent.agent),
    });
    let words: Vec<String> = words.collect();
    if words.is_empty() {
        "None installed yet".into()
    } else {
        words.join(", ")
    }
}

fn about(agent: &Agent, running: bool) -> String {
    let login = match agent.signed_in {
        Some(true) => "signed in",
        Some(false) => "not signed in",
        // It has no command that tells.
        None if agent.agent == "opencode" => "it does not say whether it is signed in",
        None => "whether it is signed in is not known",
    };
    match (agent.installed, agent.selected) {
        (Some(true), _) => match &agent.version {
            Some(version) => format!("Version {}, {login}", ui::line(version)),
            None => ui::sentence(login),
        },
        (Some(false), _) => "Not installed in this dungeon".into(),
        (None, Some(true)) if !running => "The dungeon has to run to show more.".into(),
        (None, Some(true)) => "It could not be checked.".into(),
        (None, _) => "Not chosen for this dungeon".into(),
    }
}

pub fn view(app: &App, k: &Kit, dungeon: &Dungeon, busy: bool) -> Vec<El> {
    let Some(facts) = facts::of(app, dungeon) else {
        return from_list(k, dungeon, busy);
    };
    rows(k, dungeon, facts, busy)
}

fn rows(k: &Kit, dungeon: &Dungeon, facts: &Facts, busy: bool) -> Vec<El> {
    let known = |agent: &&Agent| KNOWN.contains(&agent.agent.as_str());
    let row = |agent: &Agent| {
        let there = agent.installed.or(agent.selected) == Some(true);
        let control = match agent.signed_in {
            _ if !there => install_button(k, dungeon, &agent.agent, busy),
            Some(true) => el(),
            _ => sign_in_button(k, dungeon, &agent.agent, busy),
        };
        let name = dungeon::agent(&agent.agent);
        ui::item(k, &name, &about(agent, dungeon.is_running()), control)
    };
    facts.agents.iter().filter(known).map(row).collect()
}

/// What can be done without knowing more than the list.
fn from_list(k: &Kit, dungeon: &Dungeon, busy: bool) -> Vec<El> {
    let row = |agent: &str| {
        let there = dungeon.agents.iter().any(|a| a == agent);
        let (about, control) = if there {
            let sign_in = sign_in_button(k, dungeon, agent, busy);
            ("In this dungeon", sign_in)
        } else {
            let install = install_button(k, dungeon, agent, busy);
            ("Not chosen for this dungeon", install)
        };
        ui::item(k, &dungeon::agent(agent), about, control)
    };
    KNOWN.into_iter().map(row).collect()
}

fn sign_in_button(k: &Kit, dungeon: &Dungeon, agent: &str, busy: bool) -> El {
    let label = format!("Sign in to {}, in a terminal", dungeon::agent(agent));
    let (name, which) = (dungeon.name.clone(), agent.to_owned());
    let button = ui::button("Sign in", Look::Plain)
        .disabled(busy)
        .help("Opens a terminal. The login stays in the dungeon.")
        .on_press(move |app: &mut App, _: &mut Tx| sign_in(app, &name, &which));
    let button = button.build(k).label(label);
    row().gap(NEAR).child(button.key(format!("login-{agent}")))
}

fn install_button(k: &Kit, dungeon: &Dungeon, agent: &str, busy: bool) -> El {
    let label = format!("Install {}", dungeon::agent(agent));
    let (name, which) = (dungeon.name.clone(), agent.to_owned());
    let button = ui::button("Install", Look::Plain)
        .disabled(busy)
        .on_press(move |app: &mut App, tx: &mut Tx| install(app, &name, &which, tx));
    let button = button.build(k).label(label);
    row()
        .gap(NEAR)
        .child(button.key(format!("install-{agent}")))
}
