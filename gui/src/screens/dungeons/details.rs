//! What is seldom needed about a dungeon: how it is reached, what limits it, a check for
//! problems, its settings, and deleting it.

use rune::{El, Tx, el, row};
use rune_kit::{Callout, Kit};

use super::facts::{self, Facts, Limits, Network, OpenCode};
use super::{Shown, act, delete, restart};
use crate::app::App;
use crate::cli::{Printed, Problem};
use crate::dungeon::Dungeon;
use crate::job;
use crate::screens::settings;
use crate::ui::{self, Look, Mark, Output};

/// Longest value that fits beside its label in the smallest window.
const SHORT: usize = 22;

pub fn check(app: &mut App, name: &str) {
    app.dungeons.page.checked = Some(Shown::Reading);
    let about = name.to_owned();
    let args = [&format!("--dungeon={name}"), "doctor"];
    app.print(&args, move |app, result, _| {
        if app.dungeons.page.name != about {
            return;
        }
        let show = |printed: &Printed| {
            let failed = |line: &str| line.starts_with("[failed]").then_some(Mark::Bad);
            Shown::Text(Output::new(printed, failed))
        };
        app.dungeons.page.checked = Some(match result {
            Ok(printed) => show(&printed),
            // It fails when it finds a problem, and has said which.
            Err(Problem::Said(out)) => show(&Printed {
                out,
                ..Printed::default()
            }),
            Err(problem) => Shown::Failed(problem),
        });
    });
}

/// Limits that the running dungeon does not have. They are for safety, so the page starts
/// with this.
pub fn warning(app: &App, k: &Kit, dungeon: &Dungeon, busy: bool) -> Option<El> {
    let facts = facts::of(app, dungeon).filter(|_| dungeon.is_running())?;
    let network = facts.network.in_effect == Some(false);
    let nesting = facts.limits.nesting_blocked == Some(false);
    let about = match (network, nesting) {
        (false, false) => return None,
        (true, false) => "Agents can reach more on the network than your settings allow.",
        (false, true) => {
            "Programs in it can make containers of their own, which your settings forbid."
        }
        (true, true) => {
            "Agents can reach more on the network than your settings allow, and programs can \
             make containers of their own."
        }
    };
    let mut callout = Callout::danger()
        .title("Some limits are not in effect")
        .description(format!("{about} A restart sets them again."))
        .role("alert");
    // With changes that wait, the button is below.
    if !dungeon.needs_restart() {
        let restart = act(k, &dungeon.name, "Restart now", Look::Plain, busy, restart);
        callout = callout.trailing(restart);
    }
    Some(callout.build(k).key("limits-warning"))
}

/// Why there is less on the page than there could be. Everything on it works.
pub fn less(app: &App, k: &Kit, dungeon: &Dungeon) -> Option<El> {
    let page = &app.dungeons.page;
    let problem = page.reading.problem.as_ref()?;
    // That one is told already.
    if page.name != dungeon.name || app.unreadable.is_some() || dungeon.state.is_none() {
        return None;
    }
    let why = match problem {
        Problem::TooOld => "With a newer version of Dungeon, this page shows more.".into(),
        Problem::Said(text) => format!("Dungeon could not tell more about it: {}", ui::line(text)),
        other => format!("Dungeon could not tell more about it: {}", job::told(other)),
    };
    Some(ui::note(k, why).key("less"))
}

fn network(network: &Network) -> Option<String> {
    let (localhost, near, internet) = (
        network.localhost?,
        network.local_network?,
        network.internet?,
    );
    let places = [
        (internet, "the internet"),
        (near, "other devices near you"),
        (localhost, "servers on its computer"),
    ];
    let named = |on: bool, and: &str| {
        let names = places.iter().filter(|(is, _)| *is == on);
        let names: Vec<&str> = names.map(|(_, name)| *name).collect();
        match names.split_last() {
            Some((last, [])) => Some((*last).to_owned()),
            Some((last, others)) => Some(format!("{} {and} {last}", others.join(", "))),
            None => None,
        }
    };
    let mut text = match (named(true, "and"), named(false, "or")) {
        (Some(yes), Some(no)) => format!("Agents can reach {yes}, but not {no}."),
        (Some(yes), None) => format!("Agents can reach {yes}."),
        (None, no) => format!("Agents cannot reach {}.", no.unwrap_or_default()),
    };
    for (what, list) in [("Always", &network.allow), ("Never", &network.block)] {
        if !list.is_empty() {
            text.push_str(&format!(" {what}: {}.", ui::line(&list.join(", "))));
        }
    }
    if network.in_effect == Some(false) {
        text.push_str(" Not in effect right now.");
    }
    Some(text)
}

fn limits(limits: &Limits) -> String {
    let mut words = Vec::new();
    if limits.git_guard == Some(true) {
        words.push("Agents cannot change Git settings and hooks.".to_owned());
    }
    if limits.no_nested_containers == Some(true) {
        let not = match limits.nesting_blocked {
            Some(false) => " Not in effect right now.",
            _ => "",
        };
        words.push(format!(
            "Programs cannot make containers of their own.{not}"
        ));
    }
    if let Some(most) = limits.pids_limit {
        words.push(format!("At most {most} processes."));
    }
    if words.is_empty() {
        "No extra ones.".into()
    } else {
        words.join(" ")
    }
}

fn opencode(opencode: &OpenCode) -> Option<String> {
    if opencode.shared == Some(true) {
        return Some("OpenCode uses your own settings folder, which is shared.".into());
    }
    let mut text = match opencode.mode.as_deref()? {
        "follow" => "Copied from yours. When yours change, it offers the changes.".into(),
        "copy" => "Copied from yours once. It keeps that copy.".into(),
        "none" => "Yours are not copied in.".into(),
        other => ui::line(other),
    };
    if opencode.imported.is_empty() {
        if opencode.mode.as_deref() == Some("follow") {
            text = "Nothing is copied from yours yet. OpenCode offers it when it opens.".into();
        }
    } else {
        let names = ui::line(&opencode.imported.join(", "));
        text.push_str(&format!(" It has: {names}."));
    }
    if opencode.outdated == Some(true) {
        text.push_str(" The copy is out of date. Open OpenCode to update it.");
    }
    Some(text)
}

pub fn view(app: &App, k: &Kit, dungeon: &Dungeon, busy: bool) -> El {
    let name = dungeon.name.as_str();
    let reading = matches!(app.dungeons.page.checked, Some(Shown::Reading));
    let check = act(k, name, "Check", Look::Plain, reading, |app, name, _| {
        check(app, name);
    });
    let about = "Looks for what usually goes wrong. It changes nothing.";
    let mut rows = vec![ui::item(k, "Check for problems", about, check)];
    if let Some(checked) = &app.dungeons.page.checked {
        let close = ui::button("Close", Look::Plain);
        let close = close.on_press(|app: &mut App, _: &mut Tx| app.dungeons.page.checked = None);
        let close = row()
            .w_full()
            .justify_end()
            .child(close.build(k).key("check-close"));
        let text = checked.view(k, "check-text");
        rows.push(ui::block([text, close]).key("checked"));
    }
    let open = act(
        k,
        name,
        "Settings…",
        Look::Plain,
        false,
        |app, name, _| {
            let name = name.to_owned();
            settings::open_for(app, &name);
        },
    );
    let about = "Network, limits and agents, only for this dungeon.";
    rows.push(ui::item(k, "Its own settings", about, open));
    let value = |key: &str, label: &str, about: &str, value: &str| {
        let copy = ui::copyable(k, key, &format!("the {label}"), value);
        if value.len() > SHORT {
            return ui::block([
                ui::item(k, label, about, el()).px(0.0).py(0.0).min_h(0.0),
                copy,
            ]);
        }
        ui::item(k, label, about, row().w(220.0).child(copy))
    };
    let command = format!("dungeon -d {name}");
    rows.push(value("command", "In a terminal", "Opens it.", &command));
    if let Some(facts) = facts::of(app, dungeon) {
        rows.extend(known(k, facts, value));
    }
    let about = "Its logins, sessions, agents and safe copies go. Your shared folders stay.";
    let delete = act(k, name, "Delete…", Look::Danger, busy, delete);
    rows.push(ui::item(
        k,
        "Delete this dungeon",
        about,
        delete.key("delete"),
    ));
    ui::section(k, "", rows)
}

fn known(k: &Kit, facts: &Facts, value: impl Fn(&str, &str, &str, &str) -> El) -> Vec<El> {
    let mut rows = Vec::new();
    let ssh = &facts.ssh;
    if let Some(name) = &ssh.name {
        let about = "For apps, once they are set up above.";
        rows.push(value("ssh-name", "SSH name", about, name));
    }
    if let Some(port) = ssh.port {
        let about = "On 127.0.0.1 only.";
        rows.push(value("ssh-port", "SSH port", about, &port.to_string()));
    }
    if let Some(user) = &ssh.user {
        rows.push(value("ssh-user", "SSH user", "", user));
    }
    if let Some(key) = &ssh.key_file {
        rows.push(value("ssh-key", "SSH key file", "", key));
    }
    if let Some(key) = &ssh.host_key {
        let about = "How apps recognize it.";
        rows.push(value("ssh-host-key", "SSH host key", about, key));
    }
    let mut fact = |label: &str, about: String| rows.push(ui::item(k, label, &about, el()));
    match ssh.extra_keys {
        None | Some(0) => {}
        Some(1) => fact("Other SSH keys", "1 more key can connect.".into()),
        Some(count) => fact("Other SSH keys", format!("{count} more keys can connect.")),
    }
    if let Some(text) = network(&facts.network) {
        fact("Network", text);
    }
    fact("Limits", limits(&facts.limits));
    if let Some(text) = opencode(&facts.opencode) {
        fact("OpenCode settings", text);
    }
    if let Some(image) = &facts.image.name {
        let own = match facts.image.custom {
            Some(true) => "Your own: ",
            _ => "",
        };
        let built = match facts.image.present {
            Some(false) => ". It is built at the next restart.",
            _ => "",
        };
        fact("System image", format!("{own}{}{built}", ui::line(image)));
    }
    if !facts.problems.is_empty() {
        let text = facts.problems.iter().map(|text| ui::line(text));
        fact("Not known", text.collect::<Vec<_>>().join("\n"));
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_agents_can_reach_is_told_in_words() {
        let mut reach = Network {
            localhost: Some(true),
            local_network: Some(true),
            internet: Some(true),
            ..Network::default()
        };
        let all =
            "Agents can reach the internet, other devices near you and servers on its computer.";
        assert_eq!(network(&reach).unwrap(), all);
        (reach.localhost, reach.local_network) = (Some(false), Some(false));
        reach.allow = vec!["192.168.1.50".into()];
        reach.in_effect = Some(false);
        let some = "Agents can reach the internet, but not other devices near you or servers on its \
                    computer. Always: 192.168.1.50. Not in effect right now.";
        assert_eq!(network(&reach).unwrap(), some);
        assert_eq!(network(&Network::default()), None);
    }
}
