use crate::engine::{Engine, EngineChoice, Guest, State};
use crate::env::{Client, Config, ConfigMode, Defaults, Env, GUEST_HOME, Harness, Mode, SCHEMA};
use crate::{Error, Result, copy, import, session, ssh, ui};
use clap::{Args, Parser, Subcommand, ValueEnum};
use std::path::{Path, PathBuf};

#[derive(Parser)]
#[command(
    name = "dungeon",
    version,
    about = "Persistent Podman/Docker development guests for coding agents",
    after_help = "Start: `dungeon` opens your harness in the default dungeon (created on first use).\n\
                  `dungeon PATH` opens it in PATH, mounting PATH live after you approve."
)]
struct Cli {
    /// Dungeon name [env: DUNGEON_ENV] [default: default]
    #[arg(
        short = 'd',
        long = "dungeon",
        visible_short_alias = 'e',
        visible_alias = "env",
        value_name = "NAME",
        global = true
    )]
    dungeon: Option<String>,
    /// Stream image build and npm output instead of a progress line (before any
    /// command: `dungeon -v up`)
    #[arg(short, long)]
    verbose: bool,
    /// Harness to open (default: your remembered choice; remembered if none is set)
    #[arg(long, value_enum)]
    harness: Option<Harness>,
    /// Host OpenCode configuration for OpenCode: follow (offer reviewed refreshes),
    /// copy (keep the snapshot), renew (re-review it once) or none
    #[arg(long, value_enum, value_name = "MODE")]
    config: Option<ConfigArg>,
    /// Sign in inside this dungeon (browser: Codex browser OAuth instead of a device code)
    /// or skip setup without changing guest credentials
    #[arg(long, value_enum)]
    auth: Option<Auth>,
    /// Approve mounting PATH as a new live project without prompting
    #[arg(long)]
    yes: bool,
    /// Directory to open; it is shared only when named here (or added with `project add`)
    path: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Cmd>,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Auth {
    Login,
    Browser,
    Skip,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum ConfigArg {
    Follow,
    Copy,
    Renew,
    None,
}

#[derive(Args, Default)]
struct InitArgs {
    /// Container engine; auto prefers a usable rootless Podman, then Docker [env: DUNGEON_ENGINE]
    #[arg(long, value_enum)]
    engine: Option<EngineChoice>,
    /// Live project directory mounted read/write at /workspace/NAME (repeatable)
    #[arg(long = "project", value_name = "PATH")]
    projects: Vec<PathBuf>,
    /// Use a custom image built FROM the Dungeon guest image
    #[arg(long)]
    image: Option<String>,
    /// Host loopback port for guest SSH
    #[arg(long)]
    ssh_port: Option<u16>,
    /// Cap guest processes and threads (default: the engine's own default)
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u32).range(64..))]
    pids_limit: Option<u32>,
    /// Keep live projects' .git/config and .git/hooks read-only in the guest,
    /// for repositories you don't trust (default: off)
    #[arg(long)]
    git_guard: bool,
    /// Experimental: add tmux to the guest image for background sessions (default: off)
    #[arg(long)]
    background: bool,
}

#[derive(Subcommand)]
enum Cmd {
    /// Create an environment configuration (no container is started)
    Init(InitArgs),
    /// Manage live project directories
    #[command(subcommand)]
    Project(ProjectCmd),
    /// Copy reviewed static harness configuration into a read-only guest snapshot
    Import {
        #[arg(value_enum)]
        harness: ImportHarness,
        /// Default: AGENTS.md, agents, commands, skills and themes. Name plugins/tools explicitly
        entries: Vec<String>,
        /// Approve without prompting
        #[arg(long)]
        yes: bool,
        /// Remove the snapshot instead
        #[arg(long, conflicts_with_all = ["entries", "yes"])]
        remove: bool,
    },
    /// Build or pull the image if needed, then create and start the guest
    Up,
    /// Stop the guest (home, logins and files are kept)
    Down {
        /// End running background sessions without prompting
        #[arg(long)]
        yes: bool,
    },
    /// Replace the container with the current configuration; the home volume is kept
    Recreate {
        /// Experimental: switch to a guest image with tmux for background sessions
        /// (`--background=false` switches back)
        #[arg(
            long,
            value_name = "BOOL",
            num_args = 0..=1,
            require_equals = true,
            default_missing_value = "true"
        )]
        background: Option<bool>,
        /// End running background sessions without prompting
        #[arg(long)]
        yes: bool,
    },
    /// Delete the container, home volume (logins, sessions, harnesses) and configuration
    Destroy {
        #[arg(long)]
        yes: bool,
    },
    /// Show state plus connection and authentication guidance
    Status,
    /// List environments
    List,
    /// Open a guest shell
    Shell,
    /// Run a command in the guest
    Exec {
        #[arg(required = true, trailing_var_arg = true, allow_hyphen_values = true)]
        command: Vec<String>,
    },
    /// Run a harness in the guest; arguments after the harness pass through
    Run {
        #[arg(value_enum)]
        harness: Harness,
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Experimental: run harnesses in background sessions that survive a closed terminal
    Session {
        #[command(subcommand)]
        action: Option<SessionCmd>,
    },
    /// Log a harness in inside the guest; credentials stay in the guest home
    Login {
        #[arg(value_enum)]
        harness: Harness,
        /// Use browser OAuth for Codex instead of the default device code
        #[arg(long)]
        browser: bool,
    },
    /// With -d/-e NAME: update that dungeon's selected harnesses. Without: update Dungeon
    Update {
        #[command(subcommand)]
        target: Option<UpdateCmd>,
    },
    /// SSH into the guest (loopback, key-only); extra arguments go to ssh
    Ssh {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Print the private SSH configuration for clients such as VS Code
    SshConfig,
    /// Manage the environment's SSH client keys
    Key {
        #[arg(long)]
        rotate: bool,
        /// Authorize an additional Ed25519 public key, for example for an SSH
        /// GUI client; without FILE.pub, choose one from ~/.ssh
        #[arg(
            long,
            value_name = "FILE.pub",
            num_args = 0..=1,
            conflicts_with_all = ["rotate", "clear_extra"]
        )]
        add: Option<Option<PathBuf>>,
        /// Revoke all additional keys, keeping Dungeon's key
        #[arg(long, conflicts_with = "rotate")]
        clear_extra: bool,
    },
    /// Open a session (ssh, attach) or set up an SSH client (opencode, vscode, info, key)
    Connect {
        #[command(subcommand)]
        to: Option<ConnectCmd>,
    },
    /// Open VS Code Remote SSH in a guest project
    Code {
        /// Guest path (default: the project for the current directory)
        path: Option<String>,
    },
    /// Forward a guest loopback port to host loopback over SSH (foreground)
    #[command(
        after_help = "Example: a service on guest localhost:3000 in the running dungeon `work`:\n\
                      \x20 dungeon -d work tunnel 3000 --local-port 13000\n\
                      Then connect to 127.0.0.1:13000 on the host.\n\n\
                      The host port defaults to the guest port. If it is in use, SSH exits;\n\
                      choose a free --local-port. The guest side connects to localhost, so a\n\
                      service on guest 127.0.0.1 or ::1 works. The tunnel only requests a\n\
                      forward and does not check that the service is ready. Press Ctrl-C to\n\
                      stop. Other local users can reach the host port, so keep the service's\n\
                      own authentication."
    )]
    Tunnel {
        /// Guest port
        port: u16,
        /// Host port (default: same as the guest port)
        #[arg(long)]
        local_port: Option<u16>,
    },
    /// Run OpenCode's server in the guest and attach the host OpenCode UI through an SSH tunnel
    Attach {
        /// Guest server port
        #[arg(long, default_value_t = 4096)]
        port: u16,
    },
}

#[derive(Subcommand)]
enum ProjectCmd {
    /// Add a project directory, live read/write by default (takes effect on `dungeon recreate`)
    Add {
        path: PathBuf,
        /// Guest name under /workspace (default: directory name)
        #[arg(long)]
        name: Option<String>,
        /// Copy the directory once into private storage; the guest writes only the copy
        #[arg(long, conflicts_with = "readonly")]
        copy: bool,
        /// Mount the live directory read-only
        #[arg(long)]
        readonly: bool,
    },
    /// Remove a project by guest name or host path
    Remove {
        project: String,
        /// Required for a copy: delete the copy and any guest changes in it
        #[arg(long)]
        delete_copy: bool,
    },
    /// List projects with their mode
    List,
}

#[derive(Subcommand)]
enum ConnectCmd {
    /// Session: SSH shell in this terminal (same as `ssh`); extra arguments go to ssh
    Ssh {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Session: OpenCode TUI in this terminal, attached over SSH (same as `attach`)
    Attach {
        /// Guest server port
        #[arg(long, default_value_t = 4096)]
        port: u16,
    },
    /// Setup: print an `ssh -F` line to paste into OpenCode Desktop (nothing is registered)
    Opencode,
    /// Setup: open VS Code Remote SSH, or show its setup without `code` (same as `code`)
    Vscode {
        /// Guest path (default: the project for the current directory)
        path: Option<String>,
    },
    /// Setup: show details and an optional alias for other SSH clients
    Info,
    /// Setup (optional): authorize your own Ed25519 key (same as `key --add`)
    Key {
        /// Public key file (default: choose from ~/.ssh)
        #[arg(value_name = "FILE.pub")]
        file: Option<PathBuf>,
    },
}

impl From<Client> for ConnectCmd {
    fn from(client: Client) -> Self {
        match client {
            Client::Opencode => ConnectCmd::Opencode,
            Client::Attach => ConnectCmd::Attach { port: 4096 },
            Client::Vscode => ConnectCmd::Vscode { path: None },
            Client::Ssh => ConnectCmd::Ssh { args: vec![] },
            Client::Info => ConnectCmd::Info,
            Client::Key => ConnectCmd::Key { file: None },
        }
    }
}

/// Menu order: the preferred client from `defaults.json` first.
fn menu_order(preferred: Option<Client>) -> Vec<Client> {
    let mut order: Vec<Client> = Client::ALL.to_vec();
    if let Some(first) = preferred {
        order.retain(|c| *c != first);
        order.insert(0, first);
    }
    order
}

#[derive(Subcommand)]
enum SessionCmd {
    /// Start a harness in a new session; arguments after the harness pass through
    Start {
        #[arg(value_enum)]
        harness: Harness,
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// List running sessions: name, guest directory and age (the default)
    List,
    /// Open a session in this terminal; Ctrl-b then d leaves it running
    Open {
        /// Default: the only running session
        name: Option<String>,
    },
    /// End a session and its agent
    End { name: String },
}

#[derive(Subcommand)]
enum UpdateCmd {
    /// Install or update harnesses in the persistent guest home (default: all)
    Harness {
        #[arg(value_enum)]
        harnesses: Vec<Harness>,
    },
    /// Rebuild (or pull) the image with fresh system packages and recreate the guest
    System {
        /// End running background sessions without prompting
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum ImportHarness {
    Opencode,
}

/// Print the harness names that are not installed in the guest.
const MISSING: &str = r#"for h in "$@"; do command -v "$h" >/dev/null 2>&1 || echo "$h"; done"#;

/// The guest user's own login shell.
const SHELL: &str =
    r#"shell=$(getent passwd "$(id -u)" | cut -d: -f7); exec "${shell:-/bin/sh}" -l"#;

/// Fixed guest probe: installed version and vendor login status by exit code only.
const PROBE: &str = r#"for h in opencode claude codex; do
  if ! command -v "$h" >/dev/null 2>&1; then echo "$h|missing|"; continue; fi
  v=$("$h" --version 2>/dev/null | head -n 1)
  case "$h" in
    claude) if claude auth status >/dev/null 2>&1; then a=yes; else a=no; fi ;;
    codex) if codex login status >/dev/null 2>&1; then a=yes; else a=no; fi ;;
    *) a=unknown ;;
  esac
  echo "$h|$a|$v"
done"#;

#[cfg(unix)]
const SERVE: &str = r#"umask 077
pid="$HOME/.dungeon/opencode-serve.pid"
echo $$ > "$pid"
exec opencode serve --hostname 127.0.0.1 --port "$1""#;
#[cfg(unix)]
const STOP_SERVE: &str = r#"pid="$HOME/.dungeon/opencode-serve.pid"
[ -s "$pid" ] || exit 0
kill "$(cat "$pid")" 2>/dev/null || true
rm -f "$pid""#;

pub(crate) fn run() -> Result<i32> {
    let cli = Cli::parse();
    ui::init(cli.verbose);
    let explicit = cli.dungeon.is_some();
    let name = cli
        .dungeon
        .or_else(|| std::env::var("DUNGEON_ENV").ok())
        .unwrap_or_else(|| "default".into());
    crate::env::validate_name(&name)?;
    let Some(command) = cli.command else {
        return open(
            &name,
            cli.harness,
            cli.config,
            cli.auth,
            cli.path.as_deref(),
            cli.yes,
        );
    };
    if cli.path.is_some()
        || cli.harness.is_some()
        || cli.config.is_some()
        || cli.auth.is_some()
        || cli.yes
    {
        return Err(Error::new(
            "PATH, --harness, --config, --auth and --yes open a harness and cannot be combined with a command",
        ));
    }
    match command {
        Cmd::Update { target: None } if !explicit => crate::update::run(),
        Cmd::Init(args) => init(&name, args),
        Cmd::List => list(),
        Cmd::Connect { to } => connect(&name, to),
        Cmd::Project(cmd) => project(&name, cmd),
        Cmd::Import {
            harness: ImportHarness::Opencode,
            entries,
            yes,
            remove,
        } => {
            let mut env = Env::load(&name)?;
            if remove {
                import::remove(&mut env)?;
            } else {
                import::import(&mut env, &entries, yes)?;
            }
            env.config.opencode_config = Some(if remove {
                ConfigMode::None
            } else {
                ConfigMode::Copy
            });
            env.save()?;
            eprintln!(
                "Apply this configuration with {}.",
                ui::command(&hint(&name, "recreate"))
            );
            Ok(0)
        }
        command => {
            let mut env = Env::load(&name)?;
            if let Cmd::Update {
                target: Some(UpdateCmd::Harness { harnesses }),
            } = &command
                && env.config.select(&or_all(harnesses))
            {
                env.save()?;
            }
            if let Cmd::Login { harness, browser } = command {
                let guest = Guest::new(&env);
                if guest.state()?.0 != State::Running {
                    guest.up()?;
                }
                ensure_installed(&guest, &[harness])?;
                if env.config.select(&[harness]) {
                    env.save()?;
                }
                return guest_login(&mut env, harness, browser);
            }
            if let Cmd::Down { yes }
            | Cmd::Recreate { yes, .. }
            | Cmd::Update {
                target: Some(UpdateCmd::System { yes }),
            } = command
            {
                session::confirm_end(&Guest::new(&env), yes)?;
            }
            if let Cmd::Recreate {
                background: Some(on),
                ..
            } = command
            {
                set_background(&mut env, on)?;
            }
            dispatch(&env, command)
        }
    }
}

/// Switch between the images with and without tmux. The new one is built before
/// anything is saved or the current container is replaced.
fn set_background(env: &mut Env, on: bool) -> Result<()> {
    check_background(on, env.config.image.as_deref())?;
    env.config.background = on;
    let guest = Guest::new(env);
    if env.config.image.is_none() && !guest.image_present()? {
        guest.build_image(false)?;
    }
    env.save()
}

fn check_background(on: bool, image: Option<&str>) -> Result<()> {
    match image {
        Some(image) if on => Err(Error::new(format!(
            "--background changes only the built-in image; install tmux in {image} instead"
        ))),
        _ => Ok(()),
    }
}

fn or_all(harnesses: &[Harness]) -> Vec<Harness> {
    if harnesses.is_empty() {
        Harness::ALL.to_vec()
    } else {
        harnesses.to_vec()
    }
}

/// A command line for this dungeon, with `-d NAME` unless plain `dungeon` selects it.
pub(crate) fn hint(name: &str, rest: &str) -> String {
    let implicit = std::env::var("DUNGEON_ENV").unwrap_or_else(|_| "default".into());
    let line = if name == implicit {
        format!("dungeon {rest}")
    } else {
        format!("dungeon -d {name} {rest}")
    };
    format!("`{}`", line.trim_end())
}

fn dispatch(env: &Env, command: Cmd) -> Result<i32> {
    let guest = Guest::new(env);
    let cwd = std::env::current_dir()
        .ok()
        .and_then(|p| std::fs::canonicalize(p).ok())
        .map(|p| env.guest_cwd(&p))
        .unwrap_or_else(|| GUEST_HOME.into());
    if matches!(
        command,
        Cmd::Shell
            | Cmd::Exec { .. }
            | Cmd::Run { .. }
            | Cmd::Session {
                action: Some(SessionCmd::Start { .. })
            }
            | Cmd::Update {
                target: None | Some(UpdateCmd::Harness { .. })
            }
    ) && guest.state()?.0 != State::Running
    {
        guest.up()?;
    }
    match command {
        Cmd::Up => {
            guest.up()?;
            eprintln!(
                "{} is running. Next: {}.",
                guest.container(),
                hint(&env.name, "status")
            );
            Ok(0)
        }
        Cmd::Down { .. } => {
            if guest.down()? {
                eprintln!(
                    "Stopped {}; home, logins and files are kept.",
                    guest.container()
                );
            } else {
                eprintln!("{} is not running.", guest.container());
            }
            Ok(0)
        }
        Cmd::Recreate { .. } => {
            guest.remove_container()?;
            guest.up()?;
            eprintln!("Recreated {}; the home volume was kept.", guest.container());
            Ok(0)
        }
        Cmd::Destroy { yes } => destroy(&guest, yes),
        Cmd::Status => status(&guest),
        Cmd::Shell => guest.exec(&["sh".into(), "-c".into(), SHELL.into()], &cwd, &[]),
        Cmd::Exec { command } => guest.exec(&command, &cwd, &[]),
        Cmd::Session { action } => match action {
            Some(SessionCmd::Start { harness, args }) => {
                session::start(&guest, harness, &args, &cwd)
            }
            None | Some(SessionCmd::List) => session::list(&guest),
            Some(SessionCmd::Open { name }) => session::open(&guest, name.as_deref()),
            Some(SessionCmd::End { name }) => session::end(&guest, &name),
        },
        Cmd::Run { harness, args } => {
            let mut argv = vec![harness.command().to_string()];
            argv.extend(args);
            let code = guest.exec(&argv, &cwd, &[])?;
            if code == 127 {
                eprintln!(
                    "{} may not be installed: run {}",
                    harness.command(),
                    hint(&env.name, &format!("update harness {}", harness.command()))
                );
            }
            Ok(code)
        }
        Cmd::Login { .. } => unreachable!(),
        Cmd::Update {
            target: Some(UpdateCmd::Harness { harnesses }),
        } => install(&guest, &or_all(&harnesses)),
        Cmd::Update { target: None } => {
            let mut wanted = env.config.harnesses.clone();
            let defaults = Defaults::load()?;
            wanted.extend(defaults.resolve(None).harnesses);
            for project in &env.config.projects {
                wanted.extend(defaults.resolve(Some(&project.path)).harnesses);
            }
            wanted.sort();
            wanted.dedup();
            if wanted.is_empty() {
                return Err(Error::new(format!(
                    "no harness is selected for dungeon {:?} yet; run {}",
                    env.name,
                    hint(&env.name, "update harness [opencode|claude|codex]...")
                )));
            }
            install(&guest, &wanted)
        }
        Cmd::Update {
            target: Some(UpdateCmd::System { .. }),
        } => {
            guest.build_image(true)?;
            if guest.remove_container()? {
                guest.up()?;
                eprintln!(
                    "Recreated {} on the updated image; the home volume was kept.",
                    guest.container()
                );
            }
            Ok(0)
        }
        Cmd::Ssh { args } => {
            require_ssh(env)?;
            ssh::ssh(env, &args)
        }
        Cmd::SshConfig => {
            require_ssh(env)?;
            print!("{}", ssh::render_config(env));
            eprintln!(
                "Written to {}. For VS Code or plain `ssh {}`, add this line near the top\n\
                 of your SSH config, before any Host or Match block:\n  Include {}\n\
                 For a client that uses your own key, run {}.",
                ssh::config_path(env).display(),
                ssh::alias(env),
                crate::env::root()?.join("ssh_config").display(),
                hint(&env.name, "key --add")
            );
            Ok(0)
        }
        Cmd::Key {
            rotate,
            add,
            clear_extra,
        } => {
            if let Some(file) = add {
                let print_own = file.is_some();
                let key = personal_key(env, file)?;
                return add_personal_key(&guest, &key, print_own);
            }
            if rotate {
                ssh::rotate(env)?;
            } else {
                ssh::ensure_key(env)?;
            }
            if clear_extra {
                crate::env::write_private(&env.dir.join("extra_keys"), b"")?;
            }
            if rotate || clear_extra {
                refresh_access(&guest, None)?;
            }
            print_own_key(env);
            Ok(0)
        }
        Cmd::Code { path } => {
            require_ssh(env)?;
            let shared = crate::env::root()?.join("ssh_config");
            let setup = format!(
                "VS Code needs the Remote - SSH extension and one of these (Dungeon edits neither):\n  \
                 add `Include {shared}` near the top of ~/.ssh/config, before any Host block, or\n  \
                 set the Remote.SSH: Config File setting to {shared}\n\
                 then connect to host {}.",
                ssh::alias(env),
                shared = shared.display(),
            );
            if !on_path("code") {
                eprintln!(
                    "VS Code's `code` command is not on PATH, so nothing was opened.\n{setup}"
                );
                return Ok(1);
            }
            let status = std::process::Command::new("code")
                .arg("--remote")
                .arg(format!("ssh-remote+{}", ssh::alias(env)))
                .arg(path.unwrap_or(cwd))
                .status()?;
            eprintln!("{setup}");
            Ok(crate::engine::exit_code(status))
        }
        Cmd::Tunnel { port, local_port } => {
            require_ssh(env)?;
            let local = local_port.unwrap_or(port);
            eprintln!(
                "Requesting SSH forward from host 127.0.0.1:{local} to guest localhost:{port}. Ctrl-C to stop."
            );
            ssh::ssh(
                env,
                &[
                    "-N".into(),
                    "-o".into(),
                    "ExitOnForwardFailure=yes".into(),
                    "-L".into(),
                    format!("127.0.0.1:{local}:localhost:{port}"),
                ],
            )
        }
        Cmd::Attach { port } => attach(&guest, port, &cwd),
        Cmd::Init(_) | Cmd::List | Cmd::Connect { .. } | Cmd::Project(_) | Cmd::Import { .. } => {
            unreachable!()
        }
    }
}

fn exists(name: &str) -> Result<bool> {
    Ok(Env::dir_for(name)?.join("config.json").exists())
}

/// A new, unsaved environment on the selected engine.
fn new_env(
    name: &str,
    engine: Option<EngineChoice>,
    image: Option<String>,
    ssh_port: Option<u16>,
) -> Result<Env> {
    let choice = match engine {
        Some(choice) => choice,
        None => match std::env::var("DUNGEON_ENGINE").ok().as_deref() {
            None | Some("") | Some("auto") => EngineChoice::Auto,
            Some("podman") => EngineChoice::Podman,
            Some("docker") => EngineChoice::Docker,
            Some(other) => return Err(Error::new(format!("unknown DUNGEON_ENGINE {other:?}"))),
        },
    };
    Ok(Env {
        name: name.into(),
        dir: Env::dir_for(name)?,
        config: Config {
            schema: SCHEMA,
            engine: Engine::select(choice)?,
            image,
            ssh_port: match ssh_port {
                Some(port) => port,
                None => crate::env::free_ssh_port()?,
            },
            pids_limit: None,
            git_guard: false,
            background: false,
            projects: vec![],
            opencode_import: vec![],
            opencode_config: Some(ConfigMode::Follow),
            harnesses: vec![],
            auth_setup: vec![],
        },
    })
}

fn created(env: &Env) {
    eprintln!();
    ui::ok(&format!("Created dungeon {:?}", env.name));
    ui::kv("Engine", env.config.engine.program());
    ui::kv("SSH", format!("127.0.0.1:{}", env.config.ssh_port));
    if let Some(limit) = env.config.pids_limit {
        ui::kv("Processes", format!("at most {limit}"));
    }
    if env.config.git_guard {
        ui::kv("Git guard", "live .git/config and hooks read-only");
    }
    if env.config.background {
        ui::kv("Tmux", "added for background sessions (experimental)");
    }
    ui::kv("Config", env.dir.display());
    ui::kv("Image", env.config.image.as_deref().unwrap_or("built in"));
    ui::note(&format!(
        "connect OpenCode Desktop, VS Code or SSH clients with {}",
        ui::command(&hint(&env.name, "connect"))
    ));
}

fn init(name: &str, args: InitArgs) -> Result<i32> {
    create(name, args)?;
    eprintln!(
        "Next: {} (or {}, then {}).",
        ui::command(&hint(name, "")),
        ui::command(&hint(name, "up")),
        ui::command(&hint(name, "login HARNESS"))
    );
    Ok(0)
}

/// Create a dungeon's configuration and key from user defaults; no container.
fn create(name: &str, args: InitArgs) -> Result<()> {
    if exists(name)? {
        return Err(Error::new(format!("dungeon {name:?} already exists")));
    }
    ui::banner();
    let image = match args.image {
        Some(image) => Some(image),
        None => Defaults::load()?.image,
    };
    check_background(args.background, image.as_deref())?;
    let mut env = new_env(name, args.engine, image, args.ssh_port)?;
    env.config.pids_limit = args.pids_limit;
    env.config.git_guard = args.git_guard;
    env.config.background = args.background;
    for path in &args.projects {
        env.add_project(path, None, Mode::Live)?;
    }
    let env = Env::create(name, env.config)?;
    ssh::ensure_key(&env)?;
    created(&env);
    for project in &env.config.projects {
        eprintln!(
            "  {} -> {}",
            project.path.display(),
            Env::guest_path(project)
        );
    }
    Ok(())
}

/// `dungeon [PATH]`: create or reuse the dungeon, mount PATH after approval,
/// apply the OpenCode configuration mode, then open the harness.
fn open(
    name: &str,
    flag: Option<Harness>,
    config: Option<ConfigArg>,
    auth: Option<Auth>,
    path: Option<&Path>,
    yes: bool,
) -> Result<i32> {
    let target = match path {
        Some(path) => {
            let target = std::fs::canonicalize(path).map_err(|e| {
                Error::new(format!(
                    "{}: {e} (not a directory or a dungeon command; see `dungeon --help`)",
                    path.display()
                ))
            })?;
            if !target.is_dir() {
                return Err(Error::new(format!(
                    "{} is not a directory",
                    target.display()
                )));
            }
            Some(target)
        }
        None => None,
    };
    let cwd = std::env::current_dir()
        .ok()
        .and_then(|p| std::fs::canonicalize(p).ok());
    let mut defaults = Defaults::load()?;
    let settings = defaults.resolve(target.as_deref().or(cwd.as_deref()));
    let existed = exists(name)?;
    if !existed {
        ui::banner();
    }
    let harness = match flag.or(settings.harness) {
        Some(harness) => harness,
        None => prompt_harness()?,
    };
    let mut env = if existed {
        Env::load(name)?
    } else {
        new_env(name, None, settings.image.clone(), None)?
    };
    if let Some(image) = settings.image.as_ref().filter(|_| existed)
        && env.config.image.as_ref() != Some(image)
    {
        ui::note(&format!(
            "defaults select image {image}, but dungeon {name:?} keeps {}; an existing dungeon's image never changes.",
            env.config.image.as_deref().unwrap_or("the built-in image")
        ));
    }
    let (state, spec) = if existed {
        Guest::new(&env).state()?
    } else {
        (State::Absent, String::new())
    };
    let mut recreate = false;
    let workdir = match &target {
        Some(target) => match env.mapped(target) {
            Some(dir) => dir,
            None => {
                let project = env.add_project(target, None, Mode::Live)?.clone();
                approve_mount(&env, &project, existed, &state, yes)?;
                recreate = true;
                Env::guest_path(&project)
            }
        },
        None => cwd
            .as_deref()
            .map(|cwd| env.guest_cwd(cwd))
            .unwrap_or_else(|| GUEST_HOME.into()),
    };
    let mut wanted = settings.harnesses;
    wanted.push(harness);
    wanted.sort();
    wanted.dedup();
    env.config.select(&wanted);
    let previous = env.config.config_mode();
    match config {
        Some(ConfigArg::Follow) => env.config.opencode_config = Some(ConfigMode::Follow),
        Some(ConfigArg::Copy) => env.config.opencode_config = Some(ConfigMode::Copy),
        Some(ConfigArg::None) => env.config.opencode_config = Some(ConfigMode::None),
        Some(ConfigArg::Renew) | None => {}
    }
    recreate |= apply_config(&mut env, config, previous, harness)?;
    env.save()?;
    if !existed {
        created(&env);
    }
    if settings.harness.is_none() {
        defaults.harness = Some(harness);
        defaults.save()?;
        ui::note(&format!(
            "Default harness: {}\n  {}",
            harness.command(),
            Defaults::path()?.display()
        ));
    }

    let guest = Guest::new(&env);
    if recreate && state != State::Absent {
        session::confirm_end(&guest, false).map_err(|_| {
            Error::new(format!(
                "background sessions were kept; the change is saved and applies with {}",
                hint(name, "recreate")
            ))
        })?;
        guest.remove_container()?;
        guest.up()?;
        eprintln!("Recreated {}; the home volume was kept.", guest.container());
    } else if state != State::Running || spec != guest.spec()? {
        guest.up()?;
    }
    ensure_installed(&guest, &wanted)?;
    if let Some(choice) = auth_choice(&env, harness, auth)? {
        if choice == Auth::Skip {
            remember_auth(&mut env, harness)?;
        } else {
            let code = guest_login(&mut env, harness, choice == Auth::Browser)?;
            if code != 0 {
                return Ok(code);
            }
        }
    }
    let guest = Guest::new(&env);
    if harness == Harness::Opencode
        && (on_path("npm") || on_path("opencode") || client_path()?.is_file())
    {
        attach(&guest, 4096, &workdir)
    } else {
        guest.exec(&[harness.command().into()], &workdir, &[])
    }
}

fn guest_login(env: &mut Env, harness: Harness, browser: bool) -> Result<i32> {
    let guest = Guest::new(env);
    let device = harness == Harness::Codex && !browser;
    eprintln!();
    if device {
        eprintln!("Open the URL on your host and enter the code shown by Codex.");
    } else {
        eprintln!(
            "Open the sign-in URL on your host.\nDungeon forwards the guest's loopback callback during sign-in."
        );
    }
    ui::login_start(harness.name());
    let code = match harness {
        Harness::Codex if device => guest.exec(
            &["codex".into(), "login".into(), "--device-auth".into()],
            GUEST_HOME,
            &[],
        )?,
        Harness::Codex => ssh::browser_login(&guest, &["codex", "login"])?,
        Harness::Claude => ssh::browser_login(&guest, &["claude", "auth", "login"])?,
        Harness::Opencode => {
            ssh::browser_login(&guest, &["opencode", "auth", "login", "--standalone"])?
        }
    };
    if code == 0 {
        ui::ok(&format!(
            "Signed in to {} in dungeon {:?}.",
            harness.name(),
            env.name
        ));
        remember_auth(env, harness)?;
        return Ok(code);
    }
    ui::failed(&format!("{} sign-in failed (exit {code}).", harness.name()));
    let retry = format!(
        "login {}{}",
        harness.command(),
        if harness == Harness::Codex && browser {
            " --browser"
        } else {
            ""
        }
    );
    eprintln!("Try again: {}", ui::command(&hint(&env.name, &retry)));
    if device {
        eprintln!(
            "If your organisation disables device codes: {}",
            ui::command(&hint(&env.name, "login codex --browser"))
        );
    }
    Ok(code)
}

fn remember_auth(env: &mut Env, harness: Harness) -> Result<()> {
    if !env.config.auth_setup.contains(&harness) {
        env.config.auth_setup.push(harness);
        env.save()?;
    }
    Ok(())
}

fn auth_choice(env: &Env, harness: Harness, flag: Option<Auth>) -> Result<Option<Auth>> {
    use std::io::IsTerminal;
    if flag.is_some() || env.config.auth_setup.contains(&harness) || !std::io::stdin().is_terminal()
    {
        return Ok(flag);
    }
    let codex = harness == Harness::Codex;
    ui::section("Sign in");
    eprintln!(
        "{} in dungeon {:?}\nLogins are saved in the guest home. Host logins are not linked.\n",
        harness.name(),
        env.name
    );
    let number = |n: &str| ui::command(&format!("{n}."));
    if codex {
        eprintln!("  {} Sign in with a device code", number("1"));
        eprintln!("  {} Sign in with a browser", number("2"));
        eprintln!(
            "     {}",
            ui::dim("Use this if your organisation disables device codes.")
        );
    } else {
        eprintln!("  {} Sign in", number("1"));
    }
    let skip = if codex { "3" } else { "2" };
    eprintln!(
        "  {} Skip and keep any existing guest login\n\nSign in later: {}",
        number(skip),
        ui::command(&hint(&env.name, &format!("login {}", harness.command())))
    );
    let choices = if codex {
        "1/2/3, default 3"
    } else {
        "1/2, default 2"
    };
    loop {
        ui::prompt(&format!("Choose [{choices}]: "))?;
        let mut line = String::new();
        if std::io::stdin().read_line(&mut line)? == 0 {
            return Err(Error::new("authentication setup cancelled"));
        }
        if let Some(choice) = auth_answer(line.trim(), codex) {
            return Ok(Some(choice));
        }
    }
}

/// A sign-in menu answer. Codex has device code, browser and skip; the other
/// harnesses have sign in and skip. Enter skips.
fn auth_answer(answer: &str, codex: bool) -> Option<Auth> {
    match (answer, codex) {
        ("1" | "login", _) => Some(Auth::Login),
        ("browser", _) | ("2", true) => Some(Auth::Browser),
        ("" | "skip", _) | ("3", true) | ("2", false) => Some(Auth::Skip),
        _ => None,
    }
}

/// Apply `--config` and the persisted mode; true when the snapshot changed.
fn apply_config(
    env: &mut Env,
    config: Option<ConfigArg>,
    previous: ConfigMode,
    harness: Harness,
) -> Result<bool> {
    match config {
        Some(ConfigArg::Copy | ConfigArg::Renew) => {
            use std::io::IsTerminal;
            if !std::io::stdin().is_terminal() {
                return Err(Error::new(
                    "configuration review requires a terminal; --yes only approves the project mount",
                ));
            }
            let entries = env.config.opencode_import.clone();
            import::import(env, &entries, false)?;
            if config == Some(ConfigArg::Renew) {
                // Renewing from `none` keeps the approved snapshot instead of removing it next launch.
                env.config.opencode_config = Some(match previous {
                    ConfigMode::None => ConfigMode::Copy,
                    mode => mode,
                });
            }
            Ok(true)
        }
        _ if env.config.config_mode() == ConfigMode::None => {
            if env.config.opencode_import.is_empty() {
                return Ok(false);
            }
            import::remove(env)?;
            Ok(true)
        }
        _ if env.config.config_mode() == ConfigMode::Follow && harness == Harness::Opencode => {
            import::refresh(env)
        }
        _ => Ok(false),
    }
}

fn approve_mount(
    env: &Env,
    project: &crate::env::Project,
    existed: bool,
    state: &State,
    yes: bool,
) -> Result<()> {
    eprintln!(
        "Mount {} live (read/write) at {} in dungeon {:?}{}.",
        project.path.display(),
        Env::guest_path(project),
        env.name,
        if existed { "" } else { " (created now)" }
    );
    ui::warn("The guest and its agents can change these files immediately.");
    if *state != State::Absent {
        eprintln!(
            "This recreates container dungeon-{}{}.\n\
             The home volume, logins and harnesses are kept; other changes outside the home are lost.",
            env.name,
            if *state == State::Running {
                ", stopping its shells, harness sessions and servers"
            } else {
                ""
            }
        );
    }
    if !yes && !import::confirm("Type yes to mount it: ")? {
        return Err(Error::new("not approved; nothing changed"));
    }
    Ok(())
}

fn prompt_harness() -> Result<Harness> {
    use std::io::{BufRead, IsTerminal};
    if !std::io::stdin().is_terminal() {
        return Err(Error::new(
            "no default harness yet: rerun with --harness opencode|claude|codex (it is remembered)",
        ));
    }
    ui::section("Harness choice");
    ui::prompt("Default harness to open [opencode, claude, codex]: ")?;
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line)?;
    Harness::from_str(line.trim(), true).map_err(|_| {
        Error::new(format!(
            "unknown harness {:?}; choose opencode, claude or codex",
            line.trim()
        ))
    })
}

fn ensure_installed(guest: &Guest<'_>, wanted: &[Harness]) -> Result<()> {
    let names: Vec<&str> = wanted.iter().map(|h| h.command()).collect();
    let (status, out) = guest.script(MISSING, &names, None, 60)?;
    if !status.success() {
        return Err(Error::new("could not check the guest harnesses"));
    }
    let missing: Vec<Harness> = wanted
        .iter()
        .copied()
        .filter(|h| out.lines().any(|l| l == h.command()))
        .collect();
    if !missing.is_empty() && install(guest, &missing)? != 0 {
        return Err(Error::new("harness installation failed"));
    }
    Ok(())
}

fn install(guest: &Guest<'_>, harnesses: &[Harness]) -> Result<i32> {
    let mut argv: Vec<String> = ["npm", "install", "--global", "--no-fund", "--no-audit"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    argv.extend(harnesses.iter().map(|h| format!("{}@latest", h.package())));
    let names: Vec<&str> = harnesses.iter().map(|h| h.command()).collect();
    let names = names.join(", ");
    ui::section("Harness install");
    let status = ui::run(
        &mut guest.exec_command(&argv, GUEST_HOME)?,
        ui::Task {
            running: &format!("Installing {names} in guest ~/.local"),
            done: &format!("Installed {names} in guest ~/.local"),
            failed: &format!("Could not install {names} in guest ~/.local"),
            output: "Install output:",
            build_steps: false,
        },
    )?;
    Ok(crate::engine::exit_code(status))
}

fn on_path(program: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|paths| {
        std::env::split_paths(&paths).any(|dir| {
            let Ok(meta) = dir.join(program).metadata() else {
                return false;
            };
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                meta.is_file() && meta.permissions().mode() & 0o111 != 0
            }
            #[cfg(not(unix))]
            meta.is_file()
        })
    })
}

fn project(name: &str, cmd: ProjectCmd) -> Result<i32> {
    let mut env = Env::load(name)?;
    match cmd {
        ProjectCmd::Add {
            path,
            name,
            copy,
            readonly,
        } => {
            let mode = match (copy, readonly) {
                (true, _) => Mode::Copy,
                (_, true) => Mode::Readonly,
                _ => Mode::Live,
            };
            let project = env.add_project(&path, name.as_deref(), mode)?.clone();
            if mode == Mode::Copy {
                let target = env.copy_dir(&project);
                let report = copy::copy_project(&project.path, &target)?;
                if let Err(e) = env.save() {
                    let _ = std::fs::remove_dir_all(&target);
                    return Err(e);
                }
                eprintln!(
                    "Copied {} file(s), {} bytes, from {} to {}.",
                    report.files,
                    report.bytes,
                    project.path.display(),
                    target.display()
                );
                for skipped in report.skipped.iter().take(20) {
                    eprintln!("  skipped {skipped}");
                }
                if report.skipped.len() > 20 {
                    eprintln!("  ... and {} more skipped", report.skipped.len() - 20);
                }
                eprintln!(
                    "The copy is never refreshed and nothing is written back to {}.",
                    project.path.display()
                );
            } else {
                env.save()?;
            }
            eprintln!(
                "Added {} ({}) -> {}. Run {} to mount it (home is kept).",
                project.path.display(),
                mode.describe(),
                Env::guest_path(&project),
                hint(&env.name, "recreate")
            );
        }
        ProjectCmd::Remove {
            project,
            delete_copy,
        } => {
            let index = env.find_project(&project)?;
            let found = &env.config.projects[index];
            match (found.mode, delete_copy) {
                (Mode::Copy, false) => {
                    return Err(Error::new(format!(
                        "{} is a copy; guest changes in {} exist nowhere else. Save what you need, then rerun with --delete-copy",
                        found.name,
                        env.copy_dir(found).display()
                    )));
                }
                (Mode::Live | Mode::Readonly, true) => {
                    return Err(Error::new("--delete-copy applies only to copied projects"));
                }
                _ => {}
            }
            let removed = env.config.projects.remove(index);
            env.save()?;
            if removed.mode == Mode::Copy {
                match std::fs::remove_dir_all(env.copy_dir(&removed)) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                    _ => {}
                }
                eprintln!(
                    "Removed copy {} and deleted its data. Run {} to unmount it; {} is untouched.",
                    removed.name,
                    hint(&env.name, "recreate"),
                    removed.path.display()
                );
            } else {
                eprintln!(
                    "Removed {}. Run {} to unmount it; host files are untouched.",
                    removed.path.display(),
                    hint(&env.name, "recreate")
                );
            }
        }
        ProjectCmd::List => {
            for project in &env.config.projects {
                println!(
                    "{}\t{}\t{}",
                    Env::guest_path(project),
                    project.mode.label(),
                    project.path.display()
                );
            }
        }
    }
    Ok(0)
}

fn list() -> Result<i32> {
    for name in crate::env::list()? {
        match Env::load(&name) {
            Ok(env) => {
                let projects: Vec<String> = env
                    .config
                    .projects
                    .iter()
                    .map(|p| format!("{}({})", p.name, p.mode.label()))
                    .collect();
                println!(
                    "{name}\t{}\t127.0.0.1:{}\t{}",
                    env.config.engine.program(),
                    env.config.ssh_port,
                    if projects.is_empty() {
                        "no projects".into()
                    } else {
                        projects.join(" ")
                    }
                )
            }
            Err(e) => println!("{name}\tinvalid: {e}"),
        }
    }
    Ok(0)
}

fn destroy(guest: &Guest<'_>, yes: bool) -> Result<i32> {
    let env = guest.env;
    eprintln!(
        "This deletes container {}, home volume {} (guest logins, sessions, harnesses and home files)\n\
         and {} (configuration and any project copies). Live project directories on the host are not touched.",
        guest.container(),
        guest.volume(),
        env.dir.display()
    );
    session::warn_running(guest)?;
    if !yes && !import::confirm("Type yes to destroy: ")? {
        return Err(Error::new("not confirmed; nothing changed"));
    }
    guest.remove_container()?;
    guest.remove_volume()?;
    std::fs::remove_dir_all(&env.dir)?;
    eprintln!("Destroyed {:?}.", env.name);
    Ok(0)
}

/// Interactive choice among ~/.ssh Ed25519 public keys. Nothing is authorized
/// without an explicit number; Enter or end of input cancels.
fn choose_public_key(name: &str, authorized: &str) -> Result<ssh::PublicKey> {
    use std::io::IsTerminal;
    let add = hint(name, "key --add FILE.pub");
    if !std::io::stdin().is_terminal() {
        return Err(Error::new(format!(
            "choosing a key requires a terminal; run {add}"
        )));
    }
    let dir = crate::env::home()?.join(".ssh");
    let keys = ssh::public_keys(&dir);
    if keys.is_empty() {
        return Err(Error::new(format!(
            "no Ed25519 public key in {}; create one with `ssh-keygen -t ed25519` or run {add}",
            dir.display()
        )));
    }
    ui::section(&format!("Authorize an SSH key for dungeon {name:?}"));
    ui::warn("The key gets the guest account: its logins, credentials and writable projects.");
    for (i, key) in keys.iter().enumerate() {
        let known = authorized.lines().any(|line| line == key.line);
        eprintln!(
            "  {}  {}  {}{}",
            ui::command(&(i + 1).to_string()),
            ui::clean(&key.path.display().to_string()),
            ui::dim(&key.fingerprint),
            if known { "  (already authorized)" } else { "" }
        );
    }
    Ok(keys[choose("Authorize", keys.len(), &[])?].clone())
}

/// Read a menu answer: a number or one of `names` (any case). Invalid answers
/// ask again; Enter or end of input cancels before anything changes.
fn choose(label: &str, count: usize, names: &[&[&str]]) -> Result<usize> {
    let valid = if names.is_empty() {
        format!("1-{count}")
    } else {
        format!("1-{count} or a name")
    };
    loop {
        ui::prompt(&format!("{label} [{valid}, Enter cancels]: "))?;
        let mut line = String::new();
        if std::io::stdin().read_line(&mut line)? == 0 {
            return Err(Error::new("cancelled; nothing changed"));
        }
        match menu_choice(line.trim(), count, names) {
            Some(Some(index)) => return Ok(index),
            Some(None) => return Err(Error::new("cancelled; nothing changed")),
            None => eprintln!(
                "{:?} is not a choice. Enter {valid}, or press Enter to cancel.",
                ui::clean(line.trim())
            ),
        }
    }
}

/// `dungeon connect`: one menu over existing handlers. Destinations that need
/// SSH start an initialized guest with `up`, which never adds mounts or logins.
/// Only the interactive menu may create a missing dungeon, after confirmation.
fn connect(name: &str, to: Option<ConnectCmd>) -> Result<i32> {
    use std::io::IsTerminal;
    let existed = exists(name)?;
    let terminal = std::io::stdin().is_terminal();
    if !existed && (to.is_some() || !terminal) {
        return Err(Error::new(format!(
            "dungeon {name:?} does not exist; run {} on a terminal to create it, or {}",
            hint(name, "connect"),
            hint(name, "init")
        )));
    }
    let to = match to {
        Some(to) => to,
        None if !terminal => {
            return Err(Error::new(format!(
                "choose a destination: {} (see `dungeon connect --help`)",
                hint(name, "connect ssh|attach|opencode|vscode|info|key")
            )));
        }
        None => {
            let cwd = std::env::current_dir().ok();
            let preferred = Defaults::load()?.resolve(cwd.as_deref()).connect;
            let order = menu_order(preferred);
            ui::section(&format!("Connect to dungeon {name:?}"));
            let mut heading = "";
            for (i, client) in order.iter().enumerate() {
                let group = if i == 0 && preferred == Some(*client) {
                    "Preferred"
                } else if client.is_session() {
                    "Open a session now"
                } else {
                    "Set up an SSH client (Dungeon's key by default)"
                };
                if group != heading {
                    eprintln!("{}", ui::dim(group));
                    heading = group;
                }
                eprintln!(
                    "  {}  {:<10}{}",
                    ui::command(&(i + 1).to_string()),
                    client.name(),
                    client.label()
                );
            }
            let names: Vec<&[&str]> = order.iter().map(|c| c.names()).collect();
            ConnectCmd::from(order[choose("Connect", order.len(), &names)?])
        }
    };
    // The personal key is picked before anything is created and kept as
    // validated, so the file is not reopened after confirmation.
    let mut selected = None;
    if !existed {
        match &to {
            ConnectCmd::Attach { .. } => {
                return Err(Error::new(format!(
                    "the OpenCode TUI needs OpenCode in the guest; create the dungeon with {} instead",
                    hint(name, "--harness opencode")
                )));
            }
            ConnectCmd::Key { file: None } => selected = Some(choose_public_key(name, "")?),
            _ => {}
        }
        eprintln!(
            "\nDungeon {name:?} does not exist yet. Creating it shares no host projects,\n\
             signs in to nothing and makes a new SSH key for it. ~/.ssh is not changed."
        );
        if !import::confirm(&format!("Type yes to create dungeon {name:?}: "))? {
            return Err(Error::new("cancelled; nothing changed"));
        }
        create(name, InitArgs::default())?;
    }
    let env = Env::load(name)?;
    let env = &env;
    let guest = Guest::new(env);
    if !matches!(to, ConnectCmd::Key { .. } | ConnectCmd::Attach { .. })
        && guest.state()?.0 != State::Running
    {
        guest.up()?;
    }
    match to {
        ConnectCmd::Opencode => {
            let info = hint(&env.name, "connect info");
            // Only the command goes to stdout, so it can be piped to a clipboard tool.
            let Some(config) = shell_path(&ssh::config_path(env)) else {
                eprintln!(
                    "The SSH config path cannot be pasted as one command; use {info} for the fields."
                );
                return Ok(1);
            };
            {
                use std::io::Write;
                let mut out = std::io::stdout().lock();
                writeln!(out, "ssh -F {config} {}", ssh::alias(env))?;
                out.flush()?;
            }
            ui::section("OpenCode Desktop: Add SSH server");
            eprintln!(
                "Paste the line above into \"Host or SSH command\". Server name (optional): {}\n\
                 It uses Dungeon's key and pinned host key for this dungeon, with no SSH agent.\n\
                 If the client rejects -F, use {info} for the fields or an SSH config alias.",
                ssh::alias(env)
            );
            Ok(0)
        }
        ConnectCmd::Info => {
            client_details(env, "SSH details", &ssh::key_path(env), false);
            eprintln!(
                "\nOptional alias `{alias}` (Dungeon never edits ~/.ssh):\n  \
                 add `Include {}` near the top of ~/.ssh/config (before any Host block),\n  \
                 then run `ssh {alias}`,\n  \
                 or without it: ssh -F {} {alias}",
                crate::env::root()?.join("ssh_config").display(),
                shell_word(&ssh::config_path(env).display().to_string()),
                alias = ssh::alias(env),
            );
            customize(env);
            Ok(0)
        }
        ConnectCmd::Attach { port } => dispatch(env, Cmd::Attach { port }),
        ConnectCmd::Vscode { path } => dispatch(env, Cmd::Code { path }),
        ConnectCmd::Ssh { args } => dispatch(env, Cmd::Ssh { args }),
        ConnectCmd::Key { file } => {
            let print_own = file.is_some();
            let key = match selected {
                Some(key) => key,
                None => personal_key(env, file)?,
            };
            add_personal_key(&guest, &key, print_own)
        }
    }
}

/// A validated personal key: the named file, or a choice from ~/.ssh.
fn personal_key(env: &Env, file: Option<PathBuf>) -> Result<ssh::PublicKey> {
    match file {
        Some(path) => ssh::read_public_key(&path),
        None => choose_public_key(&env.name, &ssh::extra_keys(env)?),
    }
}

/// Store an already validated personal key and apply it: `ssh-copy-id` or the
/// engine on a running guest, otherwise the next `up`. `print_own` keeps the
/// script-facing stdout lines for Dungeon's own key.
fn add_personal_key(guest: &Guest<'_>, key: &ssh::PublicKey, print_own: bool) -> Result<i32> {
    let env = guest.env;
    ssh::ensure_key(env)?;
    if !ssh::authorize(env, key)? {
        eprintln!("Key {} is already authorized.", key.fingerprint);
    }
    refresh_access(guest, Some(key))?;
    if print_own {
        print_own_key(env);
    }
    client_details(
        env,
        "Connect an SSH client with this key",
        &key.path.with_extension(""),
        true,
    );
    Ok(0)
}

/// Apply stored SSH access now on a running guest, or report the next `up`.
fn refresh_access(guest: &Guest<'_>, added: Option<&ssh::PublicKey>) -> Result<()> {
    if guest.state()?.0 != State::Running {
        eprintln!(
            "SSH access will be updated on the next {}.",
            hint(&guest.env.name, "up")
        );
        return Ok(());
    }
    match added {
        Some(key) if ssh::copy_id(guest, key)? => {
            eprintln!("The running guest accepts key {}.", key.fingerprint);
        }
        _ => {
            if added.is_some() && ui::verbose() {
                eprintln!("ssh-copy-id was not used; installing through the engine.");
            }
            ssh::install_access(guest)?;
            eprintln!("Updated guest SSH access.");
        }
    }
    Ok(())
}

/// Dungeon's own key path and fingerprint on stdout, read by scripts.
fn print_own_key(env: &Env) {
    println!("{}", ssh::key_path(env).display());
    if let Some(fingerprint) = ssh::fingerprint(env) {
        println!("{fingerprint}");
    }
}

/// None: ask again. Some(None): cancel. Some(Some(i)): zero-based choice.
fn menu_choice(answer: &str, count: usize, names: &[&[&str]]) -> Option<Option<usize>> {
    if answer.is_empty() {
        return Some(None);
    }
    let named = |accepted: &&[&str]| accepted.iter().any(|n| n.eq_ignore_ascii_case(answer));
    if let Some(index) = names.iter().position(named) {
        return Some(Some(index));
    }
    match answer.parse::<usize>() {
        Ok(n) if (1..=count).contains(&n) => Some(Some(n - 1)),
        _ => None,
    }
}

/// Copyable connection fields. `private` is Dungeon's generated key or, with
/// `own`, the private key inferred from a selected `.pub`; neither is read.
fn client_details(env: &Env, title: &str, private: &Path, own: bool) {
    let pin = ssh::host_fingerprint(env);
    let test = match (own, &pin) {
        (false, _) => hint(&env.name, "connect ssh"),
        (true, None) => format!("available after {}", hint(&env.name, "up")),
        (true, Some(_)) => test_command(env.config.ssh_port, private, &ssh::known_hosts(env))
            .unwrap_or_else(|| "omitted: the key path cannot be shown as a shell word".into()),
    };
    let key = ui::clean(&private.display().to_string());
    ui::section(title);
    for (label, value) in [
        ("Host", "127.0.0.1".to_string()),
        ("Port", env.config.ssh_port.to_string()),
        ("User", "dungeon".to_string()),
        (
            "Key file",
            if own {
                format!("{key} (inferred from the .pub name)")
            } else {
                key
            },
        ),
        (
            "Host key",
            pin.unwrap_or_else(|| format!("pinned on the next {}", hint(&env.name, "up"))),
        ),
        ("Test", test),
    ] {
        eprintln!("  {}  {value}", ui::dim(&format!("{label:<8}")));
    }
    if own {
        eprintln!(
            "Optional alias and SSH config: {}.",
            hint(&env.name, "connect info")
        );
    }
}

fn customize(env: &Env) {
    eprintln!(
        "Optional: use your own SSH key instead with {}.",
        hint(&env.name, "connect key")
    );
}

/// A copyable login check that uses only the selected identity and Dungeon's
/// pinned host key: no host SSH config, agent or other identities. None when a
/// path is not UTF-8 or contains control characters.
fn test_command(port: u16, identity: &Path, known_hosts: &Path) -> Option<String> {
    Some(format!(
        "ssh -F /dev/null -o IdentitiesOnly=yes -o IdentityAgent=none \
         -o StrictHostKeyChecking=yes -o UserKnownHostsFile={} -p {port} -i {} dungeon@127.0.0.1",
        shell_path(known_hosts)?,
        shell_path(identity)?
    ))
}

/// A path as one shell word; None when it is not UTF-8 or has control characters.
fn shell_path(path: &Path) -> Option<String> {
    path.to_str()
        .filter(|text| !text.chars().any(char::is_control))
        .map(shell_word)
}

fn shell_word(text: &str) -> String {
    if !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-+@~".contains(c))
    {
        text.to_string()
    } else {
        format!("'{}'", text.replace('\'', r"'\''"))
    }
}

fn require_ssh(env: &Env) -> Result<()> {
    if !ssh::config_path(env).exists() {
        return Err(Error::new(format!(
            "SSH is configured by {}; run it first",
            hint(&env.name, "up")
        )));
    }
    Ok(())
}

fn status(guest: &Guest<'_>) -> Result<i32> {
    let env = guest.env;
    let (state, spec) = guest.state()?;
    let drift = state != State::Absent && spec != guest.spec()?;
    let state_text = match &state {
        State::Absent => format!("absent (run {})", hint(&env.name, "up")),
        State::Running => "running".into(),
        State::Stopped => format!("stopped (run {})", hint(&env.name, "up")),
        State::Other(s) => s.clone(),
    };
    println!("Environment  {} ({})", env.name, env.dir.display());
    println!("Engine       {}", env.config.engine.program());
    let image = guest.image()?;
    let present = if guest.image_present()? {
        "present"
    } else {
        "built on next up"
    };
    println!("Image        {image} ({present})");
    println!("Container    {} {state_text}", guest.container());
    if drift {
        println!(
            "             configuration changed: run {} (home is kept)",
            hint(&env.name, "recreate")
        );
    }
    let volume = if guest.volume_present()? {
        "present"
    } else {
        "created on next up"
    };
    println!("Home         {} -> {GUEST_HOME} ({volume})", guest.volume());
    if env.config.projects.is_empty() {
        println!(
            "Projects     none (open one with {})",
            hint(&env.name, "PATH")
        );
    }
    for (i, project) in env.config.projects.iter().enumerate() {
        let label = if i == 0 { "Projects" } else { "" };
        let source = if project.mode == Mode::Copy {
            format!(
                "{} (copied from {})",
                env.copy_dir(project).display(),
                project.path.display()
            )
        } else {
            project.path.display().to_string()
        };
        println!(
            "{label:<12} {source} -> {} ({})",
            Env::guest_path(project),
            project.mode.describe()
        );
    }
    let imported = if env.config.opencode_import.is_empty() {
        "no snapshot".into()
    } else {
        format!(
            "{} (read-only snapshot)",
            env.config.opencode_import.join(", ")
        )
    };
    println!(
        "OpenCode cfg {}: {imported}",
        env.config.config_mode().label()
    );
    session::status(guest, &state);
    let fingerprint = ssh::fingerprint(env).unwrap_or_else(|| "no key yet".into());
    let extra = ssh::extra_keys(env)?.lines().count();
    println!(
        "SSH          127.0.0.1:{} key-only, {fingerprint}, {extra} additional keys",
        env.config.ssh_port
    );
    if state != State::Running {
        return Ok(0);
    }
    let reachable = ssh::config_path(env).exists() && ssh::reachable(env);
    if reachable {
        println!(
            "             reachable: {}, {}, {}",
            hint(&env.name, "connect"),
            hint(&env.name, "ssh"),
            hint(&env.name, "tunnel PORT")
        );
    } else {
        println!(
            "             not reachable with this key: run {} to reinstall access",
            hint(&env.name, "up")
        );
    }
    let probe = guest
        .script(PROBE, &[], None, 60)
        .ok()
        .map(|(_, out)| out)
        .unwrap_or_default();
    for (i, harness) in Harness::ALL.iter().enumerate() {
        let label = if i == 0 { "Harnesses" } else { "" };
        let line = probe
            .lines()
            .find(|l| l.starts_with(&format!("{}|", harness.command())))
            .unwrap_or("");
        let mut parts = line.splitn(3, '|').skip(1);
        let (auth, version) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
        let version: String = version
            .chars()
            .filter(|c| c.is_ascii_graphic() || *c == ' ')
            .take(60)
            .collect();
        let name = harness.command();
        let login = hint(&env.name, &format!("login {name}"));
        let text = match auth {
            "missing" | "" => format!(
                "not installed: {}",
                hint(&env.name, &format!("update harness {name}"))
            ),
            "yes" => format!("{version}, logged in"),
            "no" => format!("{version}, not logged in: {login}"),
            _ => format!("{version}, login with {login} or /connect in the TUI"),
        };
        println!("{label:<12} {name}: {text}");
    }
    Ok(0)
}

fn client_path() -> Result<PathBuf> {
    Ok(crate::env::root()?.join("client/bin/opencode"))
}

#[cfg(unix)]
fn client_version(path: &Path) -> Option<String> {
    let out = std::process::Command::new(path)
        .arg("--version")
        .output()
        .ok()?;
    let version = version_number(std::str::from_utf8(&out.stdout).ok()?);
    (out.status.success() && !version.is_empty()).then(|| version.to_owned())
}

#[cfg(unix)]
fn attach_client(guest_version: &str) -> Result<(PathBuf, String)> {
    let client = client_path()?;
    if let Some(version) = client_version(&client)
        && version == guest_version
    {
        return Ok((client, version));
    }
    if !on_path("npm") {
        let path = PathBuf::from("opencode");
        let version = client_version(&path)
            .ok_or_else(|| Error::new("attach requires npm or a local OpenCode client"))?;
        return Ok((path, version));
    }
    // Neither the package spec nor npm's working directory comes from the guest or project.
    let prefix = crate::env::root()?.join("client");
    crate::env::private_dir(&prefix)?;
    let package = format!("{}@latest", Harness::Opencode.package());
    ui::section("Launch");
    let status = ui::run(
        std::process::Command::new("npm")
            .current_dir(&prefix)
            .args(["install", "--global", "--prefix"])
            .arg(&prefix)
            .args(["--no-fund", "--no-audit", &package]),
        ui::Task {
            running: "Installing private OpenCode client on host",
            done: "Installed private OpenCode client on host",
            failed: "Could not install the private OpenCode client on host",
            output: "Install output:",
            build_steps: false,
        },
    )?;
    if !status.success() {
        return Err(Error::new(
            "could not install the stable OpenCode client; use `dungeon run opencode` for the guest CLI",
        ));
    }
    let version = client_version(&client)
        .ok_or_else(|| Error::new("installed OpenCode client failed its version check"))?;
    Ok((client, version))
}

#[cfg(unix)]
fn attach(guest: &Guest<'_>, port: u16, workdir: &str) -> Result<i32> {
    use std::io::Read;
    let env = guest.env;
    guest.up()?;
    let (_, guest_version) =
        guest.script("opencode --version 2>/dev/null | head -n 1", &[], None, 60)?;
    let guest_version = guest_version.trim();
    if guest_version.is_empty() {
        return Err(Error::new(format!(
            "guest OpenCode is not installed: run {} (or open it with {})",
            hint(&env.name, "update harness opencode"),
            hint(&env.name, "--harness opencode")
        )));
    }
    let (client, host_version) = attach_client(version_number(guest_version))?;
    if version_number(guest_version) != host_version {
        ui::warn(&format!(
            "host OpenCode {host_version} and guest {guest_version} differ; update one if attachment fails"
        ));
    }
    let mut random = [0u8; 24];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut random)?;
    let password = data_encoding::HEXLOWER.encode(&random);
    let port_text = port.to_string();
    let _ = guest.script(STOP_SERVE, &[], None, 30);
    guest.spawn_detached(
        SERVE,
        &[&port_text],
        &[("OPENCODE_SERVER_PASSWORD", &password)],
        workdir,
    )?;
    let local = std::net::TcpListener::bind(("127.0.0.1", 0))?
        .local_addr()?
        .port();
    let mut tunnel = ssh::command(env);
    tunnel
        .args([
            "-N",
            "-o",
            "ExitOnForwardFailure=yes",
            "-o",
            "BatchMode=yes",
            "-L",
        ])
        .arg(format!("127.0.0.1:{local}:127.0.0.1:{port}"))
        .arg(ssh::alias(env))
        .stderr(std::process::Stdio::null());
    std::os::unix::process::CommandExt::process_group(&mut tunnel, 0);
    let mut tunnel = tunnel.spawn()?;
    let url = format!("http://127.0.0.1:{local}");
    let result = (|| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while !server_ready(local, &password) {
            if tunnel.try_wait()?.is_some() {
                return Err(Error::new(format!(
                    "SSH tunnel exited; check {}",
                    hint(&env.name, "status")
                )));
            }
            if std::time::Instant::now() >= deadline {
                return Err(Error::new("guest OpenCode server did not become ready"));
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
        ui::ok(&format!("Attached to guest OpenCode at {url}"));
        eprintln!("  {}", ui::dim("Password-protected, host loopback only."));
        ignore_interrupts();
        let status = std::process::Command::new(&client)
            .args(["--server", &url])
            .env("OPENCODE_PASSWORD", &password)
            .status()?;
        Ok(crate::engine::exit_code(status))
    })();
    let _ = tunnel.kill();
    let _ = tunnel.wait();
    if guest.script(STOP_SERVE, &[], None, 30).is_err() {
        ui::warn(&format!(
            "could not confirm the guest OpenCode server stopped; {} stops everything",
            hint(&env.name, "down")
        ));
    }
    result
}

/// `opencode v2.6.3` and `2.6.3` both compare as `2.6.3`.
#[cfg(unix)]
fn version_number(text: &str) -> &str {
    text.split_whitespace()
        .last()
        .unwrap_or_default()
        .trim_start_matches('v')
}

#[cfg(not(unix))]
fn attach(_: &Guest<'_>, _: u16, _: &str) -> Result<i32> {
    Err(Error::new("attach is supported on Linux hosts only"))
}

/// True once the authenticated OpenCode API answers through the tunnel.
#[cfg(unix)]
fn server_ready(port: u16, password: &str) -> bool {
    use std::io::{Read, Write};
    let Ok(mut stream) = std::net::TcpStream::connect(("127.0.0.1", port)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(2)));
    let auth = data_encoding::BASE64.encode(format!("opencode:{password}").as_bytes());
    let request = format!(
        "GET /api/info HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Basic {auth}\r\nConnection: close\r\n\r\n"
    );
    let mut head = [0u8; 12];
    stream.write_all(request.as_bytes()).is_ok()
        && stream.read_exact(&mut head).is_ok()
        && head.starts_with(b"HTTP/1.1 200")
}

/// Let the foreground client receive Ctrl-C while Dungeon survives to clean up.
#[cfg(unix)]
fn ignore_interrupts() {
    extern "C" fn noop(_: libc::c_int) {}
    // SAFETY: installs an async-signal-safe empty handler; children reset it on exec.
    unsafe {
        libc::signal(libc::SIGINT, noop as *const () as libc::sighandler_t);
    }
}

#[cfg(all(test, unix))]
mod tests {
    #[test]
    fn menu_choice_needs_an_explicit_number_and_enter_cancels() {
        use super::{Client, menu_choice, menu_order};
        assert_eq!(menu_choice("", 2, &[]), Some(None));
        assert_eq!(menu_choice("1", 2, &[]), Some(Some(0)));
        assert_eq!(menu_choice("2", 2, &[]), Some(Some(1)));
        for retry in ["0", "3", "y", "yes", "-1", "1 2"] {
            assert_eq!(menu_choice(retry, 2, &[]), None, "{retry}");
        }
        let names: [&[&str]; 2] = [&["ssh"], &["attach", "tui"]];
        assert_eq!(menu_choice("SSH", 2, &names), Some(Some(0)));
        assert_eq!(menu_choice("TUI", 2, &names), Some(Some(1)));
        assert_eq!(menu_choice("code", 2, &names), None);
        let sessions: Vec<Client> = Client::ALL.into_iter().filter(|c| c.is_session()).collect();
        assert_eq!(
            sessions,
            [Client::Ssh, Client::Attach],
            "sessions listed first"
        );
        assert_eq!(menu_order(None), Client::ALL);
        assert_eq!(menu_order(None)[0], Client::Ssh, "no-setup route first");
        let preferred = menu_order(Some(Client::Vscode));
        assert_eq!(preferred[0], Client::Vscode);
        assert_eq!(preferred.len(), Client::ALL.len());
        assert_eq!(
            super::shell_word("/home/me/.ssh/id_ed25519"),
            "/home/me/.ssh/id_ed25519"
        );
        assert_eq!(
            super::shell_word("/home/me/my key's"),
            r"'/home/me/my key'\''s'"
        );
        let known = std::path::Path::new("/cfg/known_hosts");
        let test = super::test_command(42000, std::path::Path::new("/k/my key"), known).unwrap();
        assert_eq!(
            test,
            "ssh -F /dev/null -o IdentitiesOnly=yes -o IdentityAgent=none \
             -o StrictHostKeyChecking=yes -o UserKnownHostsFile=/cfg/known_hosts \
             -p 42000 -i '/k/my key' dungeon@127.0.0.1"
        );
        assert!(super::test_command(1, std::path::Path::new("/k/a\nb"), known).is_none());
        let config = std::path::Path::new("/home/me/my cfg/envs/w/ssh_config");
        assert_eq!(
            super::shell_path(config).unwrap(),
            "'/home/me/my cfg/envs/w/ssh_config'"
        );
        assert!(super::shell_path(std::path::Path::new("/a/\x1b[31m")).is_none());
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            let lossy = std::ffi::OsStr::from_bytes(b"/k/\xff");
            assert!(super::test_command(1, std::path::Path::new(lossy), known).is_none());
        }
    }

    #[test]
    fn sign_in_answers_follow_the_menu_shown_for_the_harness() {
        use super::{Auth, auth_answer};
        for (answer, codex, other) in [
            ("1", Some(Auth::Login), Some(Auth::Login)),
            ("2", Some(Auth::Browser), Some(Auth::Skip)),
            ("3", Some(Auth::Skip), None),
            ("", Some(Auth::Skip), Some(Auth::Skip)),
            ("browser", Some(Auth::Browser), Some(Auth::Browser)),
            ("yes", None, None),
        ] {
            assert!(auth_answer(answer, true) == codex, "codex {answer:?}");
            assert!(auth_answer(answer, false) == other, "other {answer:?}");
        }
    }

    #[test]
    fn opencode_versions_normalize() {
        assert_eq!(super::version_number("opencode v2.6.3\n"), "2.6.3");
        assert_eq!(super::version_number("2.6.3"), "2.6.3");
        assert_ne!(super::version_number("opencode v2.5.1"), "2.6.3");
    }
}
