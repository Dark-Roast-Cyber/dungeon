//! `update --check`: which newer versions there are. It asks GitHub and npm, and changes
//! nothing. docs/architecture.md describes the JSON.

use super::*;
use crate::engine::capture;
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::process::Command;

/// What `scripts/install.sh` asks for the newest release.
const RELEASES: &str = "https://api.github.com/repos/Dark-Roast-Cyber/dungeon/releases?per_page=20";
const NOTES: &str = "https://github.com/Dark-Roast-Cyber/dungeon/releases/tag/v";
const INSTALL: &str = "curl -fsSL https://raw.githubusercontent.com/Dark-Roast-Cyber/dungeon/main/scripts/install.sh | sh";

#[derive(Serialize)]
struct Versions {
    format: u8,
    #[serde(rename = "self")]
    own: Own,
    agents: BTreeMap<&'static str, Newest>,
    dungeons: Vec<Dungeon>,
}

/// Dungeon itself.
#[derive(Serialize)]
struct Own {
    installed: &'static str,
    newest: Option<String>,
    /// Null also for a source install: `update self` rebuilds whatever its checkout has.
    available: Option<bool>,
    install: Install,
    can_update: bool,
    /// Address of the newest release's notes.
    notes: Option<String>,
    error: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Install {
    Release,
    Source,
    Other,
}

#[derive(Serialize)]
struct Newest {
    newest: Option<String>,
    error: Option<String>,
}

#[derive(Default, Serialize)]
struct Dungeon {
    name: String,
    state: Option<String>,
    /// Those it has while it runs, otherwise those chosen for it.
    agents: Vec<Agent>,
    /// When the system image was built. Null also if it is not built yet.
    image_built: Option<String>,
    restart_needed: Option<bool>,
    error: Option<String>,
}

#[derive(Serialize)]
struct Agent {
    agent: Harness,
    installed: Option<String>,
    available: Option<bool>,
}

pub(super) fn check_updates(json: bool) -> Result<i32> {
    let names = crate::env::list()?;
    if !json {
        eprintln!("{}", ui::dim("Looking for new versions ..."));
    }
    let found = std::thread::scope(|s| {
        let own = s.spawn(own);
        let agents = s.spawn(|| {
            each(&Harness::ALL, |agent| {
                let (newest, error) = split(newest_agent(*agent));
                (agent.command(), Newest { newest, error })
            })
        });
        let dungeons = each(&names, |name| {
            let mut dungeon = Dungeon {
                name: name.clone(),
                ..Dungeon::default()
            };
            dungeon.error = dungeon.fill().err().map(|e| e.to_string());
            dungeon
        });
        Versions {
            format: 1,
            own: finished(own),
            agents: finished(agents).into_iter().collect(),
            dungeons,
        }
    });
    let found = found.compared();
    if json {
        println!("{}", serde_json::to_string(&found)?);
    } else {
        found.print();
    }
    Ok(0)
}

fn split<T>(found: Result<T>) -> (Option<T>, Option<String>) {
    match found {
        Ok(found) => (Some(found), None),
        Err(e) => (None, Some(e.to_string())),
    }
}

fn own() -> Own {
    let installed = env!("CARGO_PKG_VERSION");
    let install = installed_by();
    let (newest, error) = split(newest_release());
    Own {
        installed,
        available: match install {
            Install::Source => None,
            _ => newer(newest.as_deref(), Some(installed)),
        },
        install,
        can_update: cfg!(target_os = "linux")
            && crate::windows::home().is_none()
            && install != Install::Other,
        notes: newest.as_ref().map(|version| format!("{NOTES}{version}")),
        newest,
        error,
    }
}

/// How this program got here, as far as the files next to it tell.
fn installed_by() -> Install {
    let Ok(binary) = std::env::current_exe() else {
        return Install::Other;
    };
    if binary.with_extension("source").exists() {
        return Install::Source;
    }
    // The only place `scripts/install.sh` writes, on the only system it supports.
    let released = crate::paths::host_home().join(".local/bin/dungeon");
    let here = released.canonicalize().is_ok_and(|path| path == binary);
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) && here && !released.is_symlink() {
        Install::Release
    } else {
        Install::Other
    }
}

fn fetch(site: &str, url: &str) -> Result<Value> {
    if !on_path("curl") {
        return Err(Error::new(
            "curl is needed to look for new versions. Install it and try again",
        ));
    }
    let mut curl = Command::new("curl");
    curl.args(["-fsSL", "--proto", "=https", "--tlsv1.2"]);
    curl.args(["--max-time", "15", url]);
    match capture(curl, None, 20) {
        Ok((status, out)) if status.success() => serde_json::from_str(&out)
            .map_err(|_| Error::new(format!("{site} gave an answer that Dungeon cannot read"))),
        // `-f`: an HTTP error.
        Ok((status, _)) if status.code() == Some(22) => Err(Error::new(format!(
            "{site} refused to answer. It may limit how often your network can ask; try again later"
        ))),
        _ => Err(Error::new(format!(
            "{site} could not be reached. Check your internet connection and try again"
        ))),
    }
}

/// The newest release as `scripts/install.sh` picks it: the first with a plain version.
fn newest_release() -> Result<String> {
    let releases = fetch("GitHub", RELEASES)?;
    (releases.as_array().into_iter().flatten())
        .filter_map(|release| release["tag_name"].as_str()?.strip_prefix('v'))
        .find(|version| !version.contains('-') && order(version).is_some())
        .map(String::from)
        .ok_or_else(|| Error::new("GitHub named no release of Dungeon"))
}

/// What `update agent` would install.
fn newest_agent(agent: Harness) -> Result<String> {
    let package = agent.package().replace('/', "%2f");
    let url = format!("https://registry.npmjs.org/-/package/{package}/dist-tags");
    let tags = fetch("npm", &url)?;
    (tags["latest"].as_str())
        .filter(|version| order(version).is_some())
        .map(String::from)
        .ok_or_else(|| Error::new(format!("npm named no version of {}", agent.name())))
}

/// A semantic version in a form that compares as they do: the numbers, then a prerelease
/// before its release, then the parts of its suffix, numbers before words.
type Order<'a> = ([u64; 3], bool, Vec<(bool, u64, &'a str)>);

/// `None` for anything but digits, dots and a prerelease suffix.
fn order(version: &str) -> Option<Order<'_>> {
    if version.len() > 64 {
        return None;
    }
    let number = |text: &str| {
        let digits = !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
        digits.then(|| text.parse::<u64>().ok()).flatten()
    };
    let (core, suffix) = match version.split_once('-') {
        Some((core, suffix)) => (core, Some(suffix)),
        None => (version, None),
    };
    let core: Vec<u64> = core.split('.').map(number).collect::<Option<_>>()?;
    let part = |text| match number(text) {
        Some(number) => Some((false, number, "")),
        None => {
            let plain = |b: u8| b.is_ascii_alphanumeric() || b == b'-';
            (!text.is_empty() && text.bytes().all(plain)).then_some((true, 0, text))
        }
    };
    let parts = suffix.into_iter().flat_map(|suffix| suffix.split('.'));
    Some((
        core.try_into().ok()?,
        suffix.is_none(),
        parts.map(part).collect::<Option<_>>()?,
    ))
}

/// Whether `newest` is newer than `installed`, if both are known.
fn newer(newest: Option<&str>, installed: Option<&str>) -> Option<bool> {
    Some(order(newest?)? > order(installed?)?)
}

impl Dungeon {
    fn fill(&mut self) -> Result<()> {
        let env = Env::load(&self.name)?;
        let agent = |agent, installed| Agent {
            agent,
            installed,
            available: None,
        };
        let chosen = env.config.harnesses.iter();
        self.agents = chosen.map(|&harness| agent(harness, None)).collect();
        let guest = Guest::new(&env);
        let (state, spec) = guest.state()?;
        self.state = Some(state.describe().into());
        let needed = stale(&guest, &state, &spec);
        self.restart_needed = needed.as_ref().ok().copied();
        let (built, found) = std::thread::scope(|s| {
            let built = s.spawn(|| guest.image_built(&spec));
            let found = (state == State::Running).then(|| probe(&guest).0);
            (finished(built), found)
        });
        let (built, unbuilt) = split(built);
        self.image_built = built.flatten();
        if let Some(found) = found {
            if found.iter().all(|(_, auth, _)| auth.is_empty()) {
                return Err(Error::new("the agents in the dungeon could not be checked"));
            }
            self.agents = (found.into_iter())
                .filter(|(_, auth, _)| !matches!(auth.as_str(), "missing" | ""))
                .map(|(harness, _, version)| {
                    let version = short_version(&version);
                    agent(harness, order(version).map(|_| version.to_string()))
                })
                .collect();
        }
        needed?;
        unbuilt.map_or(Ok(()), |e| Err(Error::new(e)))
    }
}

impl Versions {
    fn compared(mut self) -> Self {
        for agent in self.dungeons.iter_mut().flat_map(|d| &mut d.agents) {
            let newest = self.agents[agent.agent.command()].newest.as_deref();
            agent.available = newer(newest, agent.installed.as_deref());
        }
        self
    }

    /// Like `status`: one line per fact, then the command for each update.
    fn print(&self) {
        self.own.print();
        let errors: BTreeSet<_> = self
            .agents
            .values()
            .filter_map(|a| a.error.as_ref())
            .collect();
        for error in errors {
            ui::warn(&format!("could not look for newer agents: {error}."));
        }
        for dungeon in &self.dungeons {
            println!();
            dungeon.print(&self.agents);
        }
    }
}

impl Own {
    fn print(&self) {
        let newest = self.newest.as_deref().unwrap_or_default();
        let text = match (self.install, self.available) {
            (Install::Source, _) if newest.is_empty() => "built from source".into(),
            (Install::Source, _) => {
                format!("built from source; the newest release is {newest}")
            }
            (_, Some(true)) => format!("{newest} is available"),
            (_, Some(false)) => "no newer release".into(),
            (_, None) => "could not look for a newer release".into(),
        };
        println!("{}: {}, {text}", ui::name("Dungeon"), self.installed);
        if let Some(error) = &self.error {
            ui::warn(&format!("could not look for a newer Dungeon: {error}."));
        }
        if let Some(notes) = self.notes.as_ref().filter(|_| self.available == Some(true)) {
            ui::row("  New     ", notes);
        }
        match (self.install, self.available) {
            (Install::Source, _) if self.can_update => {
                ui::say_out("Rebuild it from your checkout with `dungeon update self`.");
            }
            (Install::Release, Some(true)) => {
                println!("Update it with:\n  {}", ui::paste(INSTALL));
            }
            (_, Some(true)) => println!("Install the new one from there, as you did before."),
            _ => {}
        }
    }
}

impl Dungeon {
    fn print(&self, newest: &BTreeMap<&str, Newest>) {
        let name = &self.name;
        let state = self.state.as_deref().unwrap_or("not usable");
        println!("{}: {}", ui::name(name), ui::state(state));
        let agents = self.agents.iter().map(|agent| {
            let installed = agent.installed.as_deref().unwrap_or("(version unknown)");
            let text = format!("{} {installed}", agent.agent.name());
            match &newest[agent.agent.command()].newest {
                Some(newest) if agent.available == Some(true) => {
                    format!("{text} ({newest} is available)")
                }
                _ => text,
            }
        });
        let agents = agents.collect::<Vec<_>>().join(", ");
        let running = self.state.as_deref() == Some("running");
        match &self.state {
            Some(_) if !running => ui::row("  Agents  ", "checked only while the dungeon runs"),
            Some(_) if agents.is_empty() => ui::row("  Agents  ", "none installed yet"),
            Some(_) => ui::row("  Agents  ", &agents),
            None => {}
        }
        if let Some(built) = &self.image_built {
            let day = built.split('T').next().unwrap_or_default();
            let command = hint(name, "update");
            ui::row(
                "  System  ",
                &format!("image built on {day}; build a new one with {command}"),
            );
        }
        if let Some(error) = &self.error {
            ui::warn(&format!(
                "could not check all of dungeon {name:?}: {error}."
            ));
        }
        let old: Vec<&str> = (self.agents.iter())
            .filter(|agent| agent.available == Some(true))
            .map(|agent| agent.agent.command())
            .collect();
        if !old.is_empty() {
            let command = hint(name, &format!("update agent {}", old.join(" ")));
            ui::say_out(&format!("Update its agents with {command}."));
        }
        if self.restart_needed == Some(true) {
            let command = hint(name, "reload");
            ui::say_out(&format!("Changes are waiting for a restart: {command}."));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_as_semantic_versions() {
        let sorted = [
            "0.9.9",
            "0.10.0-alpha",
            "0.10.0-alpha.1",
            "0.10.0-alpha.9",
            "0.10.0-alpha.10",
            "0.10.0-alpha.beta",
            "0.10.0-beta",
            "0.10.0",
            "0.10.1",
            "2.0.0",
            "10.0.0",
        ];
        for pair in sorted.windows(2) {
            assert_eq!(newer(Some(pair[1]), Some(pair[0])), Some(true), "{pair:?}");
            assert_eq!(newer(Some(pair[0]), Some(pair[1])), Some(false), "{pair:?}");
        }
        assert_eq!(newer(Some("1.0.0"), Some("1.0.0")), Some(false));
        assert_eq!(newer(None, Some("1.0.0")), None);
    }

    #[test]
    fn anything_else_is_not_a_version() {
        let long = format!("1.2.3-{}", "a".repeat(64));
        for text in [
            "",
            "1",
            "1.2",
            "1.2.3.4",
            "v1.2.3",
            "1.2.3-",
            "1.2.3-a..b",
            "1.2.3+build",
            "1.2.x",
            "+1.2.3",
            "1.2.3 ",
            "1.2.3-\u{1b}[31m",
            "1.2.3-$(id)",
            "99999999999999999999.0.0",
            &long,
        ] {
            assert!(order(text).is_none(), "{text:?}");
        }
    }
}
