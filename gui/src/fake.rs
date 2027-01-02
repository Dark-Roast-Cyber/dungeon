//! Made-up dungeons and a `dungeon` that only pretends, for tests and for pictures of the
//! screens. Nothing here starts a program, except [`script`] in tests of `cli.rs`.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};

use crate::app::App;
use crate::cli::{Cli, End, Event, Kind, Problem, Question, Running};

pub const LIST: &str = r#"[
  {"name":"work","engine":"podman","state":"running","restart_needed":true,"folders":[
    {"path":"/home/me/src/app","name":"app","mode":"live"},
    {"path":"/home/me/src/app","name":"trial","mode":"copy"},
    {"path":"/home/me/src/docs","name":"docs","mode":"readonly"}],
    "agents":["opencode","claude"],"ssh_port":42022,"error":null},
  {"name":"scratch","engine":"docker","state":"stopped","restart_needed":false,
    "folders":[],"agents":["codex"],"ssh_port":42023,"error":null},
  {"name":"new","engine":"podman","state":"not started yet","restart_needed":false,
    "folders":[{"path":"/srv/site","name":"site","mode":"live"}],"agents":[],
    "ssh_port":42024,"error":null},
  {"name":"broken","engine":null,"state":null,"restart_needed":null,"folders":[],"agents":[],
    "ssh_port":null,"error":"/home/me/.config/dungeon/envs/broken/config.json: EOF while parsing a value at line 1 column 0\u001b[2J"}
]"#;

/// `status --json` of "work", a running dungeon with changes that wait.
pub const STATUS: &str = r#"{"format":1,"name":"work","engine":"podman","state":"running","error":null,
  "image":{"name":"localhost/dungeon-guest:0.4.4-u1000-g1000-29038a2e","custom":false,"present":true},
  "restart":{"needed":true,"changes":["The safe copy trial is added","~/src/docs becomes read-only (was read/write)"],
    "exact":true},
  "folders":[
    {"path":"/home/me/src/app","local_path":"/home/me/src/app","name":"app","mode":"live",
      "inside":"/home/me/src/app","exists":true,"settings_folder":false,"pending":null},
    {"path":"/home/me/src/app","local_path":"/home/me/src/app","name":"trial","mode":"copy",
      "inside":"/workspace/trial","exists":true,"settings_folder":false,"pending":3},
    {"path":"/home/me/src/docs","local_path":"/home/me/src/docs","name":"docs","mode":"readonly",
      "inside":"/home/me/src/docs","exists":true,"settings_folder":false,"pending":null}],
  "network":{"localhost":true,"local_network":true,"internet":true,"allow":[],"block":[],
    "in_effect":true},
  "limits":{"git_guard":false,"no_nested_containers":false,"pids_limit":null,"nesting_blocked":null},
  "agents":[
    {"agent":"opencode","name":"OpenCode","selected":true,"installed":true,"version":"2.7.0",
      "signed_in":null},
    {"agent":"claude","name":"Claude Code","selected":true,"installed":true,"version":"2.1.358",
      "signed_in":false},
    {"agent":"codex","name":"Codex","selected":false,"installed":false,"version":null,
      "signed_in":null}],
  "running":["claude (running 01:02)"],
  "opencode":{"mode":"follow","imported":["AGENTS.md","agents"],"shared":false,"outdated":false,
    "available":["AGENTS.md","opencode.json","agents","commands","plugins"]},
  "ssh":{"name":"dungeon-work.desk","port":42022,"user":"dungeon",
    "key_file":"/home/me/.config/dungeon/envs/work/id_ed25519","host_key":"SHA256:synthetic",
    "extra_keys":0,"reachable":true},
  "problems":[]}"#;

/// The same of "scratch", which is stopped.
pub const STATUS_STOPPED: &str = r#"{"format":1,"name":"scratch","engine":"docker","state":"stopped",
  "error":null,"image":{"name":"localhost/dungeon-guest:0.4.4","custom":false,"present":true},
  "restart":{"needed":false,"changes":[],"exact":true},"folders":[],
  "network":{"localhost":false,"local_network":false,"internet":true,"allow":["192.168.1.50"],
    "block":[],"in_effect":null},
  "limits":{"git_guard":true,"no_nested_containers":true,"pids_limit":512,"nesting_blocked":null},
  "agents":[
    {"agent":"opencode","name":"OpenCode","selected":false,"installed":null,"version":null,
      "signed_in":null},
    {"agent":"claude","name":"Claude Code","selected":false,"installed":null,"version":null,
      "signed_in":null},
    {"agent":"codex","name":"Codex","selected":true,"installed":null,"version":null,
      "signed_in":null}],
  "running":[],"opencode":{"mode":"none","imported":[],"shared":false,"outdated":false},
  "ssh":{"name":"dungeon-scratch.desk","port":42023,"user":"dungeon","key_file":null,
    "host_key":null,"extra_keys":1,"reachable":null},
  "problems":[]}"#;

/// `config --json`, without what the app does not read.
pub const CONFIG: &str = r#"{"format":1,"error":null,"settings":[
  {"key":"agent","effective":"claude","title":"Agent to open","help":""},
  {"key":"agents","effective":[],"title":"More agents to install","help":""},
  {"key":"network.localhost","effective":true,"title":"This computer's servers",
    "help":"Servers on this computer. Those listening only on 127.0.0.1 are never reachable."},
  {"key":"network.local_network","effective":true,"title":"Devices near you",
    "help":"Other devices near you: private, VPN (Tailscale) and link-local addresses."},
  {"key":"network.internet","effective":true,"title":"The internet",
    "help":"Everything that is neither this computer nor near you. Agents need it to work and to be installed."},
  {"key":"limits.git_guard","effective":false,"title":"Protect Git settings and hooks",
    "help":"Agents cannot change Git settings and hooks in shared folders. Commits still work."},
  {"key":"limits.no_nested_containers","effective":false,"title":"Protect this computer's kernel",
    "help":"Programs cannot make containers or sandboxes of their own, which exposes less of this computer's kernel. Codex's own sandbox stops working."},
  {"key":"limits.pids_limit","effective":null,"title":"Most processes at once",
    "help":"The most processes and threads a dungeon may run, at least 64. 0 is the container engine's own limit."}
  ],"dungeons":[],"folders":[],"boot":{"on":null,"commands":[]}}"#;

/// `update --check --json`.
pub const VERSIONS: &str = concat!(
    r#"{"format":1,
  "self":{"installed":""#,
    env!("CARGO_PKG_VERSION"),
    r#"","newest":"99.1.0","available":true,"install":"release","can_update":true,
    "notes":"https://github.com/Dark-Roast-Cyber/dungeon/releases/tag/v99.1.0","error":null},
  "agents":{"opencode":{"newest":"2.7.0","error":null},"claude":{"newest":"2.1.358","error":null},
    "codex":{"newest":"0.180.0","error":null}},
  "dungeons":[
    {"name":"work","state":"running","agents":[
      {"agent":"opencode","installed":"2.6.7","available":true},
      {"agent":"claude","installed":"2.1.358","available":false}],
      "image_built":"2026-12-30T15:54:45.57Z","restart_needed":true,"error":null},
    {"name":"scratch","state":"stopped","agents":[{"agent":"codex","installed":null,"available":null}],
      "image_built":"2026-11-02T08:00:00Z","restart_needed":false,"error":null},
    {"name":"new","state":"not started yet","agents":[],"image_built":null,"restart_needed":false,"error":null}
  ]}"#
);

/// `usage --disk --json` of "work".
pub const DISK: &str = r#"{"format":1,"time":1798856971.5,"computer":{"processors":8,"memory":33554432000},
  "dungeons":[{"name":"work","state":"running","cpu_seconds":812.5,"memory":1400000000,"processes":42,
    "disk":{"home":2310000000,"copies":184000000,"image":1420000000},"error":null}]}"#;

/// `usage --json`, which says nothing else the second time: there is no chart of it.
pub const USAGE: &str = r#"{"format":1,"time":1798856971.5,"computer":{"processors":8,"memory":33554432000},
  "dungeons":[{"name":"work","state":"running","cpu_seconds":812.5,"memory":1400000000,"processes":42,
    "disk":null,"error":null}]}"#;

/// What a pretended command does next.
#[derive(Clone)]
pub enum Reply {
    Line(String),
    /// On standard output.
    Output(String),
    /// Why it fails, in Dungeon's words.
    Error(String),
    /// Ask, with what agreeing does. A no skips to the last line and fails.
    Ask(Kind, &'static str),
    /// Stay at work.
    Hang,
}

type Script = (&'static str, Vec<Reply>, i32);

pub struct Fake {
    list: Mutex<Result<String, Problem>>,
    scripts: Vec<Script>,
    answers: Mutex<Vec<(&'static str, Result<String, Problem>)>>,
    ran: Mutex<Vec<String>>,
}

impl Fake {
    pub fn new() -> Self {
        Self {
            list: Mutex::new(Ok(LIST.into())),
            scripts: Vec::new(),
            answers: Mutex::new(vec![
                ("--dungeon=work status --json", Ok(STATUS.into())),
                ("--dungeon=scratch status --json", Ok(STATUS_STOPPED.into())),
                ("config --json", Ok(CONFIG.into())),
                ("update --check --json", Ok(VERSIONS.into())),
                ("usage --json", Ok(USAGE.into())),
                ("usage --disk --json", Ok(DISK.into())),
            ]),
            ran: Mutex::default(),
        }
    }

    /// A command with the argument `word` does `replies` and ends with `code`. Others
    /// succeed at once.
    pub fn on(mut self, word: &'static str, replies: Vec<Reply>, code: i32) -> Self {
        self.scripts.push((word, replies, code));
        self
    }

    /// A read whose arguments contain `words`, such as "status --json", answers `json`, or
    /// text if it is `App::print` that reads. The last one that fits counts.
    pub fn answers(self, words: &'static str, json: &str) -> Self {
        self.set_answer(words, json);
        self
    }

    /// A read whose arguments contain `words` fails.
    pub fn refuses(self, words: &'static str, problem: Problem) -> Self {
        self.set(words, Err(problem));
        self
    }

    /// The same from now on.
    pub fn set_answer(&self, words: &'static str, json: &str) {
        self.set(words, Ok(json.into()));
    }

    fn set(&self, words: &'static str, answer: Result<String, Problem>) {
        let mut answers = self.answers.lock().unwrap_or_else(PoisonError::into_inner);
        answers.retain(|(other, _)| *other != words);
        answers.push((words, answer));
    }

    /// What `list --json` says from now on.
    pub fn lists(self, list: Result<&str, Problem>) -> Self {
        self.set_list(list);
        self
    }

    pub fn set_list(&self, list: Result<&str, Problem>) {
        *self.list.lock().unwrap_or_else(PoisonError::into_inner) = list.map(Into::into);
    }

    pub fn read(&self, args: &[&str]) -> Result<String, Problem> {
        self.note(args.join(" "));
        let args = args.join(" ");
        if args == "list --json" {
            let list = self.list.lock().unwrap_or_else(PoisonError::into_inner);
            return list.clone();
        }
        let answers = self.answers.lock().unwrap_or_else(PoisonError::into_inner);
        let found = answers.iter().rev().find(|(words, _)| args.contains(words));
        found.map_or_else(
            || Err(Problem::Said(format!("The fake has no answer to {args}"))),
            |(_, answer)| answer.clone(),
        )
    }

    pub fn start(&self, args: &[String], report: impl Fn(Event) + 'static) -> Running {
        self.note(args.join(" "));
        let found = self
            .scripts
            .iter()
            .find(|(word, ..)| args.iter().any(|arg| arg == word));
        let (replies, code) =
            found.map_or((vec![], 0), |(_, replies, code)| (replies.clone(), *code));
        let left = Mutex::new(VecDeque::from(replies));
        let go_on = move |yes: bool| {
            let mut left = left.lock().unwrap_or_else(PoisonError::into_inner);
            if !yes {
                let last = left.pop_back();
                left.clear();
                left.extend(last);
            }
            while let Some(reply) = left.pop_front() {
                match reply {
                    Reply::Line(line) => report(Event::Line(line)),
                    Reply::Output(line) => report(Event::Output(line)),
                    Reply::Error(text) => report(Event::Error(text)),
                    Reply::Ask(kind, action) => {
                        return report(Event::Question(Question::fake(kind, action)));
                    }
                    Reply::Hang => return,
                }
            }
            let code = Some(if yes { code } else { 1 });
            let remote = false;
            report(Event::Ended(End { code, remote }));
        };
        go_on(true);
        Running::fake(go_on)
    }

    fn note(&self, args: String) {
        self.ran
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(args);
    }

    #[cfg(test)]
    pub fn ran(&self) -> Vec<String> {
        self.ran.lock().unwrap().clone()
    }

    #[cfg(test)]
    pub fn count(&self, args: &str) -> usize {
        self.ran().iter().filter(|ran| *ran == args).count()
    }
}

/// Make `app` show made-up dungeons. Scenes start with this, so that a picture never shows
/// or touches real ones.
pub fn show(app: &mut App, fake: Fake) {
    app.home = "/home/me".into();
    app.cli = Some(Cli::Fake(Arc::new(fake)));
    app.refresh();
}

/// An executable shell script. Another process writes it: a file this one has open for
/// writing is "busy" to a test that starts a program at the same moment.
#[cfg(all(test, unix))]
pub fn script(folder: &std::path::Path, name: &str, body: &str) -> std::path::PathBuf {
    let path = folder.join(name);
    let written = std::process::Command::new("/bin/sh")
        .args([
            "-c",
            r#"printf '#!/bin/sh\n%s\n' "$2" > "$1"; chmod 700 "$1""#,
            "sh",
        ])
        .args([path.as_os_str(), body.as_ref()])
        .status();
    assert!(written.unwrap().success());
    path
}
