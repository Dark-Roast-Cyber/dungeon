//! `status --json`: what there is to know about one dungeon, for other programs.
//! docs/architecture.md describes the fields.

use super::*;
use crate::env::Project;
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

/// How long comparing safe copies may take.
const COMPARE: Duration = Duration::from_secs(20);

/// What could not be found out is null. `error` says why the dungeon's state is unknown,
/// `problems` why anything else is.
#[derive(Default, Serialize)]
struct Facts {
    format: u8,
    name: String,
    engine: Option<Engine>,
    state: Option<String>,
    error: Option<String>,
    image: Image,
    restart: Restart,
    folders: Vec<Folder>,
    network: Reach,
    limits: LimitFacts,
    agents: Vec<Agent>,
    running: Option<Vec<String>>,
    opencode: Opencode,
    ssh: Ssh,
    problems: Vec<String>,
}

#[derive(Default, Serialize)]
struct Image {
    name: Option<String>,
    custom: Option<bool>,
    present: Option<bool>,
}

#[derive(Default, Serialize)]
struct Restart {
    needed: Option<bool>,
    changes: Vec<String>,
    /// False if `changes` cannot name them.
    exact: bool,
}

#[derive(Serialize)]
struct Folder {
    path: PathBuf,
    /// The same folder as programs on this computer spell it.
    local_path: String,
    name: String,
    mode: Mode,
    /// Where it is in the dungeon.
    inside: String,
    exists: bool,
    settings_folder: bool,
    /// Changes in a safe copy that were not applied yet.
    pending: Option<usize>,
}

#[derive(Default, Serialize)]
struct Reach {
    localhost: Option<bool>,
    local_network: Option<bool>,
    internet: Option<bool>,
    allow: Vec<Range>,
    block: Vec<Range>,
    in_effect: Option<bool>,
}

#[derive(Default, Serialize)]
struct LimitFacts {
    git_guard: Option<bool>,
    no_nested_containers: Option<bool>,
    pids_limit: Option<u32>,
    nesting_blocked: Option<bool>,
}

#[derive(Serialize)]
struct Agent {
    agent: Harness,
    name: &'static str,
    selected: Option<bool>,
    installed: Option<bool>,
    version: Option<String>,
    signed_in: Option<bool>,
}

#[derive(Default, Serialize)]
struct Opencode {
    mode: Option<ConfigMode>,
    imported: Vec<String>,
    shared: Option<bool>,
    outdated: Option<bool>,
    available: Option<Vec<String>>,
}

#[derive(Default, Serialize)]
struct Ssh {
    name: Option<String>,
    port: Option<u16>,
    user: Option<&'static str>,
    key_file: Option<String>,
    host_key: Option<String>,
    extra_keys: Option<usize>,
    reachable: Option<bool>,
}

pub(super) fn status_json(name: &str) -> Result<i32> {
    let agent = |agent: Harness| Agent {
        agent,
        name: agent.name(),
        selected: None,
        installed: None,
        version: None,
        signed_in: None,
    };
    let mut facts = Facts {
        format: 1,
        name: name.into(),
        agents: Harness::ALL.map(agent).into(),
        ..Facts::default()
    };
    match Env::load(name) {
        Ok(env) => facts.fill(&env),
        Err(e) => facts.error = Some(e.to_string()),
    }
    println!("{}", serde_json::to_string(&facts)?);
    Ok(0)
}

/// How many changes each safe copy has. A dungeon can fill its copy with more than can be
/// compared in time, which must not keep the rest from being shown. The program does not
/// wait for this when it ends.
fn compare_copies(name: &str) -> Receiver<(String, Option<usize>)> {
    let (sender, receiver) = std::sync::mpsc::channel();
    let name = name.to_owned();
    std::thread::spawn(move || {
        let Ok(env) = Env::load(&name) else { return };
        for project in env.config.projects.iter().filter(|p| p.mode == Mode::Copy) {
            let _ = sender.send((project.name.clone(), pending(&env, project)));
        }
    });
    receiver
}

impl Facts {
    fn fill(&mut self, env: &Env) {
        self.recorded(env);
        let guest = Guest::new(env);
        std::thread::scope(|s| {
            // Both compare files, which takes a while for a large copy.
            let outdated = s.spawn(|| import::outdated(env));
            let copies = compare_copies(&env.name);
            match guest.state() {
                Ok((state, spec)) => self.container(&guest, &state, &spec),
                Err(e) => self.error = Some(e.to_string()),
            }
            self.opencode.outdated = Some(finished(outdated));
            let end = Instant::now() + COMPARE;
            let mut counts = BTreeMap::new();
            while let Ok((copy, count)) =
                copies.recv_timeout(end.saturating_duration_since(Instant::now()))
            {
                counts.insert(copy, count);
            }
            for folder in self.folders.iter_mut().filter(|f| f.mode == Mode::Copy) {
                folder.pending = counts.get(&folder.name).copied().flatten();
                if folder.pending.is_none() {
                    self.problems.push(format!(
                        "the safe copy {} could not be compared with your folder",
                        folder.name
                    ));
                }
            }
        });
    }

    /// The result, or null with the reason among the problems.
    fn known<T>(&mut self, found: Result<T>) -> Option<T> {
        found.map_err(|e| self.problems.push(e.to_string())).ok()
    }

    /// What needs no engine.
    fn recorded(&mut self, env: &Env) {
        let config = &env.config;
        self.engine = Some(config.engine);
        let folder = |project: &Project| Folder {
            path: project.path.clone(),
            local_path: crate::windows::paths::local(&project.path),
            name: project.name.clone(),
            mode: project.mode,
            inside: env.guest_path(project),
            exists: env.mount_source(project).is_dir(),
            settings_folder: crate::paths::is_settings(&project.path),
            pending: None,
        };
        self.folders = config.projects.iter().map(folder).collect();
        self.network = Reach {
            localhost: Some(env.network.localhost),
            local_network: Some(env.network.local_network),
            internet: Some(env.network.internet),
            allow: env.network.allow.clone(),
            block: env.network.block.clone(),
            in_effect: None,
        };
        self.limits = LimitFacts {
            git_guard: Some(env.limits.git_guard),
            no_nested_containers: Some(env.limits.no_nested_containers),
            pids_limit: env.limits.pids_limit,
            nesting_blocked: None,
        };
        for agent in &mut self.agents {
            agent.selected = Some(config.harnesses.contains(&agent.agent));
        }
        let available = self.known(import::available());
        self.opencode = Opencode {
            mode: Some(config.config_mode()),
            imported: config.opencode_import.clone(),
            shared: Some(import::shared(env)),
            outdated: None,
            available,
        };
        let key = match crate::windows::home() {
            Some(home) => crate::windows::ssh::key_path(&home, &env.name),
            None => ssh::key_path(env),
        };
        let extra_keys = self.known(ssh::extra_keys(env));
        self.ssh = Ssh {
            name: Some(ssh::name(env)),
            port: Some(env.config.ssh_port),
            user: Some("dungeon"),
            key_file: key.is_file().then(|| crate::windows::paths::local(&key)),
            host_key: ssh::host_fingerprint(env),
            extra_keys: extra_keys.map(|keys| keys.lines().count()),
            reachable: None,
        };
    }

    /// What the engine and the running dungeon say.
    fn container(&mut self, guest: &Guest<'_>, state: &State, spec: &str) {
        let env = guest.env;
        self.state = Some(state.describe().into());
        self.restart = self.known(restart(guest, state, spec)).unwrap_or_default();
        self.image.name = self.known(guest.image());
        self.image.custom = Some(env.config.image.is_some());
        let running = *state == State::Running;
        // Before the rest, which would be listed as running work itself.
        self.running = self.known(if running {
            guest.sessions()
        } else {
            Ok(vec![])
        });
        std::thread::scope(|s| {
            let image = s.spawn(|| guest.image_present());
            if running {
                let agents = s.spawn(|| probe(guest).0);
                let network = s.spawn(|| guest.network_limited());
                let nesting =
                    (env.limits.no_nested_containers).then(|| s.spawn(|| guest.nesting_blocked()));
                let reachable = s.spawn(|| ssh::config_path(env).exists() && ssh::reachable(env));
                self.probed(finished(agents));
                self.network.in_effect = self.known(finished(network));
                self.limits.nesting_blocked = nesting.map(finished);
                self.ssh.reachable = Some(finished(reachable));
            }
            self.image.present = self.known(finished(image));
        });
    }

    fn probed(&mut self, found: Vec<(Harness, String, String)>) {
        if found.iter().all(|(_, auth, _)| auth.is_empty()) {
            self.problems
                .push("the agents in the dungeon could not be checked".into());
        }
        for (agent, (_, auth, version)) in self.agents.iter_mut().zip(found) {
            agent.installed = (!auth.is_empty()).then_some(auth != "missing");
            agent.version = Some(short_version(&version).to_string()).filter(|v| !v.is_empty());
            agent.signed_in = match auth.as_str() {
                "yes" => Some(true),
                "no" => Some(false),
                _ => None,
            };
        }
    }
}

fn restart(guest: &Guest<'_>, state: &State, spec: &str) -> Result<Restart> {
    let needed = stale(guest, state, spec)?;
    let old = if needed {
        guest.recorded_args(spec)
    } else {
        None
    };
    Ok(Restart {
        needed: Some(needed),
        exact: !needed || old.is_some(),
        changes: match old {
            Some(old) => describe_changes(guest.env, &old, &guest.create_args()?),
            None => vec![],
        },
    })
}
