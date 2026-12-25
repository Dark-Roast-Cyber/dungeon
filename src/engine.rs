//! The single container-engine command boundary. Every Podman/Docker invocation
//! goes through `Engine::command`, which clears the inherited environment.

use crate::env::{Env, GUEST_HOME, Mode};
use crate::{Error, Result, ui};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{IsTerminal, Read, Write};
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

pub(crate) const LABEL_ENV: &str = "dev.dungeon.env";
pub(crate) const LABEL_SPEC: &str = "dev.dungeon.spec";
const GUEST_SSH_PORT: u16 = 2222;
const CONTAINERFILE: &str = include_str!("../image/Containerfile");
/// Appended for `background` dungeons only, so a default build stays unchanged.
const CONTAINERFILE_BACKGROUND: &str = include_str!("../image/Containerfile.background");
const SSHD_CONFIG: &str = include_str!("../image/sshd_config");
const ENTRYPOINT: &str = include_str!("../image/entrypoint");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Engine {
    Podman,
    Docker,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum EngineChoice {
    Auto,
    Podman,
    Docker,
}

/// Environment variables an engine client may inherit. Engine host/context
/// overrides such as DOCKER_HOST and CONTAINER_HOST are deliberately dropped.
const ENGINE_ENV: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "LANG",
    "LC_ALL",
    "TERM",
    "COLORTERM",
    "TMPDIR",
    "XDG_RUNTIME_DIR",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "DBUS_SESSION_BUS_ADDRESS",
];

impl Engine {
    pub(crate) fn program(self) -> &'static str {
        match self {
            Engine::Podman => "podman",
            Engine::Docker => "docker",
        }
    }

    pub(crate) fn command(self) -> Command {
        let mut command = Command::new(self.program());
        command.env_clear();
        for key in ENGINE_ENV {
            if let Some(value) = std::env::var_os(key) {
                command.env(key, value);
            }
        }
        if self == Engine::Docker {
            // Local daemon only: ignore remote contexts selected in client config.
            command.args(["--context", "default"]);
        }
        command
    }

    fn usable(self) -> bool {
        let mut command = self.command();
        match self {
            Engine::Podman => command.args(["info", "--format", "{{.Store.GraphRoot}}"]),
            Engine::Docker => command.args(["version", "--format", "{{.Server.Version}}"]),
        };
        matches!(capture(command, None, 20), Ok((status, _)) if status.success())
    }

    /// Resolve an explicit engine or the first usable one (Podman, then Docker).
    pub(crate) fn select(choice: EngineChoice) -> Result<Engine> {
        let candidates: &[Engine] = match choice {
            EngineChoice::Auto => &[Engine::Podman, Engine::Docker],
            EngineChoice::Podman => &[Engine::Podman],
            EngineChoice::Docker => &[Engine::Docker],
        };
        candidates
            .iter()
            .copied()
            .find(|engine| engine.usable())
            .ok_or_else(|| {
                Error::new(match choice {
                    EngineChoice::Auto => "no usable engine: install rootless Podman (preferred) or Docker and check `podman info` / `docker version`".to_string(),
                    _ => format!("{} is not usable; check `{} info`", candidates[0].program(), candidates[0].program()),
                })
            })
    }
}

/// Run a command with a deadline, returning its status and bounded stdout.
pub(crate) fn capture(
    mut command: Command,
    stdin: Option<&[u8]>,
    seconds: u64,
) -> Result<(ExitStatus, String)> {
    command
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = command.spawn()?;
    if let Some(bytes) = stdin {
        let mut pipe = child.stdin.take().expect("piped stdin");
        pipe.write_all(bytes)?;
    }
    let mut stdout = child.stdout.take().expect("piped stdout");
    let reader = std::thread::spawn(move || {
        let mut buffer = Vec::new();
        let _ = (&mut stdout).take(1 << 20).read_to_end(&mut buffer);
        buffer
    });
    let deadline = Instant::now() + Duration::from_secs(seconds);
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Error::new("engine command timed out"));
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let bytes = reader.join().unwrap_or_default();
    Ok((status, String::from_utf8_lossy(&bytes).into_owned()))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum State {
    Absent,
    Running,
    Stopped,
    Other(String),
}

pub(crate) struct Guest<'a> {
    pub(crate) env: &'a Env,
    pub(crate) engine: Engine,
}

impl<'a> Guest<'a> {
    pub(crate) fn new(env: &'a Env) -> Self {
        Self {
            env,
            engine: env.config.engine,
        }
    }

    pub(crate) fn container(&self) -> String {
        format!("dungeon-{}", self.env.name)
    }

    pub(crate) fn volume(&self) -> String {
        format!("dungeon-{}-home", self.env.name)
    }

    pub(crate) fn image(&self) -> Result<String> {
        match &self.env.config.image {
            Some(image) => Ok(image.clone()),
            None => {
                let (uid, gid) = host_ids()?;
                let tmux = if self.env.config.background {
                    "-tmux"
                } else {
                    ""
                };
                Ok(format!(
                    "localhost/dungeon-guest:{}-u{uid}-g{gid}{tmux}",
                    env!("CARGO_PKG_VERSION")
                ))
            }
        }
    }

    fn run(&self, args: &[&str], seconds: u64) -> Result<(ExitStatus, String)> {
        let mut command = self.engine.command();
        command.args(args);
        capture(command, None, seconds)
    }

    fn checked(&self, args: &[&str], seconds: u64, what: &str) -> Result<String> {
        let (status, out) = self.run(args, seconds)?;
        if status.success() {
            Ok(out)
        } else {
            Err(Error::new(format!(
                "{} failed to {what} ({status}); run `{} {}` for details",
                self.engine.program(),
                self.engine.program(),
                args.join(" ")
            )))
        }
    }

    fn failed(&self, action: &str, status: ExitStatus) -> Error {
        Error::new(format!(
            "{} {action} failed ({status})",
            self.engine.program()
        ))
    }

    /// The container state, refusing a same-named container Dungeon does not own.
    pub(crate) fn state(&self) -> Result<(State, String)> {
        let name = self.container();
        let format = format!(
            "{{{{.State.Status}}}}|{{{{index .Config.Labels \"{LABEL_ENV}\"}}}}|{{{{index .Config.Labels \"{LABEL_SPEC}\"}}}}"
        );
        let (status, out) = self.run(&["container", "inspect", "--format", &format, &name], 30)?;
        if !status.success() {
            return Ok((State::Absent, String::new()));
        }
        let mut parts = out.trim().splitn(3, '|');
        let (state, owner, spec) = (
            parts.next().unwrap_or_default(),
            parts.next().unwrap_or_default(),
            parts.next().unwrap_or_default(),
        );
        if owner != self.env.name {
            return Err(Error::new(format!(
                "container {name} exists but is not owned by Dungeon environment {:?}; it was left untouched",
                self.env.name
            )));
        }
        let state = match state {
            "running" => State::Running,
            "created" | "exited" | "stopped" | "configured" => State::Stopped,
            other => State::Other(
                other
                    .chars()
                    .filter(|c| c.is_ascii_alphanumeric())
                    .take(32)
                    .collect(),
            ),
        };
        Ok((state, spec.to_string()))
    }

    pub(crate) fn image_present(&self) -> Result<bool> {
        Ok(self
            .run(&["image", "inspect", &self.image()?], 30)?
            .0
            .success())
    }

    pub(crate) fn volume_present(&self) -> Result<bool> {
        let format = format!("{{{{index .Labels \"{LABEL_ENV}\"}}}}");
        let (status, owner) = self.run(
            &["volume", "inspect", "--format", &format, &self.volume()],
            30,
        )?;
        if !status.success() {
            return Ok(false);
        }
        if owner.trim() != self.env.name {
            return Err(Error::new(format!(
                "volume {} exists but is not owned by Dungeon environment {:?}; it was left untouched",
                self.volume(),
                self.env.name
            )));
        }
        Ok(true)
    }

    fn recipe(&self) -> String {
        let mut recipe = CONTAINERFILE.to_string();
        if self.env.config.background {
            recipe.push_str(CONTAINERFILE_BACKGROUND);
        }
        recipe
    }

    /// Build the embedded recipe. `fresh` pulls the base and ignores cached layers.
    pub(crate) fn build_image(&self, fresh: bool) -> Result<()> {
        if self.env.config.image.is_some() {
            // Inherited stdio: the engine draws its own pull progress and may
            // need the terminal to resolve a short image name.
            ui::section("Image pull");
            let status = self
                .engine
                .command()
                .args(["pull", &self.image()?])
                .status()?;
            return if status.success() {
                Ok(())
            } else {
                Err(self.failed("pull", status))
            };
        }
        let (uid, gid) = host_ids()?;
        let context = tempfile::tempdir()?;
        std::fs::write(context.path().join("Containerfile"), self.recipe())?;
        std::fs::write(context.path().join("sshd_config"), SSHD_CONFIG)?;
        std::fs::write(context.path().join("entrypoint"), ENTRYPOINT)?;
        let dir = context
            .path()
            .to_str()
            .ok_or_else(|| Error::new("temporary build directory is not UTF-8"))?
            .to_string();
        let mut args = vec![
            "build".to_string(),
            "--tag".into(),
            self.image()?,
            "--build-arg".into(),
            format!("DUNGEON_UID={uid}"),
            "--build-arg".into(),
            format!("DUNGEON_GID={gid}"),
            "--label".into(),
            format!("{LABEL_ENV}=image"),
        ];
        if fresh {
            args.extend(["--pull".into(), "--no-cache".into()]);
        }
        args.extend(["--file".into(), format!("{dir}/Containerfile"), dir]);
        ui::section("Image build");
        let status = ui::run(
            self.engine.command().args(&args),
            ui::Task {
                running: "Building guest image",
                done: "Built guest image",
                failed: "Guest image build failed",
                output: "Build output:",
                build_steps: true,
            },
        )?;
        if status.success() {
            Ok(())
        } else {
            Err(self.failed("build", status))
        }
    }

    /// The complete `create` arguments. Their digest is stored as a label so a
    /// changed project, import or image is detected instead of silently ignored.
    pub(crate) fn create_args(&self) -> Result<Vec<String>> {
        let (uid, gid) = host_ids()?;
        let env = self.env;
        let mut args = vec![
            "--name".to_string(),
            self.container(),
            "--hostname".into(),
            format!("dungeon-{}", env.name),
            "--label".into(),
            format!("{LABEL_ENV}={}", env.name),
            "--user".into(),
            format!("{uid}:{gid}"),
        ];
        if self.engine == Engine::Podman {
            args.push("--userns=keep-id".into());
        }
        args.extend([
            "--init".into(),
            "--cap-drop=ALL".into(),
            "--security-opt".into(),
            "no-new-privileges".into(),
            "--security-opt".into(),
            "label=disable".into(),
            "--publish".into(),
            format!("127.0.0.1:{}:{GUEST_SSH_PORT}", env.config.ssh_port),
            "--mount".into(),
            format!("type=volume,src={},dst={GUEST_HOME}", self.volume()),
        ]);
        if let Some(limit) = env.config.pids_limit {
            args.push(format!("--pids-limit={limit}"));
        }
        for project in &env.config.projects {
            let source = env.mount_source(project);
            if project.mode == Mode::Copy && !source.is_dir() {
                return Err(Error::new(format!(
                    "the copy for project {} is missing at {}; it is never recopied. Run `dungeon project remove {} --delete-copy`",
                    project.name,
                    source.display(),
                    project.name
                )));
            }
            let readonly = if project.mode == Mode::Readonly {
                ",readonly"
            } else {
                ""
            };
            args.extend([
                "--mount".into(),
                format!(
                    "type=bind,src={},dst={}{readonly}",
                    path_text(&source)?,
                    Env::guest_path(project)
                ),
            ]);
            if project.mode == Mode::Live && env.config.git_guard {
                args.extend(git_guard(&source, &Env::guest_path(project))?);
            }
        }
        let snapshot = crate::import::snapshot_dir(env);
        for entry in &env.config.opencode_import {
            let source = snapshot.join(entry);
            if !source.exists() {
                return Err(Error::new(format!(
                    "approved OpenCode snapshot entry {entry} is missing; rerun `dungeon import opencode`"
                )));
            }
            args.extend([
                "--mount".into(),
                format!(
                    "type=bind,src={},dst={GUEST_HOME}/.config/opencode/{entry},readonly",
                    path_text(&source)?
                ),
            ]);
        }
        args.push(self.image()?);
        Ok(args)
    }

    pub(crate) fn spec(&self) -> Result<String> {
        let mut hash = Sha256::new();
        for arg in self.create_args()? {
            hash.update(arg.as_bytes());
            hash.update([0]);
        }
        Ok(data_encoding::HEXLOWER.encode(&hash.finalize())[..16].to_string())
    }

    /// Build/pull, create and start as needed. Returns once sshd is reachable through the engine.
    pub(crate) fn up(&self) -> Result<()> {
        for project in &self.env.config.projects {
            let path = self.env.mount_source(project);
            if path.is_symlink() || (path.exists() && path.canonicalize()? != path) {
                return Err(Error::new(format!(
                    "mount path changed: {}",
                    path.display()
                )));
            }
        }
        let (state, spec) = self.state()?;
        let wanted = self.spec()?;
        if state != State::Absent && spec != wanted {
            return Err(Error::new(format!(
                "environment configuration changed since {} was created; run {} (the home volume, logins and harnesses are kept)",
                self.container(),
                crate::cli::hint(&self.env.name, "recreate")
            )));
        }
        if state == State::Absent {
            if !self.image_present()? {
                self.build_image(false)?;
            }
            if !self.volume_present()? {
                self.checked(
                    &[
                        "volume",
                        "create",
                        "--label",
                        &format!("{LABEL_ENV}={}", self.env.name),
                        &self.volume(),
                    ],
                    60,
                    "create the home volume",
                )?;
            }
            let mut args = vec![
                "create".to_string(),
                "--label".into(),
                format!("{LABEL_SPEC}={wanted}"),
            ];
            args.extend(self.create_args()?);
            let refs: Vec<&str> = args.iter().map(String::as_str).collect();
            self.checked(&refs, 120, "create the container")?;
        }
        if !matches!(self.state()?.0, State::Running) {
            self.checked(&["start", &self.container()], 120, "start the container")?;
        }
        crate::ssh::install_access(self)
    }

    pub(crate) fn down(&self) -> Result<bool> {
        match self.state()?.0 {
            State::Absent => Ok(false),
            State::Running => {
                self.checked(
                    &["stop", "--time", "10", &self.container()],
                    60,
                    "stop the container",
                )?;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    pub(crate) fn remove_container(&self) -> Result<bool> {
        if self.state()?.0 == State::Absent {
            return Ok(false);
        }
        self.down()?;
        self.checked(&["rm", &self.container()], 60, "remove the container")?;
        Ok(true)
    }

    pub(crate) fn remove_volume(&self) -> Result<bool> {
        if !self.volume_present()? {
            return Ok(false);
        }
        self.checked(
            &["volume", "rm", &self.volume()],
            60,
            "remove the home volume",
        )?;
        Ok(true)
    }

    fn require_running(&self) -> Result<()> {
        match self.state()?.0 {
            State::Running => Ok(()),
            _ => Err(Error::new(format!(
                "environment {:?} is not running; run {}",
                self.env.name,
                crate::cli::hint(&self.env.name, "up")
            ))),
        }
    }

    /// Interactive guest command with inherited stdio; returns its exit code.
    pub(crate) fn exec(&self, argv: &[String], workdir: &str, extra_env: &[&str]) -> Result<i32> {
        Ok(exit_code(
            self.spawn_exec(argv, workdir, extra_env)?.wait()?,
        ))
    }

    pub(crate) fn spawn_exec(
        &self,
        argv: &[String],
        workdir: &str,
        extra_env: &[&str],
    ) -> Result<std::process::Child> {
        self.require_running()?;
        let mut command = self.engine.command();
        command.arg("exec").arg("--interactive");
        if std::io::stdin().is_terminal() && std::io::stdout().is_terminal() {
            command.arg("--tty");
            command.args(["--env", "TERM", "--env", "COLORTERM"]);
        }
        for key in extra_env {
            command.args(["--env", key]);
        }
        command.args(["--workdir", workdir, &self.container()]);
        command.args(argv);
        Ok(command.spawn()?)
    }

    /// A non-interactive guest command (no TTY or stdin) for the caller to run.
    pub(crate) fn exec_command(&self, argv: &[String], workdir: &str) -> Result<Command> {
        self.require_running()?;
        let mut command = self.engine.command();
        command.args(["exec", "--workdir", workdir, &self.container()]);
        command.args(argv);
        Ok(command)
    }

    /// A fixed guest script with bounded output. Arguments are passed as `$1..`.
    pub(crate) fn script(
        &self,
        script: &str,
        args: &[&str],
        stdin: Option<&[u8]>,
        seconds: u64,
    ) -> Result<(ExitStatus, String)> {
        let mut command = self.engine.command();
        command.arg("exec");
        if stdin.is_some() {
            command.arg("--interactive");
        }
        command.args([&self.container(), "sh", "-c", script, "sh"]);
        command.args(args);
        capture(command, stdin, seconds)
    }

    /// Start a detached guest process with selected variables from Dungeon's environment.
    #[cfg(unix)]
    pub(crate) fn spawn_detached(
        &self,
        script: &str,
        args: &[&str],
        env: &[(&str, &str)],
        workdir: &str,
    ) -> Result<()> {
        let mut command = self.engine.command();
        command.args(["exec", "--detach", "--workdir", workdir]);
        for (key, value) in env {
            command.args(["--env", key]);
            command.env(key, value);
        }
        command.args([&self.container(), "sh", "-c", script, "sh"]);
        command.args(args);
        let (status, _) = capture(command, None, 60)?;
        if status.success() {
            Ok(())
        } else {
            Err(Error::new("could not start the guest process"))
        }
    }
}

pub(crate) fn exit_code(status: ExitStatus) -> i32 {
    if let Some(code) = status.code() {
        return code;
    }
    #[cfg(unix)]
    if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&status) {
        return 128 + signal;
    }
    1
}

/// Extra mounts that stop a live project's guest from planting code that host
/// Git runs: `.git/config` (for example `core.fsmonitor`, `core.hooksPath`)
/// and `.git/hooks` are mounted read-only. `.git` itself becomes a mount point
/// so the guest cannot rename it away and put a new one in its place. A `.git`
/// file (worktree or submodule checkout) is mounted read-only so it cannot be
/// pointed at a guest-written directory. The checks refuse symlinks, which
/// would otherwise mount their host targets. `.git/hooks` is created empty when
/// missing, as `git init` would, so the guest cannot add one.
fn git_guard(project: &std::path::Path, dst: &str) -> Result<Vec<String>> {
    use std::fs;
    let git = project.join(".git");
    let Ok(meta) = fs::symlink_metadata(&git) else {
        return Ok(Vec::new());
    };
    let mount = |src: &std::path::Path, dst: String, readonly: bool| -> Result<[String; 2]> {
        let suffix = if readonly { ",readonly" } else { "" };
        Ok([
            "--mount".into(),
            format!("type=bind,src={},dst={dst}{suffix}", path_text(src)?),
        ])
    };
    let refuse = |what: &std::path::Path, why: &str| {
        Error::new(format!(
            "refusing to mount {}: {why}. Live projects keep Git configuration and hooks read-only in the guest",
            what.display()
        ))
    };
    if meta.file_type().is_symlink() {
        return Err(refuse(&git, "it is a symlink"));
    }
    if meta.is_file() {
        return Ok(mount(&git, format!("{dst}/.git"), true)?.to_vec());
    }
    if !meta.is_dir() {
        return Err(refuse(&git, "it is not a file or directory"));
    }
    let mut args = mount(&git, format!("{dst}/.git"), false)?.to_vec();
    let config = git.join("config");
    match fs::symlink_metadata(&config) {
        Ok(m) if m.is_file() => args.extend(mount(&config, format!("{dst}/.git/config"), true)?),
        Ok(_) => return Err(refuse(&config, "it is not a regular file")),
        Err(_) => return Err(refuse(&config, "the repository has no config file")),
    }
    let worktree = git.join("config.worktree");
    if let Ok(m) = fs::symlink_metadata(&worktree) {
        if !m.is_file() {
            return Err(refuse(&worktree, "it is not a regular file"));
        }
        args.extend(mount(
            &worktree,
            format!("{dst}/.git/config.worktree"),
            true,
        )?);
    }
    let hooks = git.join("hooks");
    match fs::symlink_metadata(&hooks) {
        Ok(m) if m.is_dir() => {}
        Ok(_) => return Err(refuse(&hooks, "it is not a directory")),
        Err(_) => fs::create_dir(&hooks)
            .map_err(|e| Error::new(format!("create {}: {e}", hooks.display())))?,
    }
    args.extend(mount(&hooks, format!("{dst}/.git/hooks"), true)?);
    Ok(args)
}

fn path_text(path: &std::path::Path) -> Result<&str> {
    path.to_str()
        .filter(|t| crate::env::safe_path_text(t))
        .ok_or_else(|| Error::new(format!("{} cannot be mounted safely", path.display())))
}

#[cfg(unix)]
pub(crate) fn host_ids() -> Result<(u32, u32)> {
    // SAFETY: getuid/getgid have no preconditions and cannot fail.
    let (uid, gid) = unsafe { (libc::getuid(), libc::getgid()) };
    if uid == 0 {
        return Err(Error::new(
            "run Dungeon as your normal user; root-owned guests are not supported",
        ));
    }
    Ok((uid, gid))
}

#[cfg(not(unix))]
pub(crate) fn host_ids() -> Result<(u32, u32)> {
    Err(Error::new(
        "Dungeon guests are supported on Linux hosts only",
    ))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::env::{Config, Project, SCHEMA};

    fn env(engine: Engine) -> Env {
        Env {
            name: "demo".into(),
            dir: std::path::PathBuf::from("/nonexistent/demo"),
            config: Config {
                schema: SCHEMA,
                engine,
                image: None,
                ssh_port: 42022,
                pids_limit: None,
                git_guard: false,
                background: false,
                projects: vec![Project {
                    path: "/src/app".into(),
                    name: "app".into(),
                    mode: Mode::Live,
                }],
                opencode_import: vec![],
                opencode_config: None,
                harnesses: vec![],
                auth_setup: vec![],
            },
        }
    }

    #[test]
    fn create_args_publish_only_loopback_and_mount_only_home_and_projects() {
        let e = env(Engine::Podman);
        let args = Guest::new(&e).create_args().unwrap();
        let joined = args.join(" ");
        assert!(joined.contains("--publish 127.0.0.1:42022:2222"));
        assert!(joined.contains("--userns=keep-id"));
        assert!(joined.contains("--cap-drop=ALL"));
        assert!(joined.contains("type=volume,src=dungeon-demo-home,dst=/home/dungeon"));
        assert!(joined.contains("type=bind,src=/src/app,dst=/workspace/app"));
        assert_eq!(args.iter().filter(|a| a.starts_with("type=")).count(), 2);
        assert!(!joined.contains(".sock"));
        assert!(!joined.contains("--privileged"));
        assert!(!joined.contains("0.0.0.0"));
        let docker = env(Engine::Docker);
        assert!(
            !Guest::new(&docker)
                .create_args()
                .unwrap()
                .join(" ")
                .contains("keep-id")
        );
    }

    #[test]
    fn spec_changes_with_projects() {
        let mut e = env(Engine::Podman);
        let before = Guest::new(&e).spec().unwrap();
        e.config.projects.push(Project {
            path: "/src/lib".into(),
            name: "lib".into(),
            mode: Mode::Live,
        });
        let live = Guest::new(&e).spec().unwrap();
        assert_ne!(before, live);
        e.config.projects[1].mode = Mode::Readonly;
        let args = Guest::new(&e).create_args().unwrap();
        assert!(args.contains(&"type=bind,src=/src/lib,dst=/workspace/lib,readonly".to_string()));
        assert_ne!(live, Guest::new(&e).spec().unwrap());
        e.config.projects[1].mode = Mode::Copy;
        let missing = Guest::new(&e).create_args().unwrap_err().to_string();
        assert!(missing.contains("never recopied"), "{missing}");
    }

    #[test]
    fn process_limit_is_opt_in_and_part_of_the_spec() {
        let mut e = env(Engine::Docker);
        let unset = Guest::new(&e).spec().unwrap();
        let args = Guest::new(&e).create_args().unwrap();
        assert!(!args.iter().any(|a| a.starts_with("--pids-limit")));
        e.config.pids_limit = Some(2048);
        assert!(
            Guest::new(&e)
                .create_args()
                .unwrap()
                .contains(&"--pids-limit=2048".to_string())
        );
        assert_ne!(unset, Guest::new(&e).spec().unwrap());
    }

    #[test]
    fn background_adds_tmux_only_to_its_own_image_tag() {
        let mut e = env(Engine::Podman);
        let guest = Guest::new(&e);
        assert_eq!(guest.recipe(), CONTAINERFILE);
        assert!(!CONTAINERFILE.contains("tmux"));
        let (image, spec) = (guest.image().unwrap(), guest.spec().unwrap());
        e.config.background = true;
        let guest = Guest::new(&e);
        assert_eq!(guest.image().unwrap(), format!("{image}-tmux"));
        assert_ne!(guest.spec().unwrap(), spec, "applied only by recreate");
        let recipe = guest.recipe();
        assert!(recipe.starts_with(CONTAINERFILE) && recipe.trim_end().ends_with("USER dungeon"));
        e.config.image = Some("localhost/mine:1".into());
        assert_eq!(Guest::new(&e).image().unwrap(), "localhost/mine:1");
    }

    fn live(path: &std::path::Path) -> Env {
        let mut e = env(Engine::Podman);
        e.config.projects[0].path = path.to_path_buf();
        e.config.git_guard = true;
        e
    }

    fn mounts(e: &Env) -> Vec<String> {
        Guest::new(e)
            .create_args()
            .unwrap()
            .into_iter()
            .filter(|a| a.starts_with("type=bind"))
            .collect()
    }

    #[test]
    fn live_git_config_and_hooks_are_read_only() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let src = root.display().to_string();
        // Not a repository: only the project itself is mounted.
        assert_eq!(mounts(&live(&root)).len(), 1);
        std::fs::create_dir(root.join(".git")).unwrap();
        std::fs::write(root.join(".git/config"), "[core]\n").unwrap();
        // The guard is opt-in: without it a repository is one plain mount.
        let mut off = live(&root);
        off.config.git_guard = false;
        assert_eq!(mounts(&off).len(), 1);
        assert!(
            !root.join(".git/hooks").exists(),
            "nothing created without the guard"
        );
        let e = live(&root);
        let before = Guest::new(&e).spec().unwrap();
        assert!(
            root.join(".git/hooks").is_dir(),
            "missing hooks are created"
        );
        assert_eq!(
            mounts(&e),
            vec![
                format!("type=bind,src={src},dst=/workspace/app"),
                format!("type=bind,src={src}/.git,dst=/workspace/app/.git"),
                format!("type=bind,src={src}/.git/config,dst=/workspace/app/.git/config,readonly"),
                format!("type=bind,src={src}/.git/hooks,dst=/workspace/app/.git/hooks,readonly"),
            ]
        );
        std::fs::write(root.join(".git/config.worktree"), "").unwrap();
        assert!(mounts(&e).contains(&format!(
            "type=bind,src={src}/.git/config.worktree,dst=/workspace/app/.git/config.worktree,readonly"
        )));
        assert_ne!(before, Guest::new(&e).spec().unwrap());
        // Read-only and copied projects need no guard.
        let mut ro = live(&root);
        ro.config.projects[0].mode = Mode::Readonly;
        assert_eq!(mounts(&ro).len(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn live_git_guard_refuses_symlinks_and_missing_config() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::create_dir(root.join(".git")).unwrap();
        let err = |e: &Env| Guest::new(e).create_args().unwrap_err().to_string();
        assert!(err(&live(&root)).contains("no config file"));
        std::os::unix::fs::symlink("/etc/hostname", root.join(".git/config")).unwrap();
        assert!(err(&live(&root)).contains("not a regular file"));
        std::fs::remove_file(root.join(".git/config")).unwrap();
        std::fs::write(root.join(".git/config"), "").unwrap();
        std::os::unix::fs::symlink("/tmp", root.join(".git/hooks")).unwrap();
        assert!(err(&live(&root)).contains("not a directory"));
        std::fs::remove_dir_all(root.join(".git")).unwrap();
        std::os::unix::fs::symlink("/tmp", root.join(".git")).unwrap();
        assert!(err(&live(&root)).contains("symlink"));
        // A gitfile (worktree checkout) is mounted read-only as a whole.
        std::fs::remove_file(root.join(".git")).unwrap();
        std::fs::write(root.join(".git"), "gitdir: /elsewhere\n").unwrap();
        let src = root.display().to_string();
        assert!(mounts(&live(&root)).contains(&format!(
            "type=bind,src={src}/.git,dst=/workspace/app/.git,readonly"
        )));
    }

    #[test]
    fn recipe_runs_unprivileged_key_only_sshd() {
        assert!(CONTAINERFILE.contains("USER dungeon"));
        for line in [
            "PasswordAuthentication no",
            "KbdInteractiveAuthentication no",
            "PermitRootLogin no",
            "AllowAgentForwarding no",
            "AllowTcpForwarding local",
            "GatewayPorts no",
            "X11Forwarding no",
        ] {
            assert!(SSHD_CONFIG.lines().any(|l| l == line), "{line}");
        }
    }
}
