use crate::engine::{Engine, EngineChoice, Guest, State};
use crate::env::{Config, ConfigMode, Defaults, Env, GUEST_HOME, Harness, Mode, SCHEMA};
use crate::{Error, Result, copy, import, ssh, ui};
use clap::{Parser, Subcommand, ValueEnum};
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

#[derive(Subcommand)]
enum Cmd {
    /// Create an environment configuration (no container is started)
    Init {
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
    },
    /// Manage project and read-only data directories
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
    Down,
    /// Replace the container with the current configuration; the home volume is kept
    Recreate,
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
        /// Authorize an additional Ed25519 public key
        #[arg(long, conflicts_with_all = ["rotate", "clear_extra"])]
        add: Option<PathBuf>,
        /// Revoke all additional keys, keeping Dungeon's key
        #[arg(long, conflicts_with = "rotate")]
        clear_extra: bool,
    },
    /// Open VS Code Remote SSH in a guest project
    Code {
        /// Guest path (default: the project for the current directory)
        path: Option<String>,
    },
    /// Forward a guest loopback port to host loopback over SSH (foreground)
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
        #[arg(long, conflicts_with_all = ["readonly", "data"])]
        copy: bool,
        /// Mount the live directory read-only
        #[arg(long, conflicts_with = "data")]
        readonly: bool,
        /// Share a host data directory read-only at /data/NAME; it may be one app's
        /// directory inside ~/.config, ~/.local/share, ~/.cache or ~/Library
        #[arg(long)]
        data: bool,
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
enum UpdateCmd {
    /// Install or update harnesses in the persistent guest home (default: all)
    Harness {
        #[arg(value_enum)]
        harnesses: Vec<Harness>,
    },
    /// Rebuild (or pull) the image with fresh system packages and recreate the guest
    System,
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
        Cmd::Init {
            engine,
            projects,
            image,
            ssh_port,
        } => init(&name, engine, projects, image, ssh_port),
        Cmd::List => list(),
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
            dispatch(&env, command)
        }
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
        Cmd::Down => {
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
        Cmd::Recreate => {
            guest.remove_container()?;
            guest.up()?;
            eprintln!("Recreated {}; the home volume was kept.", guest.container());
            Ok(0)
        }
        Cmd::Destroy { yes } => destroy(&guest, yes),
        Cmd::Status => status(&guest),
        Cmd::Shell => guest.exec(&["sh".into(), "-c".into(), SHELL.into()], &cwd, &[]),
        Cmd::Exec { command } => guest.exec(&command, &cwd, &[]),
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
            target: Some(UpdateCmd::System),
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
                "Written to {}. For VS Code or plain `ssh {}`, add this line to your SSH config:\n  Include {}",
                ssh::config_path(env).display(),
                ssh::alias(env),
                crate::env::root()?.join("ssh_config").display()
            );
            Ok(0)
        }
        Cmd::Key {
            rotate,
            add,
            clear_extra,
        } => {
            if rotate {
                ssh::rotate(env)?;
            } else {
                ssh::ensure_key(env)?;
            }
            if let Some(path) = &add {
                ssh::add_key(env, path)?;
            } else if clear_extra {
                crate::env::write_private(&env.dir.join("extra_keys"), b"")?;
            }
            if rotate || add.is_some() || clear_extra {
                if guest.state()?.0 == State::Running {
                    ssh::install_access(&guest)?;
                    eprintln!("Updated guest SSH access.");
                } else {
                    eprintln!(
                        "SSH access will be updated on the next {}.",
                        hint(&env.name, "up")
                    );
                }
            }
            println!("{}", ssh::key_path(env).display());
            if let Some(fingerprint) = ssh::fingerprint(env) {
                println!("{fingerprint}");
            }
            Ok(0)
        }
        Cmd::Code { path } => {
            require_ssh(env)?;
            let target = path.unwrap_or(cwd);
            let status = std::process::Command::new("code")
                .arg("--remote")
                .arg(format!("ssh-remote+{}", ssh::alias(env)))
                .arg(&target)
                .status()
                .map_err(|e| Error::new(format!("VS Code `code` command is required: {e}")))?;
            eprintln!(
                "VS Code resolves {} through your SSH config; it needs `Include {}` (see {}).",
                ssh::alias(env),
                crate::env::root()?.join("ssh_config").display(),
                hint(&env.name, "ssh-config")
            );
            Ok(crate::engine::exit_code(status))
        }
        Cmd::Tunnel { port, local_port } => {
            require_ssh(env)?;
            let local = local_port.unwrap_or(port);
            eprintln!(
                "Forwarding http://127.0.0.1:{local} -> guest 127.0.0.1:{port}. Ctrl-C to stop."
            );
            ssh::ssh(
                env,
                &[
                    "-N".into(),
                    "-o".into(),
                    "ExitOnForwardFailure=yes".into(),
                    "-L".into(),
                    format!("127.0.0.1:{local}:127.0.0.1:{port}"),
                ],
            )
        }
        Cmd::Attach { port } => attach(&guest, port, &cwd),
        Cmd::Init { .. } | Cmd::List | Cmd::Project(_) | Cmd::Import { .. } => unreachable!(),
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
    ui::kv("Config", env.dir.display());
    ui::kv("Image", env.config.image.as_deref().unwrap_or("built in"));
}

fn init(
    name: &str,
    engine: Option<EngineChoice>,
    projects: Vec<PathBuf>,
    image: Option<String>,
    ssh_port: Option<u16>,
) -> Result<i32> {
    if exists(name)? {
        return Err(Error::new(format!("dungeon {name:?} already exists")));
    }
    ui::banner();
    let image = match image {
        Some(image) => Some(image),
        None => Defaults::load()?.image,
    };
    let mut env = new_env(name, engine, image, ssh_port)?;
    for path in &projects {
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
    eprintln!(
        "Next: {} (or {}, then {}).",
        ui::command(&hint(name, "")),
        ui::command(&hint(name, "up")),
        ui::command(&hint(name, "login HARNESS"))
    );
    Ok(0)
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
            data,
        } => {
            let mode = match (copy, readonly, data) {
                (true, _, _) => Mode::Copy,
                (_, true, _) => Mode::Readonly,
                (_, _, true) => Mode::Data,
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
            if mode == Mode::Data {
                eprintln!(
                    "Anything in the guest can read all of {}, including any tokens an app keeps there, \
                     and outbound network access is unrestricted.",
                    project.path.display()
                );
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
                (Mode::Live | Mode::Readonly | Mode::Data, true) => {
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
    if !yes && !import::confirm("Type yes to destroy: ")? {
        return Err(Error::new("not confirmed; nothing changed"));
    }
    guest.remove_container()?;
    guest.remove_volume()?;
    std::fs::remove_dir_all(&env.dir)?;
    eprintln!("Destroyed {:?}.", env.name);
    Ok(0)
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
            hint(&env.name, "ssh"),
            hint(&env.name, "code"),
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
            "guest OpenCode is not installed: run {}",
            hint(&env.name, "update harness opencode")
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
