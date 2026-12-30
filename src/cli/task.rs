//! Experimental `dungeon task`: commands an agent on this computer may hand to a
//! throwaway container. A task has its own copy of one folder and its own home; a round
//! is one container that runs one command. `[tasks]` in `config.toml` turns it on and
//! sets the most a caller can ask for. There is no daemon: the engine runs the command,
//! and every call here reads its state back from the engine.
//!
//! Safe mode compares a copy by whole files and includes ignored ones. A task installs
//! packages, builds and has its own output edited by others, so it uses Git instead.

use super::*;
use crate::engine::{TRY_NAMESPACE, bind};
use crate::env::Project;
use crate::paths::{check_project_path, guest_home, private_dir, root, tilde, write_private};
use crate::settings::Tasks;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::Read;
use std::process::{Command, Stdio};
use std::time::Duration;

/// How long to wait past the limit before stopping a round from outside.
const GRACE: u64 = 30;
const LOG_LINES: &str = "100";

/// `tasks/ID/task.json`: the latest round as requested.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    /// Engine, image and the copied folder.
    config: Config,
    /// Where commands start inside the copy.
    workdir: String,
    /// 0 until the first one could start.
    round: u32,
    command: Vec<String>,
    offline: bool,
    minutes: u32,
    started: u64,
}

#[derive(Debug, PartialEq)]
enum Round {
    Running,
    Exited {
        code: i32,
        seconds: u64,
    },
    /// No trustworthy exit code: the container is gone or was cut off, for example by a reboot.
    Lost,
}

/// Its `Env` is never saved and is named `task_ID`. No dungeon's name has a `_`, so its
/// container and home are never a dungeon's.
struct Task {
    id: String,
    env: Env,
    record: Record,
}

pub(super) fn run(command: TaskCmd) -> Result<i32> {
    match command {
        TaskCmd::Start(options) => {
            let task = start(options)?;
            println!("{}", task.id);
            eprintln!(
                "Next: `dungeon task result {0} --wait`, then `dungeon task continue {0} -- COMMAND` or `dungeon task end {0}`.",
                task.id
            );
            Ok(0)
        }
        TaskCmd::Run { start: options, rm } => {
            let task = start(options)?;
            eprintln!("Task {} started.", task.id);
            let round = task.wait()?;
            let _lock = lock(&task.env.dir)?;
            task.report(&round, rm)?;
            if rm {
                task.remove()?;
            }
            Ok(match round {
                Round::Exited { code, .. } => code,
                _ => 1,
            })
        }
        TaskCmd::Status { id: Some(id) } => {
            let (task, _lock) = Task::open(&id)?;
            println!("{}", task.line()?);
            Ok(0)
        }
        TaskCmd::Status { id: None } => {
            prune()?;
            for id in ids()? {
                match Task::open(&id).and_then(|(task, _lock)| task.line()) {
                    Ok(line) => println!("{line}"),
                    Err(e) => println!("{id}\tunreadable: {e}"),
                }
            }
            Ok(0)
        }
        TaskCmd::Result {
            id,
            wait,
            patch,
            log,
        } => {
            let mut opened = Task::open(&id)?;
            if wait {
                drop(opened.1);
                opened.0.wait()?;
                // Reopen: the task may have been continued or ended meanwhile.
                opened = Task::open(&id)?;
            }
            let (task, _lock) = opened;
            if log {
                std::io::copy(&mut task.log(&[])?, &mut std::io::stdout())?;
            } else if patch {
                task.require_idle()?;
                task.git(DIFF, &["--binary"], false, Stdio::inherit())?;
            } else {
                task.report(&task.round()?, false)?;
            }
            Ok(0)
        }
        TaskCmd::Continue {
            id,
            sync,
            ask,
            command,
        } => {
            let settings = allowed()?;
            let (mut task, _lock) = Task::open(&id)?;
            task.require_idle()?;
            if task.record.round == 0 {
                return Err(Error::new(format!(
                    "task {id} was not started completely. Delete it with `dungeon task end {id}`"
                )));
            }
            check_folder(&settings.tasks, &task.folder().path)?;
            let most = settings.tasks.minutes();
            let minutes = minutes(most, &ask)?.unwrap_or(task.record.minutes.min(most));
            if sync {
                task.sync()?;
            }
            task.record.command = command;
            task.record.minutes = minutes;
            task.record.offline |= ask.offline || offline(&settings, &task.env.name);
            task.launch(&settings.tasks)?;
            eprintln!(
                "Task {id} round {} started. Next: `dungeon task result {id} --wait`.",
                task.record.round
            );
            Ok(0)
        }
        TaskCmd::End { id } => {
            let (task, _lock) = Task::open(&id)?;
            task.remove()?;
            ui::ok(&format!(
                "Ended task {id}. Its copy and home are deleted; your folder stays as it is."
            ));
            Ok(0)
        }
    }
}

/// The settings, if they allow tasks at all.
fn allowed() -> Result<Settings> {
    let settings = Settings::load()?;
    if settings.tasks.enabled {
        return Ok(settings);
    }
    Err(Error::new(format!(
        "tasks are experimental and off. Only you can allow them, in {}:\n[tasks]\nenabled = true",
        tilde(&settings::path()?)
    )))
}

fn check_folder(tasks: &Tasks, folder: &Path) -> Result<()> {
    if tasks.allows(folder) {
        return Ok(());
    }
    Err(Error::new(format!(
        "{} is not in the folders that [tasks] in config.toml allows",
        tilde(folder)
    )))
}

/// Limits on addresses need a network made for one dungeon. A task has none, so it goes
/// without a network rather than around them.
fn offline(settings: &Settings, name: &str) -> bool {
    settings.tasks.offline || !settings.network(name).is_open()
}

fn minutes(most: u32, ask: &TaskAsk) -> Result<Option<u32>> {
    match ask.minutes {
        Some(n) if n > most => Err(Error::new(format!(
            "--minutes {n} is more than the {most} that config.toml allows for tasks"
        ))),
        asked => Ok(asked),
    }
}

/// The Git checkout around the working directory, or the directory itself.
fn checkout() -> Result<PathBuf> {
    let cwd = fs::canonicalize(std::env::current_dir()?)?;
    let found = cwd
        .ancestors()
        .take_while(|dir| check_project_path(dir).is_ok())
        .find(|dir| dir.join(".git").exists());
    Ok(found.unwrap_or(&cwd).to_path_buf())
}

fn start(options: TaskStart) -> Result<Task> {
    let settings = allowed()?;
    let most = settings.tasks.minutes();
    let minutes = minutes(most, &options.ask)?.unwrap_or(most);
    let folder = match options.folder {
        Some(folder) => crate::paths::real_folder(&folder)?,
        None => checkout()?,
    };
    check_folder(&settings.tasks, &folder)?;
    prune()?;
    let image = settings.at(Some(&folder)).image;
    // Tasks have no SSH, so the port is never used.
    let mut env = new_env("task", None, image, Some(1024))?;
    env.add_project(&folder, None, Mode::Copy)?;
    // Random; an ID in use makes creating its directory fail.
    let seed = std::hash::BuildHasher::hash_one(&std::hash::RandomState::new(), 0);
    let id = format!("{:06x}", seed & 0xff_ffff);
    env = in_memory(&id, env.config)?;
    let cwd = fs::canonicalize(std::env::current_dir()?)?;
    let record = Record {
        workdir: match env.copied(&cwd) {
            Some((_, path)) => path,
            None => env.guest_path(&env.config.projects[0]),
        },
        config: env.config.clone(),
        round: 0,
        command: options.command,
        offline: options.ask.offline || offline(&settings, &env.name),
        minutes,
        started: now(),
    };
    private_dir(&tasks_dir()?)?;
    fs::create_dir(&env.dir)?;
    let _lock = lock(&env.dir)?;
    let mut task = Task { id, env, record };
    // Saved first, so an interrupted start can still be ended.
    let launched = task
        .save()
        .and_then(|()| task.copy())
        .and_then(|()| task.launch(&settings.tasks));
    if let Err(e) = launched {
        let _ = task.remove();
        return Err(e);
    }
    Ok(task)
}

fn in_memory(id: &str, config: Config) -> Result<Env> {
    let settings = Settings::load()?;
    let name = format!("task_{id}");
    Ok(Env {
        dir: tasks_dir()?.join(id),
        config,
        saved: Default::default(),
        network: settings.network(&name),
        limits: settings.limits(&name),
        name,
    })
}

fn tasks_dir() -> Result<PathBuf> {
    Ok(root()?.join("tasks"))
}

fn ids() -> Result<Vec<String>> {
    let mut ids: Vec<String> = match fs::read_dir(tasks_dir()?) {
        Ok(entries) => entries
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|id| valid_id(id))
            .collect(),
        Err(_) => vec![],
    };
    ids.sort();
    Ok(ids)
}

fn valid_id(id: &str) -> bool {
    id.len() == 6 && id.bytes().all(|b| b"0123456789abcdef".contains(&b))
}

/// One Dungeon process changes a task at a time.
fn lock(dir: &Path) -> Result<File> {
    let file = File::create(dir.join("lock"))?;
    file.lock()?;
    Ok(file)
}

fn now() -> u64 {
    std::time::UNIX_EPOCH
        .elapsed()
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// Delete tasks nobody has used for `keep_days`. Runs with `start` and `status`; there is
/// no background process.
fn prune() -> Result<()> {
    let keep = u64::from(Settings::load()?.tasks.keep_days()) * 86400;
    for id in ids()? {
        let dir = tasks_dir()?.join(&id);
        let free = File::create(dir.join("lock")).is_ok_and(|lock| lock.try_lock().is_ok());
        if !free {
            continue;
        }
        let Ok((task, _lock)) = Task::open(&id) else {
            continue;
        };
        let last = match task.round() {
            Ok(Round::Exited { seconds, .. }) => task.record.started + seconds,
            Ok(Round::Lost) => task.record.started,
            _ => continue,
        };
        if now() > last + keep && task.remove().is_ok() {
            ui::note(&format!("deleted task {id}, which was not used lately."));
        }
    }
    Ok(())
}

impl Task {
    fn open(id: &str) -> Result<(Task, File)> {
        let dir = tasks_dir()?.join(id);
        if !valid_id(id) || !dir.is_dir() {
            return Err(Error::new(format!(
                "there is no task {id:?}. See `dungeon task status`"
            )));
        }
        let lock = lock(&dir)?;
        let file = dir.join("task.json");
        let record: Record = fs::read(&file)
            .map_err(Error::from)
            .and_then(|bytes| Ok(serde_json::from_slice(&bytes)?))
            .map_err(|e| Error::new(format!("{}: {e}", file.display())))?;
        let task = Task {
            id: id.into(),
            env: in_memory(id, record.config.clone())?,
            record,
        };
        Ok((task, lock))
    }

    fn save(&self) -> Result<()> {
        let mut bytes = serde_json::to_vec_pretty(&self.record)?;
        bytes.push(b'\n');
        write_private(&self.env.dir.join("task.json"), &bytes)
    }

    fn guest(&self) -> Guest<'_> {
        Guest::new(&self.env)
    }

    fn folder(&self) -> &Project {
        &self.env.config.projects[0]
    }

    fn limit(&self) -> u64 {
        u64::from(self.record.minutes) * 60
    }

    /// Run an engine command, with the engine's own message on failure.
    fn engine(&self, args: &[&str]) -> Result<String> {
        let engine = self.env.config.engine;
        output(engine.command().args(args))
            .map_err(|why| Error::new(format!("{} {} failed: {why}", engine.program(), args[0])))
    }

    /// Copy the folder and record the copy as what patches start from.
    fn copy(&self) -> Result<()> {
        self.guest().prepare()?;
        let folder = self.folder();
        let report = copy::copy_project(&folder.path, &self.env.copy_dir(folder))?;
        eprintln!(
            "Copied {} ({}) from {}.",
            ui::count(report.files, "file"),
            ui::size(report.bytes),
            tilde(&folder.path)
        );
        if let Some(first) = report.skipped.first() {
            eprintln!(
                "Left out {} that are links, unreadable or may hold credentials, such as {}.",
                ui::count(report.skipped.len(), "file"),
                ui::clean(first)
            );
        }
        fs::create_dir(self.env.dir.join("base"))?;
        self.git(BASELINE, &[], false, Stdio::piped())?;
        Ok(())
    }

    /// Replace the last round's container with one for the recorded command.
    fn launch(&mut self, tasks: &Tasks) -> Result<()> {
        // Again, because Dungeon may have been updated or its settings changed.
        self.guest().prepare()?;
        if self.env.limits.no_nested_containers {
            self.once(&[], TRY_NAMESPACE, &[], Stdio::piped())
                .map_err(|_| Error::new("Dungeon could not confirm that programs in a task cannot make containers of their own, so nothing was run"))?;
        }
        let args = self.create_args(tasks)?;
        self.guest().remove_container()?;
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        self.engine(&refs)?;
        self.confirm(tasks)?;
        self.record.started = now();
        self.record.round += 1;
        self.save()?;
        self.engine(&["start", &self.guest().container()])?;
        Ok(())
    }

    fn create_args(&self, tasks: &Tasks) -> Result<Vec<String>> {
        let (guest, folder) = (self.guest(), self.folder());
        let mut args = vec![
            "create".to_string(),
            "--name".into(),
            guest.container(),
            "--label".into(),
            format!("{}={}", crate::engine::LABEL_ENV, self.env.name),
        ];
        args.extend(guest.confined()?);
        args.extend([
            "--mount".into(),
            format!("type=volume,src={},dst={}", guest.volume(), guest_home()),
        ]);
        let source = self.env.copy_dir(folder);
        args.extend(bind(
            guest.engine,
            &source,
            &self.env.guest_path(folder),
            false,
        )?);
        args.extend(["--workdir".into(), self.record.workdir.clone()]);
        if self.record.offline {
            args.push("--network=none".into());
        }
        if let Some(mb) = tasks.memory_mb {
            // Equal values leave no extra swap on top of the limit.
            args.extend([format!("--memory={mb}m"), format!("--memory-swap={mb}m")]);
        }
        if let Some(most) = self.env.limits.pids_limit {
            args.push(format!("--pids-limit={most}"));
        }
        // Files on both engines: journald, Podman's default on some hosts, may drop lines.
        match guest.engine {
            Engine::Podman => args.extend([
                "--log-driver=k8s-file".into(),
                // Podman also enforces the limit from outside the container.
                format!("--timeout={}", self.limit() + GRACE),
            ]),
            Engine::Docker => args.push("--log-driver=json-file".into()),
        }
        args.extend([
            "--entrypoint=timeout".into(),
            guest.image()?,
            "--kill-after=10".into(),
            self.limit().to_string(),
        ]);
        args.extend(self.record.command.iter().cloned());
        Ok(args)
    }

    /// Read the limits back before anything runs, so an engine that ignores one stops
    /// the task instead of running it with wider access.
    fn confirm(&self, tasks: &Tasks) -> Result<()> {
        let format = "{{.HostConfig.NetworkMode}}|{{.HostConfig.Memory}}|{{.HostConfig.PidsLimit}}";
        let name = self.guest().container();
        let out = self.engine(&["container", "inspect", "--format", format, &name])?;
        let memory = tasks.memory_mb.map(|mb| (u64::from(mb) << 20).to_string());
        let wanted = [
            ("offline", self.record.offline.then(|| "none".to_string())),
            ("memory_mb", memory),
            (
                "pids_limit",
                self.env.limits.pids_limit.map(|n| n.to_string()),
            ),
        ];
        for ((name, wanted), actual) in wanted.iter().zip(out.trim().split('|')) {
            if let Some(wanted) = wanted
                && wanted != actual
            {
                let _ = self.guest().remove_container();
                return Err(Error::new(format!(
                    "{} did not apply {name} (asked for {wanted}, got {actual}), so nothing was run",
                    self.env.config.engine.program()
                )));
            }
        }
        Ok(())
    }

    fn inspect(&self) -> Result<Round> {
        let guest = self.guest();
        // Also tells an engine that does not work from a missing container.
        if guest.state()?.0 == State::Absent {
            return Ok(Round::Lost);
        }
        let format = "{{.State.Status}}|{{.State.ExitCode}}|{{json .State.StartedAt}}|{{json .State.FinishedAt}}";
        let out = self.engine(&[
            "container",
            "inspect",
            "--format",
            format,
            &guest.container(),
        ])?;
        Ok(parse_round(out.trim()))
    }

    /// The latest round. One that outlived its limit is stopped here: a command can
    /// defeat the timer inside its own container.
    fn round(&self) -> Result<Round> {
        let round = self.inspect()?;
        if round == Round::Running && now() > self.record.started + self.limit() + GRACE {
            self.engine(&["kill", &self.guest().container()])?;
            return self.inspect();
        }
        Ok(round)
    }

    fn wait(&self) -> Result<Round> {
        let mut pause = 100;
        loop {
            match self.round()? {
                Round::Running => std::thread::sleep(Duration::from_millis(pause)),
                done => return Ok(done),
            }
            pause = (pause * 3 / 2).min(3000);
        }
    }

    fn require_idle(&self) -> Result<()> {
        match self.round()? {
            Round::Running => Err(Error::new(format!(
                "task {0} is still running. Wait with `dungeon task result {0} --wait`, or stop and delete it with `dungeon task end {0}`",
                self.id
            ))),
            _ => Ok(()),
        }
    }

    fn describe(&self, round: &Round) -> String {
        let limit = clock(self.limit());
        match round {
            Round::Running => format!(
                "running for {} (limit {limit})",
                clock(now().saturating_sub(self.record.started))
            ),
            Round::Exited { seconds, .. } if *seconds >= self.limit() => {
                format!("stopped at its time limit of {limit}")
            }
            Round::Exited { code, seconds } => format!("exit {code} after {}", clock(*seconds)),
            Round::Lost => "interrupted, no exit code (run it again with `continue`)".into(),
        }
    }

    fn line(&self) -> Result<String> {
        Ok(format!(
            "{}\t{}\t{}\tround {}\t{}",
            self.id,
            self.describe(&self.round()?),
            tilde(&self.folder().path),
            self.record.round,
            self.shown_command()
        ))
    }

    fn shown_command(&self) -> String {
        ui::clean(&self.record.command.join(" "))
    }

    /// The end of the log and the changed files. `full` prints the whole log and patch,
    /// for a task about to be deleted.
    fn report(&self, round: &Round, full: bool) -> Result<()> {
        let id = &self.id;
        let network = if self.record.offline { ", offline" } else { "" };
        println!(
            "Task {id} round {}{network}: {}",
            self.record.round,
            self.describe(round)
        );
        println!("Command: {}", self.shown_command());
        let mut log = Vec::new();
        if full {
            println!("\nLog:");
            self.log(&[])?.read_to_end(&mut log)?;
        } else {
            println!(
                "\nLog (last {LOG_LINES} lines; all of it: `dungeon task result {id} --log`):"
            );
            self.log(&["--tail", LOG_LINES])?.read_to_end(&mut log)?;
            log.drain(..log.len().saturating_sub(1 << 16));
        }
        for line in String::from_utf8_lossy(&log).lines() {
            let line: Vec<String> = line.split('\t').map(ui::clean).collect();
            println!("  {}", line.join("\t"));
        }
        if *round == Round::Running {
            return Ok(());
        }
        let changes = self.git(DIFF, &["--stat=100", "--summary"], false, Stdio::piped())?;
        if changes.is_empty() {
            println!("\nNo changed files.");
            return Ok(());
        }
        if full {
            println!("\nChanged files:");
        } else {
            println!("\nChanged files (patch: `dungeon task result {id} --patch`):");
        }
        for line in changes.lines() {
            println!(" {}", ui::clean(line));
        }
        if full {
            println!("\nPatch:");
            self.git(DIFF, &["--binary"], false, Stdio::inherit())?;
        }
        Ok(())
    }

    /// The round's stdout and stderr as one stream.
    fn log(&self, options: &[&str]) -> Result<std::io::PipeReader> {
        let (reader, writer) = std::io::pipe()?;
        if self.guest().state()?.0 != State::Absent {
            let mut command = self.env.config.engine.command();
            command
                .arg("logs")
                .args(options)
                .arg(self.guest().container());
            command.stdin(Stdio::null()).stderr(writer.try_clone()?);
            command.stdout(writer).spawn()?;
        }
        Ok(reader)
    }

    /// Bring what changed in the folder since the last copy into the task's copy.
    /// Conflicts change nothing.
    fn sync(&self) -> Result<()> {
        let next = self.env.dir.join("next");
        remove_tree(&next)?;
        copy::copy_project(&self.folder().path, &next)?;
        let synced = self.git(SYNC, &[], true, Stdio::piped());
        remove_tree(&next)?;
        let synced = synced?;
        if synced.is_empty() {
            eprintln!("Nothing changed in your folder since it was last copied.");
        }
        for line in synced.lines() {
            eprintln!("copied {}", ui::clean(line.trim()));
        }
        Ok(())
    }

    /// Run a fixed Git script in a container of its own. Git there, not here, reads what
    /// the task wrote; the history it compares with is never mounted in the task.
    fn git(&self, script: &str, args: &[&str], sync: bool, stdout: Stdio) -> Result<String> {
        let dir = |name: &str| self.env.dir.join(name);
        let copy = self.env.copy_dir(self.folder());
        let mut mounts = vec![(dir("base"), "/base", false), (copy, "/work", !sync)];
        if sync {
            mounts.push((dir("next"), "/next", true));
        }
        self.once(&mounts, &format!("{GIT}{script}"), args, stdout)
            .map_err(|why| Error::new(format!("comparing the task's files failed: {why}")))
    }

    /// Run a fixed script in an offline container without the task's home.
    fn once(
        &self,
        mounts: &[(PathBuf, &str, bool)],
        script: &str,
        args: &[&str],
        stdout: Stdio,
    ) -> Result<String> {
        let guest = self.guest();
        let mut command = guest.engine.command();
        command.args(["run", "--rm", "--network=none", "--entrypoint=sh"]);
        command.args(guest.confined()?);
        for (source, target, readonly) in mounts {
            command.args(bind(guest.engine, source, target, *readonly)?);
        }
        command.args([&guest.image()?, "-c", script, "sh"]);
        output(command.args(args).stdout(stdout))
    }

    fn remove(&self) -> Result<()> {
        let guest = self.guest();
        // Nothing in it is worth a graceful stop.
        let _ = self.engine(&["kill", &guest.container()]);
        guest.remove_container()?;
        guest.remove_volume()?;
        remove_tree(&self.env.dir)
    }
}

/// Run a command without input. Its output explains a failure.
fn output(command: &mut Command) -> Result<String> {
    let out = command.stdin(Stdio::null()).output()?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    if out.status.success() {
        return Ok(text);
    }
    let mut why = format!("{text}{}", String::from_utf8_lossy(&out.stderr));
    why.truncate(why.floor_char_boundary(2000));
    let why: Vec<String> = why.lines().map(ui::clean).collect();
    Err(Error::new(why.join("\n")))
}

/// Shared by the scripts below. `snap DIR INDEX` prints a commit of DIR.
/// Git ignores a `.git` at the root of DIR, so the task's own repository
/// configuration is never read; ignored files stay out unless already tracked.
const GIT: &str = r#"set -eu
export GIT_DIR=/base GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 GIT_LITERAL_PATHSPECS=1
export GIT_AUTHOR_NAME=dungeon GIT_AUTHOR_EMAIL=dungeon GIT_COMMITTER_NAME=dungeon GIT_COMMITTER_EMAIL=dungeon
snap() {
    export GIT_WORK_TREE="$1" GIT_INDEX_FILE="$2"
    cd "$1"
    # Unreadable files and repositories without a commit must not hide the rest.
    git add --all --ignore-errors 2>/tmp/errors || true
    git commit-tree -m snapshot "$(git write-tree)"
}
# Files your repository tracks in spite of its ignore rules.
tracked() {
    export GIT_WORK_TREE="$1" GIT_INDEX_FILE="$2"
    cd "$1"
    env -u GIT_DIR -u GIT_WORK_TREE -u GIT_INDEX_FILE \
        git -c core.fsmonitor=false ls-files -z --cached --ignored --exclude-standard 2>/dev/null |
        xargs -0 -r sh -c 'for f do [ ! -f "$f" ] || git add --force -- "$f"; done' sh
}
"#;
const BASELINE: &str = r#"git init --quiet --bare /base
git config diff.ignoreSubmodules all
git config advice.addEmbeddedRepo false
tracked /work /base/host.index
host=$(snap /work /base/host.index)
cp /base/host.index /base/work.index
git update-ref refs/host "$host""#;
/// Guest-written attributes could hide a change as binary, so use the host's.
/// The summary also names what the comparison leaves out.
const DIFF: &str = r#"work=$(snap /work /base/work.index)
GIT_ATTR_SOURCE=refs/host git diff --no-color --no-ext-diff "$@" refs/host "$work"
[ "$1" != --binary ] || exit 0
sed -n 's/^error: open("\(.*\)"): /not compared: \1: /p' /tmp/errors | head -n 20
cd /work
find . -mindepth 2 -name .git -prune 2>/dev/null | head -n 20 |
    sed 's|^\./\(.*\)/\.git$|not compared: \1 (a Git repository of its own)|'"#;
const SYNC: &str = r#"tracked /next /base/host.index
host=$(snap /next /base/host.index)
work=$(snap /work /base/work.index)
if ! tree=$(git merge-tree --write-tree --name-only --no-messages --merge-base=refs/host "$work" "$host"); then
    echo "You and the task changed the same lines, so nothing was copied or run. Conflicts:"
    printf '%s\n' "$tree" | tail -n +2
    exit 1
fi
git diff --stat=100 "$work" "$tree"
cd /work
export GIT_WORK_TREE=/work GIT_INDEX_FILE=/base/work.index
git read-tree -m -u "$work" "$tree"
git update-ref refs/host "$host""#;

/// `status|exit code|started|finished`. An unset finish time means the engine
/// never saw the command end, so its exit code says nothing.
fn parse_round(text: &str) -> Round {
    let mut parts = text.split('|');
    let status = parts.next().unwrap_or_default();
    let code = parts.next().and_then(|c| c.parse().ok());
    let mut time = || parts.next().and_then(epoch);
    match (status, code, time(), time()) {
        ("running" | "paused" | "stopping" | "removing", ..) => Round::Running,
        (_, Some(code), Some(started), Some(finished)) if finished >= started && started > 0 => {
            Round::Exited {
                code,
                seconds: (finished - started) as u64,
            }
        }
        _ => Round::Lost,
    }
}

/// Seconds since 1970 for the RFC 3339 times both engines print as JSON.
fn epoch(text: &str) -> Option<i64> {
    let text = text.trim_matches('"');
    let number = |range: std::ops::Range<usize>| text.get(range)?.parse::<i64>().ok();
    let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
    let clock = number(11..13)? * 3600 + number(14..16)? * 60 + number(17..19)?;
    let offset = match text.get(19..)?.find(['+', '-']).map(|i| i + 19) {
        Some(at) => {
            let seconds = number(at + 1..at + 3)? * 3600 + number(at + 4..at + 6)? * 60;
            if text[at..].starts_with('-') {
                -seconds
            } else {
                seconds
            }
        }
        None => 0,
    };
    // Days in the proleptic Gregorian calendar, with years starting in March.
    let (y, m) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let days = 365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + day - 1 - 719_468;
    Some(days * 86400 + clock - offset)
}

fn clock(seconds: u64) -> String {
    match seconds {
        0..60 => format!("{seconds}s"),
        60..3600 => format!("{}m {}s", seconds / 60, seconds % 60),
        _ => format!("{}h {}m", seconds / 3600, seconds / 60 % 60),
    }
}

/// Delete a directory, first making directories the task left read-only
/// writable. Symlinks are removed, not followed.
fn remove_tree(dir: &Path) -> Result<()> {
    fn unlock(dir: &Path) -> std::io::Result<()> {
        fs::set_permissions(dir, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                unlock(&entry.path())?;
            }
        }
        Ok(())
    }
    if !dir.exists() {
        return Ok(());
    }
    if fs::remove_dir_all(dir).is_err() {
        unlock(dir)?;
        fs::remove_dir_all(dir)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_times_are_read_with_offsets_and_leap_days() {
        assert_eq!(epoch("\"1970-01-01T00:00:00Z\""), Some(0));
        assert_eq!(epoch("\"2024-02-29T12:00:00.5Z\""), Some(1_709_208_000));
        assert_eq!(
            epoch("\"2026-12-25T15:30:00.123456789-07:00\""),
            epoch("\"2026-12-25T22:30:00Z\"")
        );
        assert_eq!(epoch("\"\""), None);
        assert_eq!(epoch("null"), None);
    }

    #[test]
    fn an_exit_code_counts_only_when_the_engine_saw_the_end() {
        let at = |s: u32| format!("\"2026-12-25T22:30:{s:02}Z\"");
        let state = |status: &str, code: i32, finished: &str| {
            parse_round(&format!("{status}|{code}|{}|{finished}", at(10)))
        };
        let zero = "\"0001-01-01T00:00:00Z\"";
        assert_eq!(state("running", 0, zero), Round::Running);
        assert_eq!(
            state("exited", 3, &at(12)),
            Round::Exited {
                code: 3,
                seconds: 2
            }
        );
        // After a reboot Podman reports exit code 0 for a container that was running.
        assert_eq!(state("created", 0, zero), Round::Lost);
        assert_eq!(state("exited", 0, zero), Round::Lost);
        assert_eq!(state("exited", 0, &at(9)), Round::Lost);
        assert_eq!(
            parse_round(&format!("created|0|{zero}|{zero}")),
            Round::Lost
        );
        assert_eq!(parse_round("exited"), Round::Lost);
    }

    #[test]
    fn a_request_can_only_narrow_the_limits() {
        let ask = |minutes| TaskAsk {
            offline: false,
            minutes,
        };
        assert_eq!(minutes(30, &ask(Some(30))).unwrap(), Some(30));
        assert_eq!(minutes(30, &ask(None)).unwrap(), None);
        assert!(minutes(30, &ask(Some(31))).is_err());
    }

    #[test]
    fn only_generated_ids_name_a_task() {
        for id in [
            "", "../envs", "default", "ABCDEF", "12345", "1234567", "12345/",
        ] {
            assert!(!valid_id(id), "{id}");
        }
        assert!(valid_id("0a1b2c"));
    }
}
