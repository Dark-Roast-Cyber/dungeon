//! The single container-engine command boundary. Every Podman/Docker invocation
//! goes through `Engine::command`, which clears the inherited environment.

use crate::env::{Env, Harness, Mode};
use crate::network::{self, Range};
use crate::paths::guest_home;
use crate::{Error, Result, ui};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

pub(crate) const LABEL_ENV: &str = "dev.dungeon.env";
pub(crate) const LABEL_SPEC: &str = "dev.dungeon.spec";
/// Image label naming the guest home it was built for.
const LABEL_HOME: &str = "dev.dungeon.home";
const IMAGE: &str = "localhost/dungeon-guest";
const GUEST_SSH_PORT: u16 = 2222;
const CONTAINERFILE: &str = include_str!("../image/Containerfile");
const SSHD_CONFIG: &str = include_str!("../image/sshd_config");
const ENTRYPOINT: &str = include_str!("../image/entrypoint");
const SESSION: &str = include_str!("../image/session");
const TMUX_CONFIG: &str = include_str!("../image/tmux.conf");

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

    fn unusable(self) -> Error {
        let program = self.program();
        Error::new(format!(
            "{program} does not work here. See what `{program} info` says"
        ))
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
            .ok_or_else(|| match choice {
                EngineChoice::Auto => Error::new("Dungeon needs Podman (preferred) or Docker, and neither works here. Install one, then check it with `podman info` or `docker version`"),
                _ => candidates[0].unusable(),
            })
    }
}

/// The sizes Docker gives for all its volumes, by name, or none if it takes too long.
/// Podman has no such list for programs, and does not need one: it keeps them as the user.
pub(crate) fn docker_volumes(seconds: u64) -> BTreeMap<String, u64> {
    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Volume {
        name: String,
        size: String,
    }
    let mut command = Engine::Docker.command();
    command.args(["system", "df", "--verbose", "--format", "{{json .Volumes}}"]);
    let volumes: Vec<Volume> = match capture(command, None, seconds) {
        Ok((status, out)) if status.success() => serde_json::from_str(&out).unwrap_or_default(),
        _ => vec![],
    };
    let sized = |v: Volume| Some((v.name, crate::usage::docker_size(&v.size)?));
    volumes.into_iter().filter_map(sized).collect()
}

/// Run a command with a deadline, returning its status and bounded stdout.
pub(crate) fn capture(
    command: Command,
    stdin: Option<&[u8]>,
    seconds: u64,
) -> Result<(ExitStatus, String)> {
    let (status, bytes) = capture_into(command, stdin, seconds, 1 << 20, Vec::new())?;
    Ok((status, String::from_utf8_lossy(&bytes).into_owned()))
}

/// Write at most `limit` bytes of the command's output to `out`. What it says on
/// standard error is dropped: a guest could control the terminal with it.
fn capture_into<W: Write + Send + 'static>(
    mut command: Command,
    stdin: Option<&[u8]>,
    seconds: u64,
    limit: u64,
    mut out: W,
) -> Result<(ExitStatus, W)> {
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
        let bytes = bytes.to_vec();
        // Not here: a guest that never reads would keep this from timing out.
        std::thread::spawn(move || pipe.write_all(&bytes));
    }
    let stdout = child.stdout.take().expect("piped stdout");
    let reader = std::thread::spawn(move || {
        std::io::copy(&mut stdout.take(limit), &mut out)?;
        Ok::<W, std::io::Error>(out)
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
    let out = reader
        .join()
        .map_err(|_| Error::new("could not read what the engine said"))??;
    Ok((status, out))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum State {
    Absent,
    Running,
    Stopped,
    Other(String),
}

impl State {
    /// As `status` and `list` show it, also with `--json`.
    pub(crate) fn describe(&self) -> &str {
        match self {
            State::Absent => "not started yet",
            State::Running => "running",
            State::Stopped => "stopped",
            State::Other(other) => other,
        }
    }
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
                // Named after its content, so a changed recipe is never mistaken
                // for the image already built.
                let mut hash = Sha256::new();
                for part in [
                    CONTAINERFILE,
                    SSHD_CONFIG,
                    ENTRYPOINT,
                    SESSION,
                    TMUX_CONFIG,
                    guest_home(),
                ] {
                    hash.update(part.as_bytes());
                    hash.update([0]);
                }
                Ok(format!(
                    "{IMAGE}:{}-u{uid}-g{gid}-{}",
                    env!("CARGO_PKG_VERSION"),
                    &data_encoding::HEXLOWER.encode(&hash.finalize())[..8]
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

    /// `inspect` fails the same way for a missing container or volume and for an
    /// engine that does not work. Only a list without it shows that it is missing;
    /// otherwise `destroy` would forget a dungeon that still exists.
    fn confirm_missing(&self, kind: &str, name: &str) -> Result<()> {
        let filter = format!("name={name}");
        let mut args = vec![kind, "ls", "--filter", &filter, "--format"];
        args.extend(match kind {
            "container" => &["{{.Names}}", "--all"][..],
            _ => &["{{.Name}}"],
        });
        match self.run(&args, 30) {
            // The filter also finds longer names.
            Ok((status, out)) if status.success() && !out.lines().any(|line| line == name) => {
                Ok(())
            }
            _ => Err(self.engine.unusable()),
        }
    }

    /// The container state, refusing a same-named container Dungeon does not own.
    pub(crate) fn state(&self) -> Result<(State, String)> {
        let name = self.container();
        let format = format!(
            "{{{{.State.Status}}}}|{{{{index .Config.Labels \"{LABEL_ENV}\"}}}}|{{{{index .Config.Labels \"{LABEL_SPEC}\"}}}}"
        );
        // Not installed, or no answer in time.
        let (status, out) = self
            .run(&["container", "inspect", "--format", &format, &name], 30)
            .map_err(|_| self.engine.unusable())?;
        if !status.success() {
            self.confirm_missing("container", &name)?;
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
                "another container is already named {name} and does not belong to dungeon {:?}. It was left alone; choose another dungeon name with -d",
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

    /// When the image was built that the container labelled `spec` uses, or else the next
    /// one will, as the engine writes it in JSON. `None` if there is no such image.
    pub(crate) fn image_built(&self, spec: &str) -> Result<Option<String>> {
        let (status, out) = self.inspect_image(spec, "{{json .Created}}")?;
        let time = serde_json::from_str::<String>(out.trim()).ok();
        let plain = |c: char| c.is_ascii_digit() || "-:.+TZ".contains(c);
        Ok(time.filter(|time| status.success() && time.chars().all(plain)))
    }

    fn inspect_image(&self, spec: &str, format: &str) -> Result<(ExitStatus, String)> {
        let image = match self.recorded_args(spec).and_then(|mut args| args.pop()) {
            Some(image) => image,
            None => self.image()?,
        };
        self.run(&["image", "inspect", "--format", format, &image], 30)
    }

    /// The bytes of the image in `image_built`, which other dungeons may use too. `None` if
    /// there is none.
    pub(crate) fn image_size(&self, spec: &str) -> Option<u64> {
        let (status, out) = self.inspect_image(spec, "{{.Size}}").ok()?;
        out.trim().parse().ok().filter(|_| status.success())
    }

    /// The first process of the running container, as this computer numbers it, and the
    /// container's ID.
    pub(crate) fn process(&self) -> Option<(u32, String)> {
        let (name, format) = (self.container(), "{{.State.Pid}}|{{.Id}}");
        let args = ["container", "inspect", "--format", format, &name];
        let (_, out) = self.run(&args, 30).ok()?;
        let (pid, id) = out.trim().split_once('|')?;
        Some((pid.parse().ok()?, id.into()))
    }

    /// Where this computer keeps the dungeon's home. With Docker only root can read it.
    pub(crate) fn volume_path(&self) -> Option<PathBuf> {
        let (name, format) = (self.volume(), "{{.Mountpoint}}");
        let args = ["volume", "inspect", "--format", format, &name];
        let (status, out) = self.run(&args, 30).ok()?;
        (status.success()).then(|| out.trim_end_matches('\n').into())
    }

    pub(crate) fn volume_present(&self) -> Result<bool> {
        let format = format!("{{{{index .Labels \"{LABEL_ENV}\"}}}}");
        let (status, owner) = self.run(
            &["volume", "inspect", "--format", &format, &self.volume()],
            30,
        )?;
        if !status.success() {
            self.confirm_missing("volume", &self.volume())?;
            return Ok(false);
        }
        if owner.trim() != self.env.name {
            return Err(Error::new(format!(
                "another volume is already named {} and does not belong to dungeon {:?}. It was left alone; choose another dungeon name with -d",
                self.volume(),
                self.env.name
            )));
        }
        Ok(true)
    }

    /// Build the embedded recipe. `fresh` pulls the base and ignores cached layers.
    pub(crate) fn build_image(&self, fresh: bool) -> Result<()> {
        if self.env.config.image.is_some() {
            // Inherited stdio: the engine draws its own pull progress and may
            // need the terminal to resolve a short image name.
            ui::section("Image pull");
            let mut pull = self.engine.command();
            pull.args(["pull", &self.image()?]);
            let status = crate::question::keep_answers(&mut pull).status()?;
            return if status.success() {
                Ok(())
            } else {
                Err(self.failed("pull", status))
            };
        }
        let (uid, gid) = host_ids()?;
        let context = tempfile::tempdir()?;
        std::fs::write(context.path().join("Containerfile"), CONTAINERFILE)?;
        std::fs::write(context.path().join("sshd_config"), SSHD_CONFIG)?;
        std::fs::write(context.path().join("entrypoint"), ENTRYPOINT)?;
        std::fs::write(context.path().join("session"), SESSION)?;
        std::fs::write(context.path().join("tmux.conf"), TMUX_CONFIG)?;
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
            "--build-arg".into(),
            format!("DUNGEON_HOME={}", guest_home()),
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
                running: "Building system image",
                done: "Built system image",
                failed: "System image build failed",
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
            // Survives engine and host restarts; a guest stopped by the user stays stopped.
            "--restart=unless-stopped".into(),
            "--cap-drop=ALL".into(),
            "--security-opt".into(),
            "no-new-privileges".into(),
            "--security-opt".into(),
            "label=disable".into(),
            "--publish".into(),
            format!("127.0.0.1:{}:{GUEST_SSH_PORT}", env.config.ssh_port),
            "--mount".into(),
            format!("type=volume,src={},dst={}", self.volume(), guest_home()),
        ]);
        if let Some(limit) = env.limits.pids_limit {
            args.push(format!("--pids-limit={limit}"));
        }
        if let Some(network) = self.network() {
            args.push(format!("--network={network}"));
        }
        if env.limits.no_nested_containers {
            args.push("--security-opt".into());
            args.push(match self.engine {
                Engine::Podman => format!("seccomp={}", path_text(&self.seccomp_file())?),
                // Docker's own profile already refuses namespaces. Naming it keeps a
                // daemon configured with a wider one from applying that instead.
                Engine::Docker => "seccomp=builtin".into(),
            });
        }
        for project in &env.config.projects {
            let source = env.mount_source(project);
            if project.mode == Mode::Copy && !source.is_dir() {
                return Err(Error::new(format!(
                    "the safe copy {} is missing from {}. Dungeon does not make it again by itself; remove the entry with `dungeon discard {}`",
                    project.name,
                    source.display(),
                    project.name
                )));
            }
            let target = env.guest_path(project);
            let readonly = project.mode == Mode::Readonly;
            args.extend(bind(self.engine, &source, &target, readonly)?);
            if project.mode == Mode::Live && env.limits.git_guard {
                args.extend(git_guard(self.engine, &source, &target)?);
            }
        }
        // OpenCode's service file holds its password and port. The guest gets its
        // own over a shared configuration directory. Without a host file there is
        // nothing to hide, and mounting one would create it on the host.
        let config = crate::import::guest_dir();
        let mut covered = std::collections::BTreeSet::new();
        let place = format!("{config}/{SERVICE_FILE}");
        if let Some((_, source)) = env.supplier(&place)
            && source.symlink_metadata().is_ok_and(|meta| meta.is_file())
        {
            covered.insert(place);
        }
        // The host's file may be elsewhere: linked dotfiles or XDG_CONFIG_HOME.
        if let Ok(real) =
            crate::import::source_dir().and_then(|dir| Ok(dir.join(SERVICE_FILE).canonicalize()?))
            && let (Some(dir), Some(file)) = (real.parent(), real.file_name())
            && let Some(dir) = env.mapped(dir)
        {
            covered.insert(format!("{dir}/{}", file.display()));
        }
        for place in covered {
            args.extend(bind(self.engine, &self.service_file(), &place, false)?);
        }
        for (source, target) in self.imports() {
            if !source.exists() {
                return Err(Error::new(format!(
                    "the copy of your OpenCode settings is missing {}. Make it again with `dungeon import opencode`",
                    source.file_name().unwrap_or_default().display()
                )));
            }
            args.extend(bind(self.engine, &source, &target, true)?);
        }
        args.push(self.image()?);
        Ok(args)
    }

    /// The copied OpenCode settings, here and where the guest sees them. A shared
    /// directory replaces them.
    fn imports(&self) -> Vec<(PathBuf, String)> {
        let snapshot = crate::import::snapshot_dir(self.env);
        let entries = self.env.config.opencode_import.iter();
        let mounted = entries.map(|entry| {
            let target = format!("{}/{entry}", crate::import::guest_dir());
            (snapshot.join(entry), target)
        });
        mounted
            .filter(|(_, target)| self.env.supplier(target).is_none())
            .collect()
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
        self.start(false)
    }

    fn start(&self, prepared: bool) -> Result<()> {
        self.check_mounts()?;
        let (mut state, spec) = self.state()?;
        let wanted = self.spec()?;
        if state != State::Absent && spec != wanted {
            return Err(Error::new(format!(
                "changes are waiting for dungeon {:?} to restart. Apply them with {}; logins, sessions and files are kept",
                self.env.name,
                crate::cli::hint(&self.env.name, "reload")
            )));
        }
        // This computer has other addresses than when the network was made. Nothing
        // runs in a stopped guest, so it can be made again without asking.
        if state == State::Stopped
            && self.network().is_some()
            && self.network_routes()?.as_ref() != Some(&self.wanted_routes()?)
        {
            self.remove_container()?;
            state = State::Absent;
        }
        if state == State::Absent {
            self.env.check_network()?;
            self.ready_image()?;
            self.ready_seccomp()?;
            self.ready_network()?;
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
            if !prepared {
                self.prepare_home()?;
            }
            let mut args = vec![
                "create".to_string(),
                "--label".into(),
                format!("{LABEL_SPEC}={wanted}"),
            ];
            args.extend(self.create_args()?);
            // Shown by the shell prompt, which stops at a dot. Not part of the digest:
            // renaming the computer should not make anyone restart a dungeon.
            if let Some(computer) = crate::ssh::computer() {
                let plain = format!("dungeon-{}", self.env.name);
                let full = format!("{plain}-{computer}");
                if let Some(at) = args.iter().position(|arg| arg == "--hostname")
                    && full.len() < 64
                {
                    args[at + 1] = full;
                }
            }
            let refs: Vec<&str> = args.iter().map(String::as_str).collect();
            self.checked(&refs, 120, "create the container")?;
            let record = serde_json::json!({ "spec": wanted, "args": self.create_args()? });
            crate::paths::write_private(&self.record_path(), &serde_json::to_vec(&record)?)?;
        }
        if !matches!(self.state()?.0, State::Running) {
            self.checked(&["start", &self.container()], 120, "start the container")?;
            if self.env.limits.no_nested_containers && !self.nesting_blocked() {
                self.down()?;
                return Err(Error::new(format!(
                    "dungeon {:?} was stopped, because Dungeon could not confirm that programs in it cannot make containers of their own. To use it without that limit, turn off no_nested_containers with `dungeon config edit` and run {}",
                    self.env.name,
                    crate::cli::hint(&self.env.name, "reload")
                )));
            }
            // Not knowing is no better than not being limited.
            if !self.network_limited().unwrap_or(false) {
                self.down()?;
                return Err(Error::new(format!(
                    "dungeon {:?} was stopped, because Dungeon could not confirm its network limits. Try {}, or lift them with `dungeon config edit`",
                    self.env.name,
                    crate::cli::hint(&self.env.name, "reload")
                )));
            }
        }
        self.remove_networks(self.network().as_deref());
        self.link_projects();
        self.share_identity();
        crate::ssh::install_access(self)
    }

    /// Give Git in the guest the user's name and email, or take them away again. The
    /// image includes this file system-wide, so what a project or an agent sets wins.
    /// A convenience: failure is not an error.
    pub(crate) fn share_identity(&self) {
        let share = crate::settings::Settings::load().is_ok_and(|s| s.shares_identity());
        let text = if share { identity() } else { String::new() };
        let _ = self.script(IDENTITY, &[], Some(text.as_bytes()), 30);
    }

    /// Make `~/PATH` and `/workspace/NAME` lead to projects mounted at their host
    /// path. A convenience: failure is not an error, and nothing is replaced.
    fn link_projects(&self) {
        let links = self.env.guest_links();
        let args: Vec<&str> = links.iter().map(String::as_str).collect();
        let _ = self.script(&format!("{UNLINK}\n{LINKS}"), &args, None, 30);
    }

    /// Build or pull the image if missing and refuse one made for another home.
    fn ready_image(&self) -> Result<()> {
        if !self.image_present()? {
            self.build_image(false)?;
        }
        if self.env.config.image.is_none() {
            return Ok(());
        }
        let image = self.image()?;
        let format = format!("{{{{index .Config.Labels \"{LABEL_HOME}\"}}}}");
        let home = self.checked(
            &["image", "inspect", "--format", &format, &image],
            30,
            "inspect the image",
        )?;
        if home.trim() == guest_home() {
            return Ok(());
        }
        Err(Error::new(format!(
            "image {image} was not built for the home {}; rebuild it from Dungeon's current image recipe with --build-arg DUNGEON_HOME={}",
            guest_home(),
            guest_home()
        )))
    }

    fn seccomp_file(&self) -> PathBuf {
        self.env.dir.join("seccomp.json")
    }

    /// Write the profile `create_args` names: Podman's own, minus namespaces. Taken
    /// from this host each time, so it keeps up with the distribution's updates.
    fn ready_seccomp(&self) -> Result<()> {
        if !self.env.limits.no_nested_containers || self.engine != Engine::Podman {
            return Ok(());
        }
        let format = "{{.Host.Security.SECCOMPProfilePath}}";
        let path = self.checked(
            &["info", "--format", format],
            30,
            "name its seccomp profile",
        )?;
        let path = path.trim();
        let profile = std::fs::read(path)
            .map_err(Error::from)
            .and_then(|profile| without_namespaces(&profile))
            .map_err(|e| {
                Error::new(format!(
                    "cannot keep programs in dungeon {:?} from making containers of their own: Podman's seccomp profile {path:?} is not usable: {e}",
                    self.env.name
                ))
            })?;
        crate::paths::write_private(&self.seccomp_file(), &profile)
    }

    /// Whether the running guest is refused a namespace, by trying to make one.
    pub(crate) fn nesting_blocked(&self) -> bool {
        self.script(TRY_NAMESPACE, &[], None, 30)
            .is_ok_and(|(status, _)| status.success())
    }

    /// The guest's own network, if its rules need one. Named after the rules, so
    /// changing them changes the create arguments.
    fn network(&self) -> Option<String> {
        let rules = &self.env.network;
        if rules.is_open() {
            return None;
        }
        let text = serde_json::to_vec(rules).expect("rules are plain data");
        let hash = data_encoding::HEXLOWER.encode(&Sha256::digest(text));
        Some(format!("dungeon-{}-net-{}", self.env.name, &hash[..8]))
    }

    /// The routes the rules mean right now, with this computer's current addresses.
    fn wanted_routes(&self) -> Result<BTreeSet<Range>> {
        let own = network::own_addresses(&std::fs::read_to_string("/proc/net/fib_trie")?);
        Ok(self.env.network.routes(&own))
    }

    /// The routes of the guest's network as the engine has it; `None` without one.
    fn network_routes(&self) -> Result<Option<BTreeSet<Range>>> {
        let Some(name) = self.network() else {
            return Ok(None);
        };
        let format = format!(
            "{{{{index .Labels \"{LABEL_ENV}\"}}}}|{{{{range .Routes}}}}{{{{.Destination}}}} {{{{end}}}}"
        );
        let (status, out) = self.run(&["network", "inspect", "--format", &format, &name], 30)?;
        if !status.success() {
            return Ok(None);
        }
        let (owner, routes) = out.trim().split_once('|').unwrap_or_default();
        if owner != self.env.name {
            return Err(Error::new(format!(
                "another network is already named {name} and does not belong to dungeon {:?}. It was left alone",
                self.env.name
            )));
        }
        let routes: Result<_> = routes.split_whitespace().map(str::parse).collect();
        Ok(Some(routes?))
    }

    /// Make the guest's network if its rules need one, replacing an outdated one
    /// that no container uses.
    fn ready_network(&self) -> Result<()> {
        let Some(name) = self.network() else {
            return Ok(());
        };
        let wanted = self.wanted_routes()?;
        match self.network_routes()? {
            Some(routes) if routes == wanted => return Ok(()),
            Some(_) => {
                self.checked(&["network", "rm", &name], 30, "replace its network")?;
            }
            None => {}
        }
        let label = format!("{LABEL_ENV}={}", self.env.name);
        // Has no limits yet, so it never gets the name a container would use.
        let trial = format!("{name}-trial");
        self.remove_networks(None);
        let create = |name: &str, more: &[String]| {
            let mut args = vec!["network", "create", "--label", &label];
            args.extend(more.iter().map(String::as_str));
            args.push(name);
            self.checked(&args, 60, "create a network with limits")
        };
        // Routes name the gateway, so Podman first picks a subnet that is free here.
        create(&trial, &[])?;
        let format = "{{range .Subnets}}{{.Subnet}} {{.Gateway}}{{end}}";
        let subnet = self.checked(
            &["network", "inspect", "--format", format, &trial],
            30,
            "describe the new network",
        );
        self.checked(&["network", "rm", &trial], 30, "prepare its network")?;
        let subnet = subnet?;
        let (subnet, gateway) = subnet.trim().split_once(' ').ok_or_else(|| {
            Error::new("Podman gave the dungeon's network no subnet, so it cannot be limited")
        })?;
        let mut args = vec![
            format!("--subnet={subnet}"),
            format!("--gateway={gateway}"),
            "--opt=no_default_route=1".into(),
            // Otherwise it could reach containers on Podman's other networks.
            "--opt=isolate=strict".into(),
        ];
        if !self.env.network.internet {
            // Podman's DNS server would pass questions, and data in them, outside.
            args.push("--disable-dns".into());
        }
        args.extend(
            wanted
                .iter()
                .map(|to| format!("--route={},{gateway}", to.cidr())),
        );
        create(&name, &args)?;
        if self.network_routes()?.as_ref() == Some(&wanted) {
            return Ok(());
        }
        self.remove_networks(None);
        Err(Error::new(
            "Podman did not make the dungeon's network with the limits asked for",
        ))
    }

    /// Whether the running guest has exactly the routes its rules mean, as its
    /// kernel reports them. True without rules.
    pub(crate) fn network_limited(&self) -> Result<bool> {
        if self.network().is_none() {
            return Ok(true);
        }
        let table = self.script("exec /usr/bin/cat /proc/net/route", &[], None, 30);
        let found = table.ok().and_then(|(_, out)| network::routes_in(&out));
        Ok(found == Some(self.wanted_routes()?))
    }

    /// Remove the guest's networks, except `keep`. The engine refuses while a
    /// container uses one.
    pub(crate) fn remove_networks(&self, keep: Option<&str>) {
        if self.engine != Engine::Podman {
            return;
        }
        let filter = format!("label={LABEL_ENV}={}", self.env.name);
        let list = [
            "network",
            "ls",
            "--filter",
            &filter,
            "--format",
            "{{.Name}}",
        ];
        let Ok((_, names)) = self.run(&list, 30) else {
            return;
        };
        for name in names.lines().map(str::trim) {
            if !name.is_empty() && Some(name) != keep {
                let _ = self.run(&["network", "rm", name], 30);
            }
        }
    }

    fn service_file(&self) -> PathBuf {
        self.env.dir.join("opencode-service.json")
    }

    /// Make the home volume ready for the mounts inside it, as the guest user and
    /// before anything is replaced. The engine would create missing directories
    /// as root, and could not mount over a link an earlier version made.
    fn prepare_home(&self) -> Result<()> {
        let private = self.service_file();
        if !private.is_file() {
            // OpenCode replaces this file to change it, which a mount prevents, so
            // it starts out with the password it would otherwise generate.
            let mut random = [0; 32];
            std::fs::File::open("/dev/urandom")?.read_exact(&mut random)?;
            let password = data_encoding::HEXLOWER.encode(&random);
            let text = serde_json::json!({ "password": password }).to_string();
            crate::paths::write_private(&private, text.as_bytes())?;
        }
        let (uid, gid) = host_ids()?;
        let mut args = vec![
            "run".to_string(),
            "--rm".into(),
            "--user".into(),
            format!("{uid}:{gid}"),
        ];
        if self.engine == Engine::Podman {
            args.push("--userns=keep-id".into());
        }
        args.extend([
            "--network=none".into(),
            "--cap-drop=ALL".into(),
            "--security-opt".into(),
            "no-new-privileges".into(),
            "--security-opt".into(),
            "label=disable".into(),
            "--mount".into(),
            format!("type=volume,src={},dst={}", self.volume(), guest_home()),
            "--entrypoint".into(),
            "sh".into(),
            self.image()?,
            "-c".into(),
            format!("{UNLINK}\n{IMPORT_POINTS}\n{MOUNT_POINTS}"),
            "sh".into(),
        ]);
        let imports = self.imports();
        args.push(imports.len().to_string());
        args.extend(imports.into_iter().map(|(source, target)| {
            let end = if source.is_dir() { "/" } else { "" };
            format!("{target}{end}")
        }));
        args.extend(self.env.home_mounts());
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let (status, out) = self.run(&refs, 120)?;
        if status.success() {
            return Ok(());
        }
        if status.code() == Some(9) {
            return Err(Error::new(format!(
                "the dungeon has its own file or link at {}; move it away there, then retry",
                ui::clean(out.trim())
            )));
        }
        Err(self.failed("home preparation", status))
    }

    fn check_mounts(&self) -> Result<()> {
        for project in &self.env.config.projects {
            let path = self.env.mount_source(project);
            if path.is_symlink() || (path.exists() && path.canonicalize()? != path) {
                return Err(Error::new(format!(
                    "{} now goes through a link, so it may not be the folder you shared. Stop sharing it, then share it again",
                    path.display()
                )));
            }
        }
        Ok(())
    }

    /// Replace the container with one matching the current configuration. What
    /// can be checked beforehand is, so a refusal leaves the old one running.
    pub(crate) fn replace(&self) -> Result<()> {
        self.env.check_current()?;
        self.check_mounts()?;
        self.env.check_network()?;
        self.create_args()?;
        self.ready_image()?;
        self.ready_seccomp()?;
        if self.network_routes()?.is_none() {
            self.ready_network()?;
        }
        let prepared = self.volume_present()?;
        if prepared {
            self.prepare_home()?;
        }
        let image = self
            .recorded_args(&self.state()?.1)
            .and_then(|mut args| args.pop());
        self.remove_container()?;
        self.start(prepared)?;
        // An upgrade of Dungeon brought another image; nothing else removes the old one.
        // Dungeon 0.4.0 kept no record of the image.
        if image.is_none_or(|old| old.starts_with(IMAGE) && Some(old) != self.image().ok()) {
            self.prune_images();
        }
        Ok(())
    }

    /// Drop superseded copies of the locally built image: those carrying
    /// Dungeon's label that no container uses.
    pub(crate) fn prune_images(&self) {
        let filter = format!("label={LABEL_ENV}=image");
        let _ = self.run(&["image", "prune", "--force", "--filter", &filter], 120);
        let list = [
            "image",
            "ls",
            "--filter",
            &filter,
            "--format",
            "{{.Repository}}:{{.Tag}}",
        ];
        let (Ok(current), Ok((_, images))) = (self.image(), self.run(&list, 30)) else {
            return;
        };
        let Ok((uid, gid)) = host_ids() else { return };
        let mine = format!("-u{uid}-g{gid}");
        for image in images.lines().map(str::trim) {
            if image.starts_with(&format!("{IMAGE}:"))
                && (image.ends_with(&mine) || image.contains(&format!("{mine}-")))
                && image != current
            {
                // The engine refuses while a container uses it.
                let _ = self.run(&["image", "rm", image], 60);
            }
        }
    }

    /// Work that stopping the guest would interrupt, described for display.
    /// An idle OpenCode background service and SSH tunnels are not listed. A
    /// guest that cannot be checked is reported as possibly busy.
    pub(crate) fn sessions(&self) -> Result<Vec<String>> {
        if self.state()?.0 != State::Running {
            return Ok(vec![]);
        }
        let script = format!("{SESSIONS}\n{TMUX_SESSIONS}\nexec {}", PS.join(" "));
        Ok(match self.script(&script, &[], None, 60) {
            Ok((status, out)) if status.success() => parse_sessions(&out),
            _ => vec!["unknown: Dungeon could not check what is running".into()],
        })
    }

    fn record_path(&self) -> std::path::PathBuf {
        self.env.dir.join("created.json")
    }

    /// The create arguments recorded for the container labelled `spec`, so
    /// drift can be shown before recreation. Absent for older containers.
    pub(crate) fn recorded_args(&self, spec: &str) -> Option<Vec<String>> {
        let record: serde_json::Value =
            serde_json::from_slice(&std::fs::read(self.record_path()).ok()?).ok()?;
        if record["spec"].as_str()? != spec {
            return None;
        }
        serde_json::from_value(record["args"].clone()).ok()
    }

    pub(crate) fn down(&self) -> Result<bool> {
        match self.state()?.0 {
            State::Absent => Ok(false),
            State::Running => {
                // A clean stop removes the service registration. Left behind, its
                // process ID can be reused and clients then try a dead port.
                let _ = self.script(STOP_SERVICE, &[], None, 30);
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
                "dungeon {:?} is not running. Start it with {}",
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

    pub(crate) fn has_opencode(&self) -> Result<bool> {
        let look = r#"command -v "$1" >/dev/null 2>&1 || echo "$1""#;
        let (status, missing) = self.script(look, &["opencode"], None, 30)?;
        if !status.success() {
            return Err(Error::new("could not check whether OpenCode is installed"));
        }
        Ok(missing.trim().is_empty())
    }

    /// One of OpenCode's configuration files in the running guest, which can write it.
    /// `None` if it is missing or empty.
    pub(crate) fn opencode_config(&self, file: &str) -> Result<Option<String>> {
        let path = format!("{}/{file}", crate::import::guest_dir());
        let read = r#"[ -e "$1" ] || exit 0; exec cat -- "$1""#;
        let (status, text) = self.script(read, &[&path], None, 30)?;
        // `capture` cuts off longer output, which could then still look complete.
        if !status.success() || text.len() >= 1 << 20 {
            return Err(Error::new(format!(
                "could not read ~/.config/opencode/{file} in the dungeon, so no plugins were installed"
            )));
        }
        Ok(Some(text).filter(|text| !text.trim().is_empty()))
    }

    /// Have Git in the safe copy at `dir` not report `files` as deleted.
    pub(crate) fn copy_ignore(&self, dir: &str, files: &[&str]) -> Result<bool> {
        let list = files.join("\0") + "\0";
        let done = self.script(COPY_IGNORE, &[dir], Some(list.as_bytes()), 60)?;
        Ok(done.0.success())
    }

    /// Commits in the safe copy at `dir` that neither `start` nor `known` has.
    pub(crate) fn copy_commits(&self, dir: &str, start: &str, known: &str) -> Result<Commits> {
        let (status, out) = self.script(COPY_COMMITS, &[dir, start, known], None, 60)?;
        let mut lines = out.lines().map(str::trim);
        let mut next = || lines.next().filter(|_| status.success());
        let found = (|| {
            Some(Commits {
                head: next().filter(|id| commit_id(id))?.into(),
                count: next()?.parse().ok()?,
                uncommitted: next()?.parse().ok()?,
                newest: vec![],
            })
        })();
        let mut found = found.ok_or_else(|| Error::new("Git in the safe copy failed"))?;
        found.newest = lines.take(10).map(String::from).collect();
        Ok(found)
    }

    /// Write the commits from `start` to `head` to `file` as a Git bundle. The guest's
    /// Git reads the copy's repository, so the host's never does.
    pub(crate) fn pack_commits(
        &self,
        dir: &str,
        start: &str,
        head: &str,
        file: std::fs::File,
    ) -> Result<()> {
        use std::io::{Seek, SeekFrom};
        let argv = ["sh", "-c", PACK_COMMITS, OWN_SCRIPT, dir, start, head].map(String::from);
        let command = self.exec_command(&argv, "/")?;
        let (status, mut file) = capture_into(command, None, 600, PACK_LIMIT, file)?;
        if file.metadata()?.len() >= PACK_LIMIT {
            return Err(Error::new(
                "the commits in the safe copy are larger than 1 GB",
            ));
        }
        // Git takes a file that is not a bundle for a path to a repository.
        let mut kind = [0; 16];
        file.seek(SeekFrom::Start(0))?;
        let read = file.read_exact(&mut kind).is_ok();
        if !status.success()
            || !read
            || ![b"# v2 git bundle\n", b"# v3 git bundle\n"].contains(&&kind)
        {
            return Err(Error::new(
                "Git in the safe copy could not pack the commits",
            ));
        }
        Ok(())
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
        command.args([&self.container(), "sh", "-c", script, OWN_SCRIPT]);
        command.args(args);
        capture(command, stdin, seconds)
    }
}

const SERVICE_FILE: &str = "service.json";

const IDENTITY: &str = r#"file="$HOME/.dungeon/gitconfig"
cat > "$file.new" && mv "$file.new" "$file""#;

/// The user's name and email as a Git configuration file, without those that are not set.
/// Asked outside any repository, whose settings are not for the whole dungeon.
fn identity() -> String {
    let ask = |key: &str| {
        let out = Command::new("git")
            .args(["config", "--get", key])
            .current_dir("/")
            .env_remove("GIT_DIR")
            .stdin(Stdio::null())
            .output()
            .ok()
            .filter(|out| out.status.success())?;
        let text = String::from_utf8(out.stdout).ok()?;
        Some(text.trim().to_string())
    };
    identity_file(ask("user.name"), ask("user.email"))
}

fn identity_file(name: Option<String>, email: Option<String>) -> String {
    let mut file = String::new();
    for (key, value) in [("name", name), ("email", email)] {
        if let Some(value) = value.filter(|v| !v.is_empty() && !v.contains(char::is_control)) {
            let value = value.replace('\\', r"\\").replace('"', r#"\""#);
            file.push_str(&format!("[user]\n\t{key} = \"{value}\"\n"));
        }
    }
    file
}

/// `update-index` stops at a file the copy does not track, so `ls-files` picks.
const COPY_IGNORE: &str = r#"cd "$1" && [ -d .git ] || exit 1
xargs -0r git --literal-pathspecs ls-files -z --deleted -- |
  git update-index -z --skip-worktree --stdin"#;

/// The newest commit, how many there are, how many files changed outside them, and
/// the subjects of the last ones.
const COPY_COMMITS: &str = r#"cd "$1" && [ -d .git ] && head=$(git rev-parse -q --verify "HEAD^{commit}") || exit 1
git cat-file -e "$3^{commit}" 2>/dev/null && set -- "$1" "$2" "$3" || set -- "$1" "$2" "$2"
echo "$head"
git rev-list --count "$head" --not "$2" "$3" -- &&
  git status --porcelain | wc -l &&
  git log --no-color --format='%h %s' -n 10 "$head" --not "$2" "$3" --"#;

const PACK_COMMITS: &str = r#"cd "$1" && git update-ref refs/dungeon/pack "$3" &&
  exec git bundle create -q - refs/dungeon/pack --not "$2""#;
const PACK_LIMIT: u64 = 1 << 30;

/// What an agent committed in a safe copy. All of it is the agent's word.
pub(crate) struct Commits {
    pub(crate) head: String,
    pub(crate) count: usize,
    pub(crate) uncommitted: usize,
    pub(crate) newest: Vec<String>,
}

pub(crate) fn commit_id(text: &str) -> bool {
    [40, 64].contains(&text.len()) && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Succeeds only when a namespace was tried and refused. Full paths: the guest
/// cannot change these files, but it can put others first on its `PATH`.
const TRY_NAMESPACE: &str = "[ -x /usr/bin/unshare ] || exit 3
/usr/bin/unshare --user /usr/bin/true 2>/dev/null && exit 4
exit 0";

/// The `clone` flags that make a mount, cgroup, UTS, IPC, user, PID or network
/// namespace.
const CLONE_NEW: u32 = 0x7e02_0000;

/// A seccomp profile with every way to make a namespace taken out. `clone3` hides
/// its flags from seccomp, so it reports "not implemented" and C libraries use
/// `clone` instead. Docker's own profile does the same.
fn without_namespaces(profile: &[u8]) -> Result<Vec<u8>> {
    use serde_json::{Value, json};
    let mut profile: Value = serde_json::from_slice(profile)?;
    // What the profile does not name must be refused, or removing names widens it.
    if profile["defaultAction"] != "SCMP_ACT_ERRNO" {
        return Err(Error::new("it allows calls it does not name"));
    }
    let rules = profile["syscalls"]
        .as_array_mut()
        .ok_or_else(|| Error::new("it has no list of calls"))?;
    let makes = |name: &Value| ["clone", "clone3", "unshare"].iter().any(|c| name == c);
    for rule in rules.iter_mut() {
        if let Some(names) = rule["names"].as_array_mut() {
            names.retain(|name| !makes(name));
        }
    }
    // `name` is an older form of `names`.
    rules.retain(|rule| {
        !makes(&rule["name"]) && rule["names"].as_array().is_none_or(|n| !n.is_empty())
    });
    rules.extend([
        json!({ "names": ["clone"], "action": "SCMP_ACT_ALLOW", "args": [
            { "index": 0, "value": CLONE_NEW, "valueTwo": 0, "op": "SCMP_CMP_MASKED_EQ" }
        ] }),
        json!({ "names": ["clone3"], "action": "SCMP_ACT_ERRNO", "errnoRet": libc::ENOSYS }),
        json!({ "names": ["unshare"], "action": "SCMP_ACT_ERRNO", "errnoRet": libc::EPERM }),
    ]);
    Ok(serde_json::to_vec(&profile)?)
}

/// Remove links `LINKS` made earlier, only while they still point where it
/// pointed them.
const UNLINK: &str = r#"list="$HOME/.dungeon/links"
tab=$(printf '\t')
if [ -f "$list" ]; then
  while IFS="$tab" read -r target link; do
    [ "$(readlink -- "$link" 2>/dev/null)" = "$target" ] && rm -f -- "$link"
  done < "$list"
fi
mkdir -p "$HOME/.dungeon"
: > "$list""#;

/// Takes a number and as many arguments: where the copied OpenCode settings are mounted,
/// with a slash at the end for a directory. What is made here stays when they are removed,
/// and then the guest can write its own there. What the engine makes is root's.
const IMPORT_POINTS: &str = r#"imports=$1
shift
while [ "$imports" -gt 0 ]; do
  case "$1" in
    */) mkdir -p -- "$1" ;;
    *) mkdir -p -- "${1%/*}" && { [ -e "$1" ] || [ -L "$1" ] || : > "$1"; } ;;
  esac 2>/dev/null
  imports=$((imports - 1))
  shift
done"#;

/// Create the directories given as arguments for mounting. Empty ones left by
/// projects no longer mounted go away; hidden ones may be the guest's own.
const MOUNT_POINTS: &str = r#"made="$HOME/.dungeon/mounts"
if [ -f "$made" ]; then
  while read -r old; do
    for dir in "$@"; do [ "$dir" = "$old" ] && continue 2; done
    case "$old" in "$HOME"/.*) ;; "$HOME"/*) rmdir -- "$old" 2>/dev/null ;; esac
  done < "$made"
fi
: > "$made"
for dir in "$@"; do
  mkdir -p -- "$dir" 2>/dev/null
  [ "$(cd "$dir" 2>/dev/null && pwd -P)" = "$dir" ] || { printf '%s\n' "$dir"; exit 9; }
  printf '%s\n' "$dir" >> "$made"
done"#;

/// Arguments are `TARGET LINK` pairs.
const LINKS: &str = r#"while [ "$#" -ge 2 ]; do
  target=$1 link=$2 dir=${2%/*}
  shift 2
  if [ -e "$link" ] || [ -L "$link" ]; then continue; fi
  mkdir -p -- "$dir" 2>/dev/null && [ "$(cd "$dir" && pwd -P)" = "$dir" ] || continue
  ln -s -- "$target" "$link" 2>/dev/null && printf '%s\t%s\n' "$target" "$link" >> "$list"
done
true"#;

const STOP_SERVICE: &str =
    "command -v opencode >/dev/null 2>&1 || exit 0; opencode service stop >/dev/null 2>&1";

/// Names Dungeon's own short scripts, so that another `dungeon` does not take them for
/// work. A guest that uses it only hides its own work from the question before a restart.
const OWN_SCRIPT: &str = "dungeon-script";
const PS: [&str; 3] = ["ps", "-eo", "pid=,ppid=,tty=,etime=,args="];

/// `opencode api` authenticates itself, so no credential leaves the guest. The
/// status check keeps it from starting a service just to ask.
const SESSIONS: &str = r#"echo "self $$"
if command -v opencode >/dev/null 2>&1; then
  case "$(opencode service status 2>/dev/null)" in
    http*) printf 'active '; opencode api GET /api/session/active 2>/dev/null | tr -d '\n'; echo ;;
  esac
fi"#;

/// Agents `image/session` started. A tmux name never has a colon.
pub(crate) const TMUX_SESSIONS: &str = "command -v tmux >/dev/null 2>&1 && \
    tmux -u list-sessions -F 'tmux #{session_name}:#{session_path}' 2>/dev/null";

/// What a line of `TMUX_SESSIONS` is to the user.
pub(crate) fn tmux_session(line: &str) -> Option<String> {
    let (name, dir) = line.strip_prefix("tmux ")?.split_once(':')?;
    let agent = Harness::ALL
        .into_iter()
        .find(|agent| name.split('-').next() == Some(agent.command()));
    let what = agent.map_or_else(|| format!("tmux session {name}"), |a| a.name().into());
    let text = format!("{what} in {}", crate::paths::tilde(Path::new(dir)));
    Some(ui::clean(&text).chars().take(200).collect())
}

/// Open an agent the way `dungeon-session` does over SSH, so both reach the same
/// session. The script goes along because the image may have an older one or none.
pub(crate) fn kept_command(agent: Harness, dir: &str) -> Vec<String> {
    let argv = ["sh", "-c", SESSION, "dungeon-session", agent.command(), dir];
    argv.map(String::from).to_vec()
}

/// How many agents the background service reports mid-run; `None` if unreadable.
fn active_agents(json: &str) -> Option<usize> {
    let value: serde_json::Value = serde_json::from_str(json.trim()).ok()?;
    Some(value.get("data")?.as_object()?.len())
}

fn parse_sessions(out: &str) -> Vec<String> {
    struct Process<'a> {
        pid: u32,
        parent: u32,
        elapsed: &'a str,
        args: Vec<&'a str>,
    }
    let mut sessions = Vec::new();
    let mut this = 0;
    let mut tmux = false;
    let mut processes = Vec::new();
    for line in out.lines() {
        if let Some(pid) = line.strip_prefix("self ") {
            this = pid.trim().parse().unwrap_or(0);
        } else if let Some(json) = line.strip_prefix("active ") {
            match active_agents(json) {
                Some(0) => {}
                Some(1) => sessions.push("1 OpenCode agent working".into()),
                Some(count) => sessions.push(format!("{count} OpenCode agents working")),
                None => sessions.push("OpenCode background service (activity unknown)".into()),
            }
        } else if let Some(session) = tmux_session(line) {
            tmux = true;
            sessions.push(format!("{session} (keeps running without a terminal)"));
        } else {
            let mut words = line.split_whitespace();
            let (Some(pid), Some(parent), Some(_tty), Some(elapsed)) =
                (words.next(), words.next(), words.next(), words.next())
            else {
                continue;
            };
            let (Ok(pid), Ok(parent)) = (pid.parse(), parent.parse()) else {
                continue;
            };
            processes.push(Process {
                pid,
                parent,
                elapsed,
                args: words.collect(),
            });
        }
    }
    let service = |p: &Process| p.args.windows(2).any(|w| w == ["serve", "--service"]);
    let base = |word: &str| word.rsplit('/').next().unwrap_or(word).to_string();
    // A new connection still has the whole path as its name.
    let sshd = |p: &Process| p.args.first().is_some_and(|a| base(a).starts_with("sshd"));
    for process in &processes {
        // Report the top process of each session, not what it runs, and leave
        // out init, sshd, the background service's children and this check.
        let parent = processes.iter().find(|p| p.pid == process.parent);
        let top = parent.is_none_or(|p| p.pid == 1 || sshd(p));
        if !top || process.pid == 1 || process.pid == this || sshd(process) || service(process) {
            continue;
        }
        let own = |p: &Process| {
            p.args == PS || p.args.starts_with(&["sh", "-c"]) && p.args.contains(&OWN_SCRIPT)
        };
        if own(process) {
            continue;
        }
        let mut name = process.args.first().map(|a| base(a)).unwrap_or_default();
        // The engine, about to become a command that only now starts.
        if process.parent == 0 && (name == "crun" || name == "runc" || name.starts_with("runc:[")) {
            continue;
        }
        // `cat` is what OpenCode Desktop holds its tunnel open with.
        if name == "cat" && process.args.len() == 1 {
            continue;
        }
        if name == "node"
            && let Some(script) = process.args.get(1)
        {
            name = format!("node {}", base(script));
        }
        // tmux already named its sessions; a client attached to one adds nothing.
        if tmux && name.starts_with("tmux") {
            continue;
        }
        let name: String = ui::clean(&name).chars().take(60).collect();
        sessions.push(format!("{name} (running {})", process.elapsed));
    }
    sessions
}

pub(crate) fn exit_code(status: ExitStatus) -> i32 {
    if let Some(code) = status.code() {
        return code;
    }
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
fn git_guard(engine: Engine, project: &Path, dst: &str) -> Result<Vec<String>> {
    use std::fs;
    let git = project.join(".git");
    let Ok(meta) = fs::symlink_metadata(&git) else {
        return Ok(Vec::new());
    };
    let mount = |src: &Path, dst: String, readonly| bind(engine, src, &dst, readonly);
    let refuse = |what: &Path, why: &str| {
        Error::new(format!(
            "cannot protect {}: {why}. This dungeon keeps Git settings and hooks read-only (--git-guard)",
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

/// A bind mount of a host path. Podman also ignores set-user-ID bits and device
/// files in it, as it does in the home volume; Docker has no option for that.
fn bind(engine: Engine, source: &Path, target: &str, readonly: bool) -> Result<[String; 2]> {
    let mut mount = format!("type=bind,src={},dst={target}", path_text(source)?);
    if engine == Engine::Podman {
        mount.push_str(",nosuid,nodev");
    }
    if readonly {
        mount.push_str(",readonly");
    }
    Ok(["--mount".into(), mount])
}

fn path_text(path: &Path) -> Result<&str> {
    path.to_str()
        .filter(|t| crate::paths::safe_path_text(t))
        .ok_or_else(|| {
            Error::new(format!(
                "{} cannot be shared: its path has a comma, quote or unusual character",
                path.display()
            ))
        })
}

pub(crate) fn host_ids() -> Result<(u32, u32)> {
    // SAFETY: getuid/getgid have no preconditions and cannot fail.
    let (uid, gid) = unsafe { (libc::getuid(), libc::getgid()) };
    if uid == 0 {
        return Err(Error::new("run Dungeon as your normal user, not as root"));
    }
    Ok((uid, gid))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::env::{Config, Project, SCHEMA};

    #[test]
    fn a_git_identity_cannot_add_other_settings() {
        let some = |text: &str| Some(text.to_string());
        assert_eq!(
            identity_file(some(r#"A "B" \ C"#), some("a@example.invalid")),
            "[user]\n\tname = \"A \\\"B\\\" \\\\ C\"\n[user]\n\temail = \"a@example.invalid\"\n"
        );
        let hostile = some("x\"\n[core]\n\tpager = \"evil");
        assert_eq!(identity_file(hostile, None), "");
    }

    /// The guest makes them itself, so that it can write there when they are not mounted.
    #[test]
    fn places_for_settings_are_made_before_folders_and_nothing_is_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        let settings = home.join(".config/opencode");
        std::fs::create_dir_all(&settings).unwrap();
        std::fs::create_dir(home.join(".dungeon")).unwrap();
        std::fs::write(settings.join("AGENTS.md"), "own").unwrap();
        std::os::unix::fs::symlink("gone", settings.join("tui.json")).unwrap();
        let places = ["AGENTS.md", "tui.json", "opencode.json", "agents/"];
        let places = places.map(|entry| settings.join(entry).display().to_string());
        let folder = home.join("src/a b");
        let done = Command::new("sh")
            .args(["-c", &format!("{IMPORT_POINTS}\n{MOUNT_POINTS}"), "sh", "4"])
            .args(places)
            .arg(&folder)
            .env("HOME", &home)
            .status();
        assert!(done.unwrap().success());
        assert!(settings.join("agents").is_dir() && folder.is_dir());
        let text = |entry: &str| std::fs::read_to_string(settings.join(entry)).ok();
        assert_eq!(text("AGENTS.md").as_deref(), Some("own"));
        assert_eq!(text("opencode.json").as_deref(), Some(""));
        assert_eq!(text("tui.json"), None);
    }

    fn env(engine: Engine) -> Env {
        Env {
            name: "demo".into(),
            dir: std::path::PathBuf::from("/nonexistent/demo"),
            config: Config {
                schema: SCHEMA,
                engine,
                image: None,
                ssh_port: 42022,
                projects: vec![Project {
                    path: "/src/app".into(),
                    name: "app".into(),
                    mode: Mode::Live,
                }],
                opencode_import: vec![],
                opencode_config: None,
                harnesses: vec![],
                auth_setup: vec![],
                connect_offered: false,
            },
            saved: Default::default(),
            network: Default::default(),
            limits: Default::default(),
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
        assert!(joined.contains(&format!(
            "type=volume,src=dungeon-demo-home,dst={}",
            guest_home()
        )));
        assert!(joined.contains("type=bind,src=/src/app,dst=/src/app"));
        assert_eq!(args.iter().filter(|a| a.starts_with("type=")).count(), 2);
        assert!(!joined.contains(".sock"));
        assert!(!joined.contains("--privileged"));
        assert!(!joined.contains("0.0.0.0"));
        // Docker rejects these options, so it must not be given them.
        let docker = env(Engine::Docker);
        let joined = Guest::new(&docker).create_args().unwrap().join(" ");
        assert!(!joined.contains("keep-id") && !joined.contains("nosuid"));
    }

    #[test]
    fn sessions_list_interruptible_work_but_not_an_idle_service() {
        let idle = "self 90\nactive {\"data\":{}}\n\
            1 0 ? 3-00:00:00 /run/podman-init -- /usr/local/bin/dungeon-entrypoint\n\
            2 1 ? 3-00:00:00 sshd: /usr/sbin/sshd -D [listener]\n\
            56 1 ? 2-00:00:00 /home/dungeon/bin/opencode.exe serve --service\n\
            60 56 ? 10:00 node /opt/mcp-server.js\n\
            70 2 ? 05:00 sshd-session: dungeon [priv]\n\
            71 70 ? 05:00 sshd-session: dungeon@notty\n\
            90 0 ? 00:00 ps -eo pid=\n\
            95 0 ? 00:00 sh -c echo \"self $$\" exec ps dungeon-script /src/app\n\
            96 95 ? 00:00 git status\n\
            99 0 ? 00:00 /usr/bin/crun\n\
            98 2 ? 00:00 /usr/lib/openssh/sshd-session -D -R\n\
            97 0 ? 00:00 ps -eo pid=,ppid=,tty=,etime=,args=\n";
        assert!(
            parse_sessions(idle).is_empty(),
            "{:?}",
            parse_sessions(idle)
        );
        let busy = "self 90\nactive {\"data\":{\"ses_a\":{\"type\":\"running\"}}}\n\
            tmux claude-0123456789abcdef:/src/a:b\ntmux my notes:/src\n\
            1 0 ? 01:00 /run/podman-init\n\
            143 0 pts/0 1-02:03:04 claude\n\
            144 143 pts/0 00:09 bash -c make\n\
            71 1 ? 05:00 sshd-session: dungeon@pts/1\n\
            72 71 pts/1 05:00 -bash\n\
            80 1 ? 09:00 node /workspace/app/dev.js\n\
            91 71 pts/2 01:00 tmux -u new-session -A -s claude -c /workspace/app claude\n\
            94 0 ? 01:00 rg dungeon-script\n\
            92 1 ? 01:00 tmux -u new-session -A -s claude -c /workspace/app claude\n\
            93 92 pts/3 01:00 codex\n";
        assert_eq!(
            parse_sessions(busy),
            [
                "1 OpenCode agent working",
                "Claude Code in /src/a:b (keeps running without a terminal)",
                "tmux session my notes in /src (keeps running without a terminal)",
                "claude (running 1-02:03:04)",
                "-bash (running 05:00)",
                "node dev.js (running 09:00)",
                "rg (running 01:00)",
            ]
        );
        assert!(parse_sessions("self 1\nactive nonsense\n")[0].contains("unknown"));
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
        assert!(
            args.contains(&"type=bind,src=/src/lib,dst=/src/lib,nosuid,nodev,readonly".to_string())
        );
        assert_ne!(live, Guest::new(&e).spec().unwrap());
        e.config.projects[1].mode = Mode::Copy;
        let missing = Guest::new(&e).create_args().unwrap_err().to_string();
        assert!(missing.contains("does not make it again"), "{missing}");
    }

    #[test]
    fn process_limit_is_opt_in_and_part_of_the_spec() {
        let mut e = env(Engine::Docker);
        let unset = Guest::new(&e).spec().unwrap();
        let args = Guest::new(&e).create_args().unwrap();
        assert!(!args.iter().any(|a| a.starts_with("--pids-limit")));
        e.limits.pids_limit = Some(2048);
        assert!(
            Guest::new(&e)
                .create_args()
                .unwrap()
                .contains(&"--pids-limit=2048".to_string())
        );
        assert_ne!(unset, Guest::new(&e).spec().unwrap());
    }

    #[test]
    fn restricted_profile_drops_every_rule_that_allows_namespaces() {
        let profile = br#"{"defaultAction":"SCMP_ACT_ERRNO","defaultErrnoRet":38,"syscalls":[
            {"names":["read","clone","clone3","unshare"],"action":"SCMP_ACT_ALLOW"},
            {"names":["unshare"],"action":"SCMP_ACT_ALLOW","includes":{"caps":["CAP_SYS_ADMIN"]}},
            {"name":"clone","action":"SCMP_ACT_ALLOW"}]}"#;
        let out: serde_json::Value =
            serde_json::from_slice(&without_namespaces(profile).unwrap()).unwrap();
        assert_eq!(out["defaultErrnoRet"], 38, "the rest is kept");
        let rules = out["syscalls"].as_array().unwrap();
        assert_eq!(rules.len(), 4);
        assert_eq!(rules[0]["names"], serde_json::json!(["read"]));
        let allowed: Vec<_> = rules[1..]
            .iter()
            .filter(|rule| rule["action"] == "SCMP_ACT_ALLOW")
            .collect();
        assert_eq!(allowed.len(), 1);
        assert_eq!(allowed[0]["args"][0]["op"], "SCMP_CMP_MASKED_EQ");
        // Every CLONE_NEW* flag that a mask can test, as in the engines' own profiles.
        assert_eq!(allowed[0]["args"][0]["value"], 0x7e02_0000);
        for wide in [
            r#"{"defaultAction":"SCMP_ACT_ALLOW","syscalls":[]}"#,
            r#"{"defaultAction":"SCMP_ACT_ERRNO"}"#,
            "",
        ] {
            assert!(without_namespaces(wide.as_bytes()).is_err(), "{wide}");
        }
    }

    fn live(path: &std::path::Path) -> Env {
        let mut e = env(Engine::Podman);
        e.config.projects[0].path = path.to_path_buf();
        e.limits.git_guard = true;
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
    #[cfg_attr(target_os = "macos", ignore = "macOS is not a supported host")]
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
        off.limits.git_guard = false;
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
                format!("type=bind,src={src},dst=/workspace/app,nosuid,nodev"),
                format!("type=bind,src={src}/.git,dst=/workspace/app/.git,nosuid,nodev"),
                format!(
                    "type=bind,src={src}/.git/config,dst=/workspace/app/.git/config,nosuid,nodev,readonly"
                ),
                format!(
                    "type=bind,src={src}/.git/hooks,dst=/workspace/app/.git/hooks,nosuid,nodev,readonly"
                ),
            ]
        );
        std::fs::write(root.join(".git/config.worktree"), "").unwrap();
        assert!(mounts(&e).contains(&format!(
            "type=bind,src={src}/.git/config.worktree,dst=/workspace/app/.git/config.worktree,nosuid,nodev,readonly"
        )));
        assert_ne!(before, Guest::new(&e).spec().unwrap());
        // Read-only and copied projects need no guard.
        let mut ro = live(&root);
        ro.config.projects[0].mode = Mode::Readonly;
        assert_eq!(mounts(&ro).len(), 1);
    }

    #[cfg(unix)]
    #[test]
    #[cfg_attr(target_os = "macos", ignore = "macOS is not a supported host")]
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
            "type=bind,src={src}/.git,dst=/workspace/app/.git,nosuid,nodev,readonly"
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
