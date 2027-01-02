//! What `status --json` says about one dungeon, and when it is read. It takes a second and
//! longer over SSH, so it is read when the dungeon is chosen, after commands, and once when the
//! list says something else. Until then the page shows what the list knows.

use std::path::{Path, PathBuf};

use rune::Tx;
use serde::Deserialize;

use crate::app::App;
use crate::cli::Problem;
use crate::dungeon::{Dungeon, Folder};

/// The only one there is. Fields may be added to it.
const FORMAT: u32 = 1;

/// None is unknown. Other fields are ignored, and all text is untrusted.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Facts {
    format: u32,
    pub state: Option<String>,
    pub image: Image,
    pub restart: Restart,
    pub folders: Vec<FolderFacts>,
    pub network: Network,
    pub limits: Limits,
    pub agents: Vec<Agent>,
    /// What a restart would stop.
    pub running: Option<Vec<String>>,
    pub opencode: OpenCode,
    pub ssh: Ssh,
    /// Why something is unknown.
    pub problems: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Image {
    pub name: Option<String>,
    pub custom: Option<bool>,
    pub present: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Restart {
    pub needed: Option<bool>,
    pub changes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct FolderFacts {
    path: PathBuf,
    /// As programs on that computer spell it.
    local_path: String,
    name: String,
    mode: String,
    /// Where it is in the dungeon.
    #[serde(default)]
    pub inside: Option<String>,
    pub exists: bool,
    #[serde(default)]
    pub settings_folder: bool,
    /// Changes in a safe copy that are not in the folder.
    pub pending: Option<usize>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Network {
    pub localhost: Option<bool>,
    pub local_network: Option<bool>,
    pub internet: Option<bool>,
    pub allow: Vec<String>,
    pub block: Vec<String>,
    pub in_effect: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Limits {
    pub git_guard: Option<bool>,
    pub no_nested_containers: Option<bool>,
    pub pids_limit: Option<u32>,
    pub nesting_blocked: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Agent {
    pub agent: String,
    pub selected: Option<bool>,
    pub installed: Option<bool>,
    pub version: Option<String>,
    /// Never known of OpenCode.
    pub signed_in: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct OpenCode {
    pub mode: Option<String>,
    pub imported: Vec<String>,
    pub shared: Option<bool>,
    pub outdated: Option<bool>,
    /// What the user has that can be copied. An older Dungeon does not say.
    pub available: Option<Vec<String>>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Ssh {
    pub name: Option<String>,
    pub port: Option<u16>,
    pub user: Option<String>,
    pub key_file: Option<String>,
    pub host_key: Option<String>,
    pub extra_keys: Option<usize>,
    pub reachable: Option<bool>,
}

impl Facts {
    fn folder(&self, folder: &Folder) -> Option<&FolderFacts> {
        self.folders.iter().find(|facts| facts.is(folder))
    }

    /// Whether the list says the same. It is read more often.
    fn agrees(&self, listed: &Dungeon) -> bool {
        self.state == listed.state
            && self.restart.needed == listed.restart_needed
            && self.folders.len() == listed.folders.len()
            && listed.folders.iter().all(|f| self.folder(f).is_some())
    }
}

impl Agent {
    /// It is installed, or will be when it opens.
    pub fn is_there(&self) -> bool {
        self.installed.or(self.selected) == Some(true)
    }
}

impl FolderFacts {
    fn is(&self, folder: &Folder) -> bool {
        self.name == folder.name && self.path == folder.path && self.mode == folder.mode
    }
}

/// What was read about the chosen dungeon, or why not.
#[derive(Default)]
pub struct Reading {
    facts: Option<Facts>,
    pub problem: Option<Problem>,
    /// None while nothing was asked.
    turn: Option<u32>,
    /// What the list said about it then.
    listed: Option<Dungeon>,
    pub busy: bool,
}

impl Reading {
    /// The list was read: whether it has news about this dungeon. The same news counts once.
    pub fn is_old(&self, listed: &Dungeon) -> bool {
        let agrees = self.facts.as_ref().is_some_and(|f| f.agrees(listed));
        !self.busy && !agrees && self.listed.as_ref() != Some(listed)
    }
}

/// The facts about `dungeon`, unless they are about another one or not here yet.
pub fn of<'a>(app: &'a App, dungeon: &Dungeon) -> Option<&'a Facts> {
    let page = &app.dungeons.page;
    let facts = page.reading.facts.as_ref();
    facts.filter(|_| page.name == dungeon.name)
}

pub fn of_folder<'a>(app: &'a App, dungeon: &Dungeon, folder: &Folder) -> Option<&'a FolderFacts> {
    of(app, dungeon)?.folder(folder)
}

/// Read them again. The old ones stay until then.
pub fn read(app: &mut App) {
    app.dungeons.turn += 1;
    let turn = app.dungeons.turn;
    let name = app.dungeons.page.name.clone();
    let listed = app.list.iter().find(|dungeon| dungeon.name == name);
    let listed = listed.cloned();
    let reading = &mut app.dungeons.page.reading;
    (reading.turn, reading.listed, reading.busy) = (Some(turn), listed, true);
    let args = [&format!("--dungeon={name}"), "status", "--json"];
    app.read(&args, move |app, result: Result<Facts, _>, _: &mut Tx| {
        let reading = &mut app.dungeons.page.reading;
        // Another dungeon was chosen, or this one was asked about again.
        if reading.turn != Some(turn) {
            return;
        }
        reading.busy = false;
        (reading.facts, reading.problem) = match result {
            Ok(facts) if facts.format == FORMAT => (Some(facts), None),
            Ok(_) => {
                let text = "This version of Dungeon is newer than this app. Update the app.";
                (None, Some(Problem::Said(text.into())))
            }
            Err(problem) => (None, Some(problem)),
        };
    });
}

/// `folder` as the user knows it.
pub fn shown(app: &App, dungeon: &Dungeon, folder: &Folder) -> String {
    let local = of_folder(app, dungeon, folder).map(|facts| Path::new(&facts.local_path));
    crate::ui::line(&app.tilde(local.unwrap_or(&folder.path)))
}

/// Where a terminal has to start to be in `folder`.
pub fn place(app: &App, dungeon: &Dungeon, folder: &Folder) -> PathBuf {
    match of_folder(app, dungeon, folder) {
        Some(facts) if !app.is_remote() => facts.local_path.clone().into(),
        _ => folder.place(app.is_remote()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::{app, runtime, settle};
    use crate::fake::{Fake, LIST, STATUS};
    use crate::screens::Screen;

    const READ: &str = "--dungeon=work status --json";

    /// Printed by `dungeon status --json`, with other names.
    const REAL: &str = r#"{"format":1,"name":"chat","engine":"podman","state":"running","error":null,"image":{"name":"localhost/dungeon-guest:0.4.4-u1000-g1000-29038a2e","custom":false,"present":false},"restart":{"needed":true,"changes":["The dungeon's system image is replaced with the current one"],"exact":true},"folders":[{"path":"/home/me/chat","local_path":"/home/me/chat","name":"chat","mode":"live","inside":"/home/me/chat","exists":true,"settings_folder":false,"pending":null}],"network":{"localhost":true,"local_network":true,"internet":true,"allow":[],"block":[],"in_effect":true},"limits":{"git_guard":false,"no_nested_containers":false,"pids_limit":null,"nesting_blocked":null},"agents":[{"agent":"opencode","name":"OpenCode","selected":true,"installed":true,"version":"2.7.0","signed_in":null},{"agent":"claude","name":"Claude Code","selected":true,"installed":true,"version":"2.1.358","signed_in":true},{"agent":"codex","name":"Codex","selected":false,"installed":false,"version":null,"signed_in":null}],"running":["bash (running 01:41:38)"],"opencode":{"mode":"follow","imported":[],"shared":false,"outdated":false},"ssh":{"name":"dungeon-chat.desk","port":42022,"user":"dungeon","key_file":"/home/me/.config/dungeon/envs/chat/id_ed25519","host_key":"SHA256:synthetic","extra_keys":0,"reachable":true},"problems":[]}"#;

    /// Of a dungeon that does not exist.
    const UNKNOWN: &str = r#"{"format":1,"name":"gone","engine":null,"state":null,"error":"dungeon \"gone\" does not exist","image":{"name":null,"custom":null,"present":null},"restart":{"needed":null,"changes":[],"exact":false},"folders":[],"network":{"localhost":null,"local_network":null,"internet":null,"allow":[],"block":[],"in_effect":null},"limits":{"git_guard":null,"no_nested_containers":null,"pids_limit":null,"nesting_blocked":null},"agents":[{"agent":"opencode","name":"OpenCode","selected":null,"installed":null,"version":null,"signed_in":null}],"running":null,"opencode":{"mode":null,"imported":[],"shared":null,"outdated":null},"ssh":{"name":null,"port":null,"user":null,"key_file":null,"host_key":null,"extra_keys":null,"reachable":null},"problems":[]}"#;

    #[test]
    fn what_dungeon_prints_can_be_read() {
        let facts: Facts = serde_json::from_str(REAL).unwrap();
        assert_eq!(facts.agents[1].signed_in, Some(true));
        assert_eq!(facts.running.unwrap(), ["bash (running 01:41:38)"]);
        assert_eq!(facts.ssh.port, Some(42022));
        let facts: Facts = serde_json::from_str(UNKNOWN).unwrap();
        assert_eq!((facts.state, facts.running), (None, None));
        for json in [STATUS, crate::fake::STATUS_STOPPED] {
            serde_json::from_str::<Facts>(json).unwrap();
        }
    }

    #[test]
    fn it_is_read_for_the_chosen_dungeon_and_not_every_few_seconds() {
        let mut runtime = runtime(app(Fake::new()));
        assert_eq!(runtime.state.fake().count(READ), 1);
        for _ in 0..30 {
            runtime.frame(1.0);
        }
        assert!(runtime.state.fake().count("list --json") > 3);
        assert_eq!(runtime.state.fake().count(READ), 1);
        // A change made elsewhere is read once, also if the two never agree.
        let changed = LIST.replacen("\"readonly\"", "\"live\"", 1);
        runtime.state.fake().set_list(Ok(&changed));
        for _ in 0..30 {
            runtime.frame(1.0);
        }
        assert_eq!(runtime.state.fake().count(READ), 2);
        runtime.update(|app, _| app.changed());
        settle(&mut runtime);
        assert_eq!(runtime.state.fake().count(READ), 3);
    }

    #[test]
    fn an_answer_about_the_dungeon_before_is_dropped() {
        let mut runtime = runtime(app(Fake::new()));
        // Both are asked before either answer is taken.
        runtime.update(|app, _| {
            app.open(Screen::Dungeons);
            app.dungeons.selected = Some("scratch".into());
            app.open(Screen::Dungeons);
        });
        settle(&mut runtime);
        let app = &runtime.state;
        assert_eq!(app.fake().count(READ), 2);
        let facts = of(app, &app.list[1]).unwrap();
        assert_eq!(facts.ssh.name.as_deref(), Some("dungeon-scratch.desk"));
        assert!(of(app, &app.list[0]).is_none());
    }
}
