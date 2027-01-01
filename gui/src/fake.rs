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
    "ssh_port":null,"error":"config.json cannot be read: EOF while parsing\u001b[2J"}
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
  "opencode":{"mode":"follow","imported":["AGENTS.md","agents"],"shared":false,"outdated":false},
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

/// What a pretended command does next.
#[derive(Clone)]
pub enum Reply {
    Line(String),
    /// On standard output.
    Output(String),
    /// Ask, with what agreeing does. A no skips to the last line and fails.
    Ask(Kind, &'static str),
    /// Stay at work.
    Hang,
}

type Script = (&'static str, Vec<Reply>, i32);

pub struct Fake {
    list: Mutex<Result<String, Problem>>,
    scripts: Vec<Script>,
    answers: Vec<(&'static str, Result<String, Problem>)>,
    ran: Mutex<Vec<String>>,
}

impl Fake {
    pub fn new() -> Self {
        Self {
            list: Mutex::new(Ok(LIST.into())),
            scripts: Vec::new(),
            answers: vec![
                ("--dungeon=work status --json", Ok(STATUS.into())),
                ("--dungeon=scratch status --json", Ok(STATUS_STOPPED.into())),
            ],
            ran: Mutex::default(),
        }
    }

    /// A command with the argument `word` does `replies` and ends with `code`. Others
    /// succeed at once.
    pub fn on(mut self, word: &'static str, replies: Vec<Reply>, code: i32) -> Self {
        self.scripts.push((word, replies, code));
        self
    }

    /// A read whose arguments contain `words`, such as "status --json", answers `json`,
    /// or text if it is `App::print` that reads.
    pub fn answers(mut self, words: &'static str, json: &str) -> Self {
        self.answers.push((words, Ok(json.into())));
        self
    }

    /// Such a read fails.
    pub fn fails(mut self, words: &'static str, problem: Problem) -> Self {
        self.answers.push((words, Err(problem)));
        self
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
        // The last one counts.
        let mut answers = self.answers.iter().rev();
        let found = answers.find(|(words, _)| args.contains(words));
        found
            .map(|(_, answer)| answer.clone())
            .unwrap_or_else(|| Err(Problem::Said(format!("The fake has no answer to {args}"))))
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
