//! What is seldom needed about a dungeon: a check for problems, what it keeps on disk, what
//! limits it, and deleting it.

use rune::{El, col, row, text};
use rune_kit::{Callout, Kit};

use super::connect::here;
use super::facts::{self, Facts};
use super::{act, check, delete, disk, restart};
use crate::app::App;
use crate::cli::Problem;
use crate::dungeon::Dungeon;
use crate::job;
use crate::look::{GAP, HAIR};
use crate::screens::settings;
use crate::ui::{self, Look};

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

/// Whether something is allowed, and since when that is so.
fn allowed(is: bool, in_effect: Option<bool>) -> String {
    match (is, in_effect) {
        (true, _) => "Allowed".into(),
        (false, Some(false)) => "Blocked after a restart".into(),
        (false, _) => "Blocked".into(),
    }
}

/// What agents can reach and do, as a name and a word for each.
fn rules(facts: &Facts, here: &str) -> Vec<(String, String)> {
    let Facts {
        network, limits, ..
    } = facts;
    let reach = |is: Option<bool>| is.map(|is| allowed(is, network.in_effect));
    let processes = match limits.pids_limit {
        Some(most) => format!("At most {most}"),
        // The engine has one of its own.
        None => "No limit set".into(),
    };
    let guarded = limits.git_guard.map(|guarded| match guarded {
        true => "Protected".to_owned(),
        false => "Not protected".to_owned(),
    });
    let nested = limits.no_nested_containers;
    let nested = nested.map(|blocked| allowed(!blocked, limits.nesting_blocked));
    let rules = [
        ("The internet".to_owned(), reach(network.internet)),
        ("Devices near you".to_owned(), reach(network.local_network)),
        (format!("Servers on {here}"), reach(network.localhost)),
        ("Git settings and hooks".to_owned(), guarded),
        ("Containers inside it".to_owned(), nested),
        ("Processes".to_owned(), Some(processes)),
    ];
    let known = rules.into_iter();
    known.filter_map(|(name, is)| Some((name, is?))).collect()
}

/// Three beside each other: what it can reach, and below that what it can do.
fn grid(k: &Kit, rules: &[(String, String)]) -> El {
    let cell = |(name, is): &(String, String)| {
        let is = text(is.clone()).font(k.ty.ui).color(k.c.text_base).wrap();
        let cell = col().grow(1.0).min_w(0.0).gap(HAIR);
        cell.child(ui::note(k, name.clone())).child(is)
    };
    let line = |rules: &[(String, String)]| {
        let line = row().w_full().gap(GAP).items_start();
        line.children(rules.iter().map(cell))
    };
    col().w_full().gap(GAP).children(rules.chunks(3).map(line))
}

fn limits(app: &App, k: &Kit, dungeon: &Dungeon) -> El {
    let change = act(
        k,
        &dungeon.name,
        "Settings…",
        Look::Plain,
        false,
        |app, name, _| {
            let name = name.to_owned();
            settings::open_for(app, &name);
        },
    );
    let mut rows = Vec::new();
    if let Some(facts) = facts::of(app, dungeon) {
        let mut parts = vec![grid(k, &rules(facts, &here(app)))];
        let lists = [
            ("Always allowed", &facts.network.allow),
            ("Never allowed", &facts.network.block),
        ];
        for (what, list) in lists.into_iter().filter(|(_, list)| !list.is_empty()) {
            let list = ui::line(&list.join(", "));
            parts.push(ui::note(k, format!("{what}: {list}")).wrap_anywhere());
        }
        rows.push(ui::block(parts));
    }
    ui::section_with(k, "Network and limits", change, rows)
}

pub fn view(app: &App, k: &Kit, dungeon: &Dungeon, busy: bool) -> Vec<El> {
    let mut parts = vec![check::view(app, k, dungeon)];
    parts.extend(disk::view(app, k, dungeon));
    parts.push(limits(app, k, dungeon));
    let problems = facts::of(app, dungeon).map(|facts| &facts.problems);
    if let Some(problems) = problems.filter(|problems| !problems.is_empty()) {
        let text: Vec<String> = problems.iter().map(|text| ui::line(text)).collect();
        let text = format!("Dungeon could not find out everything: {}", text.join("\n"));
        parts.push(ui::note(k, text).key("not-known"));
    }
    let about = "Its logins, sessions, agents and safe copies go. Your shared folders stay.";
    let delete = act(k, &dungeon.name, "Delete…", Look::Danger, busy, delete);
    let delete = ui::item(k, "Delete this dungeon", about, delete.key("delete"));
    parts.push(ui::section(k, "", [delete]));
    parts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{STATUS, STATUS_STOPPED};

    #[test]
    fn what_agents_can_reach_and_do_is_told_in_a_word() {
        let told = |status: &str| {
            let facts = serde_json::from_str(status).unwrap();
            let rules = rules(&facts, "this computer");
            let rules: Vec<String> = rules.iter().map(|(a, b)| format!("{a}: {b}")).collect();
            rules.join("; ")
        };
        assert_eq!(
            told(STATUS),
            "The internet: Allowed; Devices near you: Allowed; Servers on this computer: Allowed; \
             Git settings and hooks: Not protected; Containers inside it: Allowed; \
             Processes: No limit set"
        );
        // A limit that does not count yet is not told as if it did.
        let waits = STATUS_STOPPED
            .replace("\"in_effect\":null", "\"in_effect\":false")
            .replace("\"nesting_blocked\":null", "\"nesting_blocked\":false");
        assert_eq!(
            told(&waits),
            "The internet: Allowed; Devices near you: Blocked after a restart; Servers on this \
             computer: Blocked after a restart; Git settings and hooks: Protected; Containers \
             inside it: Blocked after a restart; Processes: At most 512"
        );
        // What is not known is left out.
        assert_eq!(told("{}"), "Processes: No limit set");
    }
}
