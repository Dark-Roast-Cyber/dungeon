use crate::engine::{Engine, EngineChoice, Guest, State};
use crate::env::{Client, Config, ConfigMode, Defaults, Env, Harness, Mode, SCHEMA, guest_home};
use crate::{Error, Result, copy, import, ssh, ui};
use clap::{CommandFactory, FromArgMatches, Parser, Subcommand, ValueEnum};
use clap_complete::engine::{ArgValueCandidates, CompletionCandidate};
use std::path::{Path, PathBuf};

/// The everyday commands. `dungeon help --all` lists everything.
const HELP: &str = "\
A persistent container for your coding agents

Usage: dungeon [PATH]        open your agent, here or in PATH

  share PATH     share a folder with the dungeon (--read-only to protect it)
  unshare PATH   stop sharing it
  connect        use it from desktop apps, VS Code or another computer
  status         what is running, shared and signed in
  reload         apply changed settings
  update         update the agents and the system
  stop           stop it; everything is kept

Safe mode, on a private copy of a folder:
  dungeon --safe PATH, then: diff, apply or discard

Options:
  -d NAME        use another dungeon, with its own home and logins
  --agent NAME   open opencode, claude or codex
  -y, --yes      skip approval prompts; stopping running work still asks
  -v, --verbose  show full build and install output

More: dungeon help --all, dungeon help COMMAND
Tab completion: dungeon help completion
";

#[derive(Parser)]
#[command(
    name = "dungeon",
    version = env!("DUNGEON_VERSION"),
    about = "A persistent container for your coding agents",
    disable_help_subcommand = true
)]
struct Cli {
    /// Dungeon name [env: DUNGEON_ENV] (default: see `dungeon config`)
    #[arg(
        short = 'd',
        long = "dungeon",
        visible_short_alias = 'e',
        visible_alias = "env",
        value_name = "NAME",
        add = ArgValueCandidates::new(dungeon_names),
        global = true
    )]
    dungeon: Option<String>,
    /// Stream image build and npm output instead of a progress line (before any
    /// command: `dungeon -v up`)
    #[arg(short, long)]
    verbose: bool,
    /// Agent to open (default: your remembered choice; remembered if none is set)
    #[arg(
        long = "agent",
        visible_alias = "harness",
        value_enum,
        value_name = "AGENT"
    )]
    harness: Option<Harness>,
    /// Your OpenCode settings in the dungeon: follow (offer changes for review),
    /// copy (keep the imported ones), renew (review them again once) or none
    #[arg(long, value_enum, value_name = "MODE")]
    config: Option<ConfigArg>,
    /// Sign in inside this dungeon (browser: Codex browser OAuth instead of a device code)
    /// or skip sign-in and keep any existing login
    #[arg(long, value_enum)]
    auth: Option<Auth>,
    /// Approve sharing (or, with --safe, copying) PATH and changed settings
    /// without prompting. Stopping running sessions still asks
    #[arg(short = 'y', long)]
    yes: bool,
    /// Safe mode: work on a private copy of PATH (default: this directory) instead of
    /// the live files. Review with `dungeon diff`, write back with `dungeon apply`
    #[arg(long)]
    safe: bool,
    /// Directory to open; it is shared only when named here (or with `share`)
    #[arg(value_hint = clap::ValueHint::DirPath)]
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
    /// Share a folder with the dungeon, read/write unless --read-only
    Share {
        #[arg(value_hint = clap::ValueHint::DirPath)]
        path: PathBuf,
        /// Let the dungeon read the folder but not change it
        #[arg(long, alias = "readonly")]
        read_only: bool,
        /// Name for Dungeon commands (default: folder name)
        #[arg(long)]
        name: Option<String>,
        /// Share it without prompting. Stopping running work still asks
        #[arg(short = 'y', long)]
        yes: bool,
    },
    /// Stop sharing a folder; its files are not touched
    Unshare {
        /// Folder, or its name in `dungeon project list`
        #[arg(add = ArgValueCandidates::new(shared_folders))]
        path: String,
    },
    /// Use this dungeon from apps and terminals on this or another computer
    #[command(
        after_help = "Related: `dungeon tunnel PORT` reaches a server in the dungeon, `dungeon key`\n\
                      manages SSH keys and `dungeon ssh-config` prints the SSH settings."
    )]
    Connect {
        #[command(subcommand)]
        to: Option<ConnectCmd>,
    },
    /// Show what is running, shared and signed in
    Status {
        /// Also show the image, storage, SSH key and settings details
        #[arg(short, long)]
        verbose: bool,
        /// Only name dungeons that need a reload; used after installing
        #[arg(long, hide = true)]
        outdated: bool,
    },
    /// Apply changed settings by restarting the dungeon. Logins, sessions and the
    /// home are kept
    Reload {
        /// The default; accepted for scripts written before `update` existed
        #[arg(long, hide = true)]
        quick: bool,
        /// Apply changed settings without prompting. Stopping running work still asks
        #[arg(short = 'y', long)]
        yes: bool,
    },
    /// Update the installed agents and the system image, and apply changed settings
    #[command(args_conflicts_with_subcommands = true)]
    Update {
        /// Apply changed settings without prompting. Stopping running work still asks
        #[arg(short = 'y', long)]
        yes: bool,
        #[command(subcommand)]
        target: Option<UpdateCmd>,
    },
    /// Sign an agent in; the login stays in the dungeon
    Login {
        #[arg(value_enum, value_name = "AGENT")]
        harness: Harness,
        /// Use browser OAuth for Codex instead of the default device code
        #[arg(long)]
        browser: bool,
    },
    /// Start the dungeon without opening an agent
    #[command(visible_alias = "start")]
    Up,
    /// Stop the dungeon; the home, logins and files are kept
    #[command(visible_alias = "stop")]
    Down,
    /// Safe mode: list what changed in a copy (A added, M modified, D deleted, C conflict)
    Diff {
        /// Copy (default: the copy of this folder, or the only copy)
        #[arg(add = ArgValueCandidates::new(copies))]
        project: Option<String>,
    },
    /// Safe mode: write a copy's reviewed changes to the original folder
    Apply {
        /// Copy (default: the copy of this folder, or the only copy)
        #[arg(add = ArgValueCandidates::new(copies))]
        project: Option<String>,
        /// Write without prompting
        #[arg(short = 'y', long)]
        yes: bool,
    },
    /// Safe mode: delete a copy and any changes not yet applied
    Discard {
        /// Copy (default: the copy of this folder, or the only copy)
        #[arg(add = ArgValueCandidates::new(copies))]
        project: Option<String>,
        /// Delete without prompting
        #[arg(short = 'y', long)]
        yes: bool,
    },
    /// Create a dungeon with chosen settings, without starting it
    Init {
        /// Container engine; auto prefers a usable rootless Podman, then Docker [env: DUNGEON_ENGINE]
        #[arg(long, value_enum)]
        engine: Option<EngineChoice>,
        /// Folder to share read/write (repeatable)
        #[arg(long = "project", value_name = "PATH")]
        projects: Vec<PathBuf>,
        /// Use a custom image built FROM Dungeon's own image
        #[arg(long)]
        image: Option<String>,
        /// Local port for SSH
        #[arg(long)]
        ssh_port: Option<u16>,
    },
    /// List shared folders and copies, or add and remove them without restarting
    #[command(subcommand)]
    Project(ProjectCmd),
    /// Copy your OpenCode settings into the dungeon, read-only, after a review
    Import {
        #[arg(value_enum)]
        harness: ImportHarness,
        /// Default: AGENTS.md, agents, commands, skills and themes. Name plugins/tools explicitly
        entries: Vec<String>,
        /// Approve without prompting
        #[arg(short = 'y', long)]
        yes: bool,
        /// Add ENTRIES to what is already imported, instead of replacing it
        #[arg(long, requires = "entries")]
        add: bool,
        /// Remove the imported settings instead
        #[arg(long, conflicts_with_all = ["entries", "yes", "add"])]
        remove: bool,
    },
    /// Same as `reload --yes`
    #[command(hide = true)]
    Recreate,
    /// Show or change your default agent, default dungeon and start at boot
    Config {
        #[command(subcommand)]
        change: Option<ConfigCmd>,
    },
    /// Delete the dungeon with its home: logins, sessions, agents and settings
    Destroy {
        #[arg(short = 'y', long)]
        yes: bool,
    },
    /// List all dungeons
    #[command(visible_alias = "ls")]
    List,
    /// Check for common problems; changes nothing
    Doctor,
    /// Open a shell in the dungeon
    Shell,
    /// Run a command in the dungeon
    Exec {
        #[arg(required = true, trailing_var_arg = true, allow_hyphen_values = true)]
        command: Vec<String>,
    },
    /// Run an agent with your own arguments
    Run {
        #[arg(value_enum, value_name = "AGENT")]
        harness: Harness,
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Open an SSH shell; extra arguments go to ssh
    Ssh {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Print the private SSH configuration for clients such as VS Code
    SshConfig,
    /// Manage the dungeon's SSH keys
    Key {
        #[arg(long)]
        rotate: bool,
        /// Authorize an additional Ed25519 public key, for example for an SSH
        /// GUI client; `-` reads it from standard input; without FILE.pub,
        /// choose one from ~/.ssh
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
    /// Open VS Code in a shared folder over SSH
    Code {
        /// Folder in the dungeon (default: the current shared folder)
        path: Option<String>,
    },
    /// Reach a server in the dungeon, such as a web app, on a local port
    #[command(
        after_help = "Example: a server on port 3000 in the running dungeon `work`:\n\
                      \x20 dungeon -d work tunnel 3000 --local-port 13000\n\
                      Then connect to 127.0.0.1:13000 on this computer.\n\n\
                      The local port defaults to the same number. If it is in use, SSH exits;\n\
                      choose a free --local-port. A server already listening only on\n\
                      IPv6 is reached at [::1]; otherwise the forward targets 127.0.0.1. The\n\
                      tunnel does not check that the service is ready. Press Ctrl-C to stop. Other local users can reach the\n\
                      local port, so keep the server's own authentication."
    )]
    Tunnel {
        /// Port in the dungeon
        port: u16,
        /// Local port (default: the same number)
        #[arg(long)]
        local_port: Option<u16>,
    },
    /// Use this computer's OpenCode UI with a temporary server in the dungeon
    Attach {
        /// Server port in the dungeon
        #[arg(long, default_value_t = 4096)]
        port: u16,
    },
    /// Print tab completion for your shell
    #[command(
        after_help = "Add one line to your shell's startup file, then open a new terminal:\n\
                      \x20 ~/.bashrc                    source <(dungeon completion bash)\n\
                      \x20 ~/.zshrc, after compinit     source <(dungeon completion zsh)\n\
                      \x20 ~/.config/fish/config.fish   dungeon completion fish | source"
    )]
    Completion {
        #[arg(value_parser = ["bash", "zsh", "fish"])]
        shell: String,
    },
    /// Show help for everything (--all) or one command
    Help {
        /// List every command and option
        #[arg(long)]
        all: bool,
        command: Vec<String>,
    },
}

#[derive(Subcommand)]
enum ConfigCmd {
    /// Choose the agent `dungeon` opens
    Agent {
        #[arg(value_enum, value_name = "AGENT")]
        agent: Harness,
    },
    /// Choose the dungeon that commands use without -d
    Default {
        #[arg(value_name = "DUNGEON", add = ArgValueCandidates::new(dungeon_names))]
        name: String,
    },
    /// Start running dungeons again after this computer restarts
    Boot,
}

#[derive(Subcommand)]
enum ProjectCmd {
    /// Add a project directory, live read/write by default (takes effect on `dungeon reload`)
    Add {
        path: PathBuf,
        /// Project name for Dungeon commands (default: directory name)
        #[arg(long)]
        name: Option<String>,
        /// Copy the folder once into private storage; agents write only the copy
        #[arg(long, visible_alias = "safe", conflicts_with = "readonly")]
        copy: bool,
        /// Mount the live directory read-only
        #[arg(long)]
        readonly: bool,
    },
    /// Remove a project by guest name or host path
    Remove {
        project: String,
        /// Required for a copy: delete the copy and any changes in it
        #[arg(long)]
        delete_copy: bool,
    },
    /// List projects with their mode
    List,
}

#[derive(Subcommand)]
enum ConnectCmd {
    /// Another computer: print one command to paste there. It sets up SSH through
    /// this host and shows how to open each agent
    Remote,
    /// This computer: print one command that sets up SSH here and shows how to open
    /// each agent
    Local,
    /// Session: SSH shell in this terminal (same as `ssh`); extra arguments go to ssh
    Ssh {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Session: OpenCode TUI in this terminal, attached over SSH (same as `attach`)
    Attach {
        /// Server port in the dungeon
        #[arg(long, default_value_t = 4096)]
        port: u16,
    },
    /// Setup: print an `ssh -F` line to paste into OpenCode Desktop on this computer
    Opencode,
    /// Setup: open VS Code Remote SSH, or show its setup without `code` (same as `code`)
    Vscode {
        /// Folder in the dungeon (default: the current shared folder)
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
            Client::Remote => ConnectCmd::Remote,
            Client::Local => ConnectCmd::Local,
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
    let mut order: Vec<Client> = Client::MENU.to_vec();
    if let Some(first) = preferred {
        order.retain(|c| *c != first);
        order.insert(0, first);
    }
    order
}

#[derive(Subcommand)]
enum UpdateCmd {
    /// Install or update only the agents (default: all)
    #[command(name = "agent", visible_alias = "harness")]
    Harness {
        #[arg(value_enum, value_name = "AGENT")]
        harnesses: Vec<Harness>,
    },
    /// Rebuild only the system image and restart
    System,
    /// Rebuild the Dungeon CLI from the checkout it was installed from
    #[command(name = "self")]
    Cli,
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

/// Set by the shell script; a general name could turn a command into a silent no-op.
const COMPLETE: &str = "_DUNGEON_COMPLETE";

pub(crate) fn run() -> Result<i32> {
    // Answers the shell and exits when it asks for completions.
    clap_complete::CompleteEnv::with_factory(Cli::command)
        .var(COMPLETE)
        .complete();
    let cli = Cli::from_arg_matches(&Cli::command().override_help(HELP).get_matches())
        .unwrap_or_else(|e| e.exit());
    if let Some(Cmd::Help { all, command }) = &cli.command {
        return help(*all, command);
    }
    if let Some(Cmd::Completion { shell }) = &cli.command {
        return completion(shell);
    }
    ui::init(cli.verbose);
    let implicit = implicit_name(cli.path.as_deref())?;
    let _ = NAMED.set(cli.dungeon.is_some());
    let name = cli.dungeon.unwrap_or_else(|| implicit.clone());
    let _ = IMPLICIT.set(implicit);
    crate::env::validate_name(&name)?;
    let Some(command) = cli.command else {
        return open(
            &name,
            cli.harness,
            cli.config,
            cli.auth,
            cli.path.as_deref(),
            cli.yes,
            cli.safe,
        );
    };
    if cli.path.is_some()
        || cli.harness.is_some()
        || cli.config.is_some()
        || cli.auth.is_some()
        || cli.yes
        || cli.safe
    {
        return Err(Error::new(
            "PATH, --agent, --config, --auth, --safe and --yes open an agent and cannot be combined with a command",
        ));
    }
    match command {
        Cmd::Update {
            target: Some(UpdateCmd::Cli),
            ..
        } => crate::update::run(),
        Cmd::Share {
            path,
            read_only,
            name: folder,
            yes,
        } => share(&name, &path, folder.as_deref(), read_only, yes),
        Cmd::Unshare { path } => unshare(&name, &path),
        Cmd::Init {
            engine,
            projects,
            image,
            ssh_port,
        } => init(&name, engine, projects, image, ssh_port),
        Cmd::List => list(),
        Cmd::Config { change } => configure(change),
        Cmd::Status { outdated: true, .. } => outdated(),
        Cmd::Status { .. } if !exists(&name)? => {
            println!(
                "{name}: does not exist yet\nCreate it with {}.",
                hint(&name, "")
            );
            other_dungeons(&name)?;
            Ok(0)
        }
        Cmd::Doctor => doctor(&name),
        Cmd::Diff { project } => {
            let env = Env::load(&name)?;
            write_back(&env, &pick_copy(&env, project)?, Review::Diff)
        }
        Cmd::Apply { project, yes } => {
            let env = Env::load(&name)?;
            write_back(&env, &pick_copy(&env, project)?, Review::Apply { yes })
        }
        Cmd::Discard { project, yes } => {
            let env = Env::load(&name)?;
            let project = pick_copy(&env, project)?;
            let pending = pending(&env, &env.config.projects[env.find_project(&project)?]);
            if let Some(count) = pending.filter(|count| *count > 0) {
                ui::warn(&format!(
                    "{count} change(s) in {project} are not on the host and will be lost. See {}.",
                    hint(&name, &format!("diff {project}"))
                ));
            }
            if !yes && !import::confirm(&format!("Type yes to delete the copy {project}: "))? {
                return Err(Error::new("not approved; nothing changed"));
            }
            self::project(
                &name,
                ProjectCmd::Remove {
                    project,
                    delete_copy: true,
                },
            )
        }
        Cmd::Connect { to } => connect(&name, to),
        Cmd::Project(cmd) => project(&name, cmd),
        Cmd::Import {
            harness: ImportHarness::Opencode,
            entries,
            yes,
            add,
            remove,
        } => {
            let mut env = Env::load(&name)?;
            if remove {
                import::remove(&mut env)?;
            } else {
                import::import(&mut env, &entries, yes, add)?;
            }
            env.config.opencode_config = Some(if remove {
                ConfigMode::None
            } else {
                ConfigMode::Copy
            });
            env.save()?;
            apply_import(&env, yes)?;
            Ok(0)
        }
        command => {
            let mut env = Env::load(&name)?;
            if let Cmd::Update {
                target: Some(UpdateCmd::Harness { harnesses }),
                ..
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

fn completion(shell: &str) -> Result<i32> {
    let shells = clap_complete::env::Shells::builtins();
    let shell = shells
        .completer(shell)
        .ok_or_else(|| Error::new(format!("no completion for {shell:?}")))?;
    let mut script = Vec::new();
    shell.write_registration(COMPLETE, "dungeon", "dungeon", "dungeon", &mut script)?;
    print!("{}", String::from_utf8_lossy(&script));
    Ok(0)
}

fn dungeon_names() -> Vec<CompletionCandidate> {
    let names = crate::env::list().unwrap_or_default();
    names.into_iter().map(CompletionCandidate::new).collect()
}

/// Projects of the dungeon the typed line selects.
fn projects_here(copies: bool) -> Vec<crate::env::Project> {
    // The shell passes the words typed so far as this process's arguments.
    let words: Vec<String> = std::env::args().collect();
    let typed = words
        .windows(2)
        .find(|pair| ["-d", "-e", "--dungeon", "--env"].contains(&pair[0].as_str()))
        .map(|pair| pair[1].clone());
    let env = typed
        .map_or_else(|| implicit_name(None), Ok)
        .and_then(|name| Env::load(&name));
    let projects = env.map(|env| env.config.projects).unwrap_or_default();
    projects
        .into_iter()
        .filter(|p| (p.mode == Mode::Copy) == copies)
        .collect()
}

fn shared_folders() -> Vec<CompletionCandidate> {
    projects_here(false)
        .into_iter()
        .map(|p| CompletionCandidate::new(p.path))
        .collect()
}

fn copies() -> Vec<CompletionCandidate> {
    projects_here(true)
        .into_iter()
        .map(|p| CompletionCandidate::new(p.name))
        .collect()
}

fn help(all: bool, names: &[String]) -> Result<i32> {
    use std::io::IsTerminal;
    let mut root = Cli::command();
    root.build();
    let mut command = &mut root;
    for name in names {
        command = command
            .find_subcommand_mut(name)
            .ok_or_else(|| Error::new(format!("no command {name:?}; see `dungeon help --all`")))?;
    }
    if names.is_empty() && !all {
        print!("{HELP}");
        return Ok(0);
    }
    let text = command.render_help();
    if std::io::stdout().is_terminal() {
        print!("{}", text.ansi());
    } else {
        print!("{text}");
    }
    Ok(0)
}

/// A new snapshot reaches the guest on recreation. Offer it on a terminal;
/// `--yes` approves the snapshot only.
fn apply_import(env: &Env, yes: bool) -> Result<()> {
    use std::io::IsTerminal;
    let guest = Guest::new(env);
    let recreate = ui::command(&hint(&env.name, "reload"));
    if guest.state()?.0 == State::Absent {
        eprintln!("The next start of {} uses it.", guest.container());
    } else if !yes
        && std::io::stdin().is_terminal()
        && approve_stop(
            false,
            &guest.sessions()?,
            &format!(
                "Type yes to restart {} now (logins, sessions and agents are kept): ",
                guest.container()
            ),
        )?
    {
        guest.replace()?;
        eprintln!(
            "Restarted {}; logins, sessions and agents were kept.",
            guest.container()
        );
    } else {
        eprintln!("Apply this configuration with {recreate}.");
    }
    Ok(())
}

fn or_all(harnesses: &[Harness]) -> Vec<Harness> {
    if harnesses.is_empty() {
        Harness::ALL.to_vec()
    } else {
        harnesses.to_vec()
    }
}

/// The dungeon plain `dungeon` selects here, for hints.
static IMPLICIT: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Whether `-d` named the dungeon, which is what makes a choice worth recording.
static NAMED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

/// Without `-d`: `DUNGEON_ENV`, then the `dungeon` set in `defaults.json` for
/// PATH or the working directory, then the only dungeon there is, then
/// `default`. Project files are not read.
fn implicit_name(path: Option<&Path>) -> Result<String> {
    if let Ok(name) = std::env::var("DUNGEON_ENV") {
        return Ok(name);
    }
    let dir = match path {
        Some(path) => std::fs::canonicalize(path).ok(),
        None => std::env::current_dir()
            .ok()
            .and_then(|p| std::fs::canonicalize(p).ok()),
    };
    Ok(fallback_name(&Defaults::load()?.resolve(dir.as_deref())))
}

fn fallback_name(defaults: &Defaults) -> String {
    if let Some(name) = &defaults.dungeon {
        return name.clone();
    }
    match crate::env::list().unwrap_or_default().as_slice() {
        [only] => only.clone(),
        _ => "default".into(),
    }
}

/// A command line for this dungeon, with `-d NAME` unless plain `dungeon` selects it.
pub(crate) fn hint(name: &str, rest: &str) -> String {
    let implicit = IMPLICIT.get().map_or("default", String::as_str);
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
        .unwrap_or_else(|| guest_home().into());
    if matches!(
        command,
        Cmd::Shell
            | Cmd::Exec { .. }
            | Cmd::Run { .. }
            | Cmd::Update {
                target: Some(UpdateCmd::Harness { .. }),
                ..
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
        Cmd::Reload { yes, .. } => reload(&guest, false, false, yes),
        Cmd::Recreate => reload(&guest, false, false, true),
        Cmd::Destroy { yes } => destroy(&guest, yes),
        Cmd::Status { verbose, .. } => {
            if verbose || ui::verbose() {
                status_details(&guest)
            } else {
                status(&guest)
            }
        }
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
                    hint(&env.name, &format!("update agent {}", harness.command()))
                );
            }
            Ok(code)
        }
        Cmd::Login { .. } => unreachable!(),
        Cmd::Update {
            target: Some(UpdateCmd::Harness { harnesses }),
            ..
        } => update_harnesses(&guest, &or_all(&harnesses)),
        Cmd::Update { target: None, yes } => {
            let code = reload(&guest, true, true, yes)?;
            ui::note("`dungeon update self` updates Dungeon.");
            Ok(code)
        }
        Cmd::Update {
            target: Some(UpdateCmd::System),
            ..
        } => reload(&guest, true, false, true),
        Cmd::Update {
            target: Some(UpdateCmd::Cli),
            ..
        } => unreachable!(),
        Cmd::Ssh { args } => {
            require_ssh(env)?;
            ssh::ssh(env, &args)
        }
        Cmd::SshConfig => {
            require_ssh(env)?;
            print!("{}", ssh::render_config(env));
            eprintln!(
                "Written to {}. For VS Code or plain `ssh {}`, add this line to your SSH config:\n  Include {}\n\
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
            if let Some(Some(file)) = &add
                && file == Path::new("-")
            {
                let key = ssh::read_public_key_stdin()?;
                ssh::ensure_key(env)?;
                ssh::authorize(env, &key)?;
                refresh_access(&guest, Some(&key))?;
                return Ok(0);
            }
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
                 add `Include {shared}` to ~/.ssh/config, or\n  \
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
            let target = ssh::loopback_target(&guest, port);
            eprintln!(
                "Requesting SSH forward from 127.0.0.1:{local} to {target}:{port} in the dungeon. Ctrl-C to stop."
            );
            ssh::ssh(
                env,
                &[
                    "-N".into(),
                    "-o".into(),
                    "ExitOnForwardFailure=yes".into(),
                    "-L".into(),
                    format!("127.0.0.1:{local}:{target}:{port}"),
                ],
            )
        }
        Cmd::Attach { port } => attach(&guest, port, &cwd),
        Cmd::Init { .. }
        | Cmd::List
        | Cmd::Config { .. }
        | Cmd::Doctor
        | Cmd::Diff { .. }
        | Cmd::Apply { .. }
        | Cmd::Discard { .. }
        | Cmd::Connect { .. }
        | Cmd::Share { .. }
        | Cmd::Unshare { .. }
        | Cmd::Help { .. }
        | Cmd::Completion { .. }
        | Cmd::Project(_)
        | Cmd::Import { .. } => unreachable!(),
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
            connect_offered: false,
        },
    })
}

/// Where a default was saved; only with `--verbose`.
fn saved_in() -> Result<String> {
    Ok(if ui::verbose() {
        format!("\n  {}", Defaults::path()?.display())
    } else {
        String::new()
    })
}

fn created(env: &Env) {
    eprintln!();
    ui::ok(&format!("Created dungeon {:?}", env.name));
    if !ui::verbose() {
        return;
    }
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
    create(name, engine, projects, image, ssh_port)?;
    eprintln!(
        "Next: {} (or {}, then {}).",
        ui::command(&hint(name, "")),
        ui::command(&hint(name, "up")),
        ui::command(&hint(name, "login AGENT"))
    );
    Ok(0)
}

/// Create a dungeon's configuration and key from user defaults; no container.
fn create(
    name: &str,
    engine: Option<EngineChoice>,
    projects: Vec<PathBuf>,
    image: Option<String>,
    ssh_port: Option<u16>,
) -> Result<()> {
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
            env.guest_path(project)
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
    safe: bool,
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
        ui::later(&format!(
            "defaults select image {image}, but dungeon {name:?} keeps {}; an existing dungeon's image never changes.",
            env.config.image.as_deref().unwrap_or("the built-in image")
        ));
    }
    let (state, spec) = if existed {
        Guest::new(&env).state()?
    } else {
        (State::Absent, String::new())
    };
    if !existed && target.is_none() && !safe && interactive() {
        offer_folder(&mut env, cwd.as_deref())?;
    }
    let mut recreate = false;
    // Safe mode works on a private copy of the directory. `--safe` starts or
    // reopens one; plain `dungeon` inside a copied directory reopens it.
    let here = target.as_deref().or(cwd.as_deref());
    let copied = here
        .and_then(|dir| env.copied(dir))
        .filter(|_| here.is_some_and(|dir| safe || env.mapped(dir).is_none()));
    let mut unsaved = Unsaved(None);
    let mut safe_project = None;
    let workdir = if let Some((project, dir)) = copied {
        if !safe && target.is_some() {
            return Err(Error::new(format!(
                "{} is a safe copy in dungeon {name:?}. Reopen it with {}, or write it back with {} and remove the copy to mount the directory live",
                project.path.display(),
                hint(name, "--safe PATH"),
                hint(name, &format!("apply {}", project.name))
            )));
        }
        refresh_copy(&env, &project)?;
        ui::note(&format!(
            "safe mode: working on a copy of {}. {} lists changes; {} writes them back.",
            project.path.display(),
            hint(name, "diff"),
            hint(name, "apply")
        ));
        safe_project = Some(project);
        dir
    } else if safe {
        let dir = here.ok_or_else(|| Error::new("--safe needs a directory"))?;
        if env.mapped(dir).is_some() {
            return Err(Error::new(format!(
                "{} is already mounted live in dungeon {name:?}, so a copy would not protect it. Use another dungeon: `dungeon -d NAME --safe PATH`",
                dir.display()
            )));
        }
        let project = env.add_project(dir, None, Mode::Copy)?.clone();
        approve_copy(&env, &project, existed, &state, yes)?;
        let report = copy::copy_project(&project.path, &env.copy_dir(&project))?;
        unsaved.0 = Some(env.copy_dir(&project));
        save_baseline(&env, &project, &report.baseline)?;
        eprintln!(
            "Copied {} file(s); skipped {} (credential-like names, symlinks and special files).",
            report.files,
            report.skipped.len()
        );
        recreate = true;
        let dir = env.guest_path(&project);
        safe_project = Some(project);
        dir
    } else {
        match &target {
            Some(target) => match env.mapped(target) {
                Some(dir) => dir,
                None => {
                    let project = env.add_project(target, None, Mode::Live)?.clone();
                    approve_mount(&env, &project, existed, &state, yes)?;
                    recreate = true;
                    env.guest_path(&project)
                }
            },
            None => cwd
                .as_deref()
                .map(|cwd| env.guest_cwd(cwd))
                .unwrap_or_else(|| guest_home().into()),
        }
    };
    if let (None, None, Some(cwd)) = (&target, &safe_project, cwd.as_deref())
        && env.mapped(cwd).is_none()
    {
        suggest_dungeon(name, cwd);
    }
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
    // Adding a project already listed and approved stopping the guest's work.
    let approved = recreate;
    recreate |= apply_config(&mut env, config, previous, harness)?;
    env.save()?;
    unsaved.0 = None;
    if !existed {
        created(&env);
    }
    if let Some(target) = target.as_deref().filter(|t| t.to_str().is_some())
        && NAMED.get() == Some(&true)
        && settings.dungeon.as_deref().unwrap_or("default") != name
    {
        defaults
            .projects
            .entry(target.to_path_buf())
            .or_default()
            .dungeon = Some(name.into());
        defaults.save()?;
        ui::later(&format!(
            "plain `dungeon` in {} now selects dungeon {name:?}.{}",
            crate::env::tilde(target),
            saved_in()?
        ));
    }
    if settings.harness.is_none() {
        defaults.harness = Some(harness);
        defaults.save()?;
        ui::later(&format!(
            "`dungeon` now opens {} by default.{}",
            harness.name(),
            saved_in()?
        ));
    }

    let guest = Guest::new(&env);
    let mut keep = false;
    if state != State::Absent && !approved {
        if recreate {
            // The new OpenCode snapshot was approved; stopping work was not.
            recreate = approve_stop(
                true,
                &guest.sessions()?,
                &format!("Type yes to stop them and restart {}: ", guest.container()),
            )?;
            keep = !recreate;
        } else if spec != guest.spec()? {
            recreate = approve_drift(&guest, &spec, yes)?;
            keep = !recreate && interactive();
        }
    }
    if keep && state == State::Running {
        ui::later(&format!(
            "this dungeon still runs with its old settings. Apply the new ones with {}.",
            hint(name, "reload")
        ));
    } else if recreate && state != State::Absent {
        guest.replace()?;
        eprintln!(
            "Restarted {}; logins, sessions and agents were kept.",
            guest.container()
        );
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
    if !yes {
        offer_connect(&mut env, &workdir)?;
    }
    let guest = Guest::new(&env);
    // The guest's own client opens this directory on the background service
    // OpenCode Desktop also uses, so a session outlives this terminal.
    let code = guest.exec(&[harness.command().into()], &workdir, &[])?;
    if let Some(project) = &safe_project {
        write_back(&env, &project.name, Review::Offer)?;
    }
    Ok(code)
}

fn approve_copy(
    env: &Env,
    project: &crate::env::Project,
    existed: bool,
    state: &State,
    yes: bool,
) -> Result<()> {
    eprintln!(
        "Safe mode: a private copy of {} appears at {} in dungeon {:?}{}.\n\
         Agents read and edit only the copy. Nothing reaches {} until you approve it with {}.\n\
         Credential-like names and symlinks are not copied.",
        project.path.display(),
        env.guest_path(project),
        env.name,
        if existed { "" } else { " (created now)" },
        project.path.display(),
        hint(&env.name, "apply")
    );
    if *state != State::Absent {
        eprintln!(
            "This restarts dungeon {:?}. Logins, sessions and agents are kept.",
            env.name
        );
    }
    if !approve_stop(yes, &Guest::new(env).sessions()?, "Type yes to copy it: ")? {
        return Err(Error::new("not approved; nothing changed"));
    }
    Ok(())
}

/// Harnesses recorded for this dungeon plus those the defaults ask for.
fn selected_harnesses(env: &Env) -> Result<Vec<Harness>> {
    let mut wanted = env.config.harnesses.clone();
    let defaults = Defaults::load()?;
    wanted.extend(defaults.resolve(None).harnesses);
    for project in &env.config.projects {
        wanted.extend(defaults.resolve(Some(&project.path)).harnesses);
    }
    wanted.sort();
    wanted.dedup();
    Ok(wanted)
}

/// Prints `yes` when OpenCode's background service runs in the guest.
const SERVICE_RUNNING: &str = r#"command -v opencode >/dev/null 2>&1 || exit 0
case "$(opencode service status 2>/dev/null)" in http*) echo yes ;; esac"#;

fn configure(change: Option<ConfigCmd>) -> Result<i32> {
    let mut defaults = Defaults::load()?;
    match change {
        Some(ConfigCmd::Agent { agent }) => {
            defaults.harness = Some(agent);
            defaults.save()?;
            ui::ok(&format!("`dungeon` now opens {}.", agent.name()));
        }
        Some(ConfigCmd::Default { name }) => {
            crate::env::validate_name(&name)?;
            if !exists(&name)? {
                return Err(Error::new(format!(
                    "there is no dungeon {name:?}; see `dungeon list`"
                )));
            }
            ui::ok(&format!("Commands without -d now use dungeon {name:?}."));
            defaults.dungeon = Some(name);
            defaults.save()?;
        }
        Some(ConfigCmd::Boot) => return start_at_boot(),
        None => {
            println!(
                "Agent    {} (change: `dungeon config agent NAME`)",
                defaults.harness.map_or("not chosen yet", Harness::name)
            );
            println!(
                "Dungeon  {} (change: `dungeon config default NAME`)",
                fallback_name(&defaults)
            );
            let boot = Engine::select(EngineChoice::Auto)
                .ok()
                .and_then(crate::engine::boot_missing);
            println!(
                "Boot     {}",
                match boot {
                    Some(missing) if missing.is_empty() =>
                        "running dungeons start again after a reboot",
                    Some(_) =>
                        "dungeons stay stopped after a reboot (change: `dungeon config boot`)",
                    None => "decided by the container engine",
                }
            );
            println!("File     {}", crate::env::tilde(&Defaults::path()?));
        }
    }
    Ok(0)
}

/// Bring running dungeons back after a host reboot. This changes the user's
/// systemd setup, so it is shown first and needs a typed answer.
fn start_at_boot() -> Result<i32> {
    let engine = Engine::select(EngineChoice::Auto)?;
    let Some(missing) = crate::engine::boot_missing(engine) else {
        eprintln!(
            "{} is not started by your user services, so there is nothing to change here.",
            engine.program()
        );
        return Ok(0);
    };
    if missing.is_empty() {
        ui::ok("Running dungeons already start again after a reboot.");
        return Ok(0);
    }
    eprintln!(
        "Podman can start running dungeons again after a reboot, along with your other\n\
         containers that restart automatically. This runs:\n  {}",
        ui::command(&crate::engine::boot_commands(&missing))
    );
    if !interactive() {
        return Err(Error::new(
            "run this on a terminal to approve it, or run the command yourself",
        ));
    }
    if !import::confirm("Type yes to turn it on: ")? {
        return Err(Error::new("not approved; nothing changed"));
    }
    crate::engine::enable_boot(&missing)?;
    ui::ok("Dungeons you leave running start again after a reboot.");
    Ok(0)
}

fn interactive() -> bool {
    use std::io::IsTerminal;
    std::io::stdin().is_terminal()
}

/// Install the latest harnesses, then move OpenCode's background service to the
/// new version. Clients such as OpenCode Desktop reconnect to it.
fn update_harnesses(guest: &Guest<'_>, wanted: &[Harness]) -> Result<i32> {
    let code = install(guest, wanted)?;
    if code != 0 || !wanted.contains(&Harness::Opencode) {
        return Ok(code);
    }
    let (_, running) = guest.script(SERVICE_RUNNING, &[], None, 60)?;
    if running.trim() != "yes" {
        return Ok(0);
    }
    let working: Vec<String> = guest
        .sessions()?
        .into_iter()
        .filter(|s| s.contains("OpenCode") || s.starts_with("unknown"))
        .collect();
    let later = hint(&guest.env.name, "reload");
    if (!working.is_empty() && !interactive())
        || !approve_stop(
            true,
            &working,
            "Type yes to restart the OpenCode service now: ",
        )?
    {
        ui::note(&format!(
            "OpenCode is still working, so its background service keeps the old version until {later}."
        ));
        return Ok(0);
    }
    let (status, _) = guest.script("opencode service restart >/dev/null 2>&1", &[], None, 90)?;
    if status.success() {
        ui::ok("Restarted the OpenCode service on the new version");
    } else {
        ui::warn(&format!(
            "could not restart the OpenCode service; {later} restarts the dungeon"
        ));
    }
    Ok(0)
}

/// Refresh a dungeon with as little downtime as possible: build while the old
/// guest runs, ask before interrupting work, then swap containers.
fn reload(guest: &Guest<'_>, image: bool, harnesses: bool, yes: bool) -> Result<i32> {
    let (state, spec) = guest.state()?;
    let running = state == State::Running;
    let wanted = if harnesses {
        selected_harnesses(guest.env)?
    } else {
        vec![]
    };
    if state != State::Absent && spec != guest.spec()? {
        show_drift(guest, &spec)?;
        // This command is explicit, so only a terminal is asked again.
        if !yes && interactive() && !import::confirm("Type yes to apply these settings: ")? {
            return Err(Error::new("not approved; nothing changed"));
        }
    }
    if image {
        guest.build_image(true)?;
    }
    // Checked after the build, which can take minutes, right before stopping.
    let sessions = guest.sessions()?;
    if !approve_stop(
        true,
        &sessions,
        &format!("Type yes to stop them and reload {}: ", guest.container()),
    )? {
        return Err(Error::new(
            "not approved; the running dungeon was left as it was",
        ));
    }
    // Installing first keeps the gap short; the home volume carries it over.
    if running && !wanted.is_empty() {
        if install(guest, &wanted)? != 0 {
            return Err(Error::new(
                "agent update failed; the running dungeon was not replaced",
            ));
        }
        // Work may have started during the install, which can take minutes.
        let now = guest.sessions()?;
        if now.len() > sessions.len()
            && !approve_stop(
                true,
                &now,
                &format!("Type yes to stop them and reload {}: ", guest.container()),
            )?
        {
            return Err(Error::new(
                "not approved; the agents are updated, but the dungeon was not restarted",
            ));
        }
    }
    restart(guest)?;
    if !running && !wanted.is_empty() && install(guest, &wanted)? != 0 {
        return Err(Error::new(
            "the dungeon was reloaded, but its agent update failed",
        ));
    }
    if image {
        guest.prune_images();
    }
    ui::ok(&format!(
        "{} dungeon {:?}. Open connections need to reconnect.",
        if image { "Updated" } else { "Reloaded" },
        guest.env.name
    ));
    if !guest.env.config.connect_offered {
        connect_note(guest.env);
    }
    Ok(0)
}

/// Replace the container and start OpenCode's service again if it was running.
fn restart(guest: &Guest<'_>) -> Result<()> {
    let service = guest.state()?.0 == State::Running
        && guest
            .script(SERVICE_RUNNING, &[], None, 60)?
            .1
            .trim()
            .eq("yes");
    guest.replace()?;
    if service {
        let started = guest.script("opencode service start >/dev/null 2>&1", &[], None, 90);
        if !started.is_ok_and(|(status, _)| status.success()) {
            ui::warn(&format!(
                "OpenCode's background service did not start again. Start it with {}.",
                hint(&guest.env.name, "exec -- opencode service start")
            ));
        }
    }
    Ok(())
}

/// Apply approved sharing now. Running work is stopped only after a typed `yes`;
/// otherwise the change waits for the next `reload`. `done` is said only once true.
fn apply_sharing(env: &Env, done: &str) -> Result<()> {
    let pending = || {
        ui::warn(&format!(
            "Saved, but not applied: the running dungeon keeps its old folders and access. Apply it with {}.",
            hint(&env.name, "reload")
        ));
    };
    let guest = Guest::new(env);
    if guest.state()?.0 == State::Absent {
        ui::ok(done);
        ui::note(&format!("{} starts the dungeon.", hint(&env.name, "")));
        return Ok(());
    }
    let sessions = guest.sessions()?;
    let now = if sessions.is_empty() {
        true
    } else {
        interactive()
            && approve_stop(
                true,
                &sessions,
                "Type yes to stop them and restart the dungeon now: ",
            )?
    };
    if now {
        restart(&guest).inspect_err(|_| pending())?;
        ui::ok(done);
        ui::ok(&format!(
            "Restarted dungeon {:?}. Open connections need to reconnect.",
            env.name
        ));
    } else {
        pending();
    }
    Ok(())
}

/// Say so when the container still has older settings than the saved ones.
fn note_unapplied(env: &Env) -> Result<()> {
    let guest = Guest::new(env);
    let (state, spec) = guest.state()?;
    if state != State::Absent && spec != guest.spec()? {
        ui::note(&format!(
            "some settings are saved but not applied yet. Apply them with {}.",
            hint(&env.name, "reload")
        ));
    }
    Ok(())
}

/// A copy no configuration names yet; deleted if opening it stops before saving.
struct Unsaved(Option<PathBuf>);

impl Drop for Unsaved {
    fn drop(&mut self) {
        if let Some(dir) = &self.0 {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

fn share(name: &str, path: &Path, folder: Option<&str>, readonly: bool, yes: bool) -> Result<i32> {
    let path =
        std::fs::canonicalize(path).map_err(|e| Error::new(format!("{}: {e}", path.display())))?;
    let mode = if readonly { Mode::Readonly } else { Mode::Live };
    let existed = exists(name)?;
    let mut env = if existed {
        Env::load(name)?
    } else {
        let image = Defaults::load()?.resolve(Some(&path)).image;
        new_env(name, None, image, None)?
    };
    let shown = crate::env::tilde(&path);
    if env.shared_mode(&path) == Some(mode) {
        ui::ok(&format!(
            "{shown} is already shared with dungeon {name:?} ({}).",
            mode.access()
        ));
        note_unapplied(&env)?;
        return Ok(0);
    }
    let same = |p: &&mut crate::env::Project| p.path == path && p.mode != Mode::Copy;
    let project = if let Some(project) = env.config.projects.iter_mut().find(same) {
        project.mode = mode;
        project.clone()
    } else {
        env.add_project(&path, folder, mode)?.clone()
    };
    eprintln!("Share {shown} with dungeon {name:?} ({}).", mode.access());
    if mode == Mode::Live {
        ui::warn("Its agents can change these files immediately.");
    }
    settings_warning(&env, &project);
    let guest = Guest::new(&env);
    if existed && guest.state()?.0 != State::Absent {
        eprintln!("This restarts the dungeon. Logins, sessions and agents are kept.");
    }
    if !yes && !import::confirm("Type yes to share it: ")? {
        return Err(Error::new("not approved; nothing changed"));
    }
    env.save()?;
    if !existed {
        created(&env);
    }
    apply_sharing(&env, &format!("Shared {shown} ({}).", mode.access()))?;
    Ok(0)
}

fn unshare(name: &str, target: &str) -> Result<i32> {
    let mut env = Env::load(name)?;
    let index = match env.find_project(target) {
        Ok(index) => index,
        Err(e) => {
            // A folder below a shared one cannot be taken out of it.
            let parent = std::fs::canonicalize(target)
                .ok()
                .and_then(|path| env.sharing(&path).map(|p| crate::env::tilde(&p.path)));
            return Err(match parent {
                Some(parent) => Error::new(format!(
                    "{target} is part of {parent}, which is shared as a whole. Unshare that folder, or cover this one with {}",
                    hint(name, "share PATH --read-only")
                )),
                None => {
                    note_unapplied(&env)?;
                    e
                }
            });
        }
    };
    let found = &env.config.projects[index];
    if found.mode == Mode::Copy {
        return Err(Error::new(format!(
            "{} is a safe copy, not a shared folder. Review it with {} and delete it with {}",
            found.name,
            hint(name, &format!("diff {}", found.name)),
            hint(name, &format!("discard {}", found.name))
        )));
    }
    let removed = env.config.projects.remove(index);
    env.save()?;
    let done = format!(
        "Stopped sharing {}. Its files are not touched.",
        crate::env::tilde(&removed.path)
    );
    apply_sharing(&env, &done)?;
    Ok(0)
}

/// Ask before going on. `yes` answers for the user unless work is running in
/// the guest: stopping that always takes a typed answer.
fn approve_stop(yes: bool, sessions: &[String], prompt: &str) -> Result<bool> {
    if sessions.is_empty() {
        return if yes {
            Ok(true)
        } else {
            import::confirm(prompt)
        };
    }
    ui::warn("This stops work running in the dungeon:");
    for session in sessions {
        eprintln!("  - {session}");
    }
    if !interactive() {
        return Err(Error::new(
            "sessions are running and --yes does not cover stopping them; rerun on a terminal to confirm",
        ));
    }
    import::confirm(prompt)
}

/// Show how the container settings changed and ask before recreating.
/// Without a terminal or `yes`, this leaves the explicit `reload` error.
fn approve_drift(guest: &Guest<'_>, spec: &str, yes: bool) -> Result<bool> {
    if !yes && !interactive() {
        return Ok(false);
    }
    show_drift(guest, spec)?;
    eprintln!("This restarts the dungeon. Logins, sessions and agents are kept.");
    approve_stop(
        yes,
        &guest.sessions()?,
        &format!("Type yes to restart {}: ", guest.container()),
    )
}

/// Say in plain words what applying the current settings changes. What the
/// dungeon may write to and where it listens is always shown.
fn show_drift(guest: &Guest<'_>, spec: &str) -> Result<()> {
    let env = guest.env;
    let new = guest.create_args()?;
    let old = guest.recorded_args(spec);
    ui::section("Settings changed");
    match &old {
        Some(old) if ui::verbose() => {
            for arg in old.iter().filter(|a| !new.contains(a)) {
                eprintln!("  - {}", ui::clean(arg));
            }
            for arg in new.iter().filter(|a| !old.contains(a)) {
                eprintln!("  + {}", ui::clean(arg));
            }
        }
        Some(old) => {
            for line in describe_changes(env, old, &new) {
                eprintln!("  {}", ui::clean(&line));
            }
        }
        None => {
            eprintln!("An older version created this dungeon, so the exact changes are unknown.");
            if ui::verbose() {
                for arg in &new {
                    eprintln!("    {}", ui::clean(arg));
                }
            }
        }
    }
    let folders = |mode: Mode| {
        let paths: Vec<String> = env
            .config
            .projects
            .iter()
            .filter(|p| p.mode == mode)
            .map(|p| crate::env::tilde(&p.path))
            .collect();
        paths.join(", ")
    };
    let writable = folders(Mode::Live);
    eprintln!();
    ui::kv(
        "Can change",
        if writable.is_empty() {
            "no files on this computer"
        } else {
            &writable
        },
    );
    let readable = folders(Mode::Readonly);
    if !readable.is_empty() {
        ui::kv("Can read", readable);
    }
    ui::kv(
        "SSH",
        format!("port {} on this computer only", env.config.ssh_port),
    );
    Ok(())
}

/// A bind mount argument as (source, target, read-only).
fn bind(arg: &str) -> Option<(&str, &str, bool)> {
    let (source, rest) = arg.strip_prefix("type=bind,src=")?.split_once(",dst=")?;
    Some(match rest.strip_suffix(",readonly") {
        Some(target) => (source, target, true),
        None => (source, rest, false),
    })
}

/// Differences between two sets of create arguments. Anything without its own
/// wording is shown as it is, so no change goes unmentioned.
fn describe_changes(env: &Env, old: &[String], new: &[String]) -> Vec<String> {
    let access = |readonly| if readonly { "read-only" } else { "read/write" };
    let name = |source: &str| {
        let path = Path::new(source);
        let own = |dir: &str| {
            path.strip_prefix(env.dir.join(dir))
                .ok()
                .map(|rest| rest.display().to_string())
        };
        if let Some(entry) = own("import/opencode") {
            format!("your OpenCode settings: {entry}")
        } else if let Some(copy) = own("copies") {
            format!("private copy {copy}")
        } else if path == env.dir.join("opencode-service.json") {
            "a separate OpenCode service file".into()
        } else {
            crate::env::tilde(path)
        }
    };
    let find = |args: &[String], source: &str| -> Option<(String, bool)> {
        args.iter()
            .filter_map(|arg| bind(arg))
            .find(|(s, ..)| *s == source)
            .map(|(_, target, readonly)| (target.to_string(), readonly))
    };
    let moved = new
        .iter()
        .any(|arg| arg.starts_with("type=volume,") && !old.contains(arg));
    let mut lines = Vec::new();
    for arg in old.iter().filter(|arg| !new.contains(arg)) {
        if let Some((source, ..)) = bind(arg) {
            if find(new, source).is_none() {
                lines.push(format!("Removed: {}", name(source)));
            }
        } else if !["type=volume,", "127.0.0.1:"]
            .iter()
            .any(|known| arg.starts_with(known))
            && Some(arg) != old.last()
        {
            lines.push(format!("Removed container option {arg}"));
        }
    }
    for arg in new.iter().filter(|arg| !old.contains(arg)) {
        lines.push(if let Some((source, target, readonly)) = bind(arg) {
            match find(old, source) {
                Some((_, before)) if before != readonly => format!(
                    "{} is now {}, not {}",
                    name(source),
                    access(readonly),
                    access(before)
                ),
                // Dungeon's own files inside the home move with it.
                Some(_) if moved && Path::new(source).starts_with(&env.dir) => continue,
                Some(_) => format!("{} is now at {target}", name(source)),
                None => format!("Added: {} ({})", name(source), access(readonly)),
            }
        } else if arg.starts_with("type=volume,") {
            format!("The dungeon's home is now at {}", guest_home())
        } else if arg.starts_with("127.0.0.1:") {
            format!("SSH port is now {}", env.config.ssh_port)
        } else if Some(arg) == new.last() {
            "New system image".into()
        } else {
            format!("Added container option {arg}")
        });
    }
    lines
}

/// Point at dungeons that already share this folder, or at sharing it. Selection
/// stays explicit.
fn suggest_dungeon(current: &str, cwd: &Path) {
    let others: Vec<String> = crate::env::list()
        .unwrap_or_default()
        .into_iter()
        .filter(|other| other != current)
        .filter(|other| Env::load(other).is_ok_and(|env| env.mapped(cwd).is_some()))
        .map(|other| ui::command(&hint(&other, "")))
        .collect();
    if others.is_empty() {
        if crate::env::check_project_path(cwd).is_ok() {
            ui::later(&format!(
                "this folder is not shared, so the agent could not see it. Share it with {}.",
                ui::command(&hint(current, "share ."))
            ));
        }
    } else {
        ui::later(&format!(
            "this folder is not shared with dungeon {current:?}. It is shared with: {}\n  \
             Add `.` once (`dungeon -d NAME .`) to make plain `dungeon` select that one here.",
            others.join(", ")
        ));
    }
}

fn guest_login(env: &mut Env, harness: Harness, browser: bool) -> Result<i32> {
    let guest = Guest::new(env);
    let device = harness == Harness::Codex && !browser;
    eprintln!();
    if device {
        eprintln!("Open the URL in any browser and enter the code shown by Codex.");
    } else if remote_session() {
        eprintln!("{REMOTE_LOGIN}");
    } else {
        eprintln!(
            "Open the sign-in URL on this computer.\nDungeon forwards the sign-in callback to the agent."
        );
    }
    ui::login_start(harness.name());
    let code = match harness {
        Harness::Codex if device => guest.exec(
            &["codex".into(), "login".into(), "--device-auth".into()],
            guest_home(),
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

/// Shown instead of the host-browser instructions when Dungeon itself runs
/// over SSH, where the browser is usually on the connecting computer.
const REMOTE_LOGIN: &str = "This is an SSH session. Dungeon forwards the sign-in callback to this host only.\n\
If your browser is on another computer, use one of these:\n  \
- Approve in the browser, then paste the full redirected URL from its address bar\n    \
into the login prompt when offered. The page itself will fail to load. Keep the URL private.\n  \
- Before approving, forward the callback port from that computer in another terminal:\n      \
ssh -N -L PORT:localhost:PORT THIS_HOST\n    \
PORT is the one in the sign-in URL's redirect_uri. Use `localhost`, not 127.0.0.1.";

fn remote_session() -> bool {
    ["SSH_CONNECTION", "SSH_TTY"]
        .iter()
        .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()))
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
        "{} in dungeon {:?}\nThe login stays in the dungeon, separate from this computer's.\n",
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
        "  {} Skip and keep any existing login\n\nSign in later: {}",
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
            import::import(env, &entries, false, false)?;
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
        "Share {} with dungeon {:?}{} ({}).",
        crate::env::tilde(&project.path),
        env.name,
        if existed { "" } else { " (created now)" },
        project.mode.access()
    );
    ui::warn("Its agents can change these files immediately.");
    settings_warning(env, project);
    if *state != State::Absent {
        eprintln!(
            "This restarts the dungeon. Logins, sessions and agents are kept; changes outside its home are lost."
        );
    }
    if !approve_stop(yes, &Guest::new(env).sessions()?, "Type yes to share it: ")? {
        return Err(Error::new("not approved; nothing changed"));
    }
    Ok(())
}

/// What sharing a settings directory means beyond sharing source code.
fn settings_warning(env: &Env, project: &crate::env::Project) {
    if !crate::env::is_settings(&project.path) || project.mode == Mode::Copy {
        return;
    }
    if project.mode == Mode::Live {
        ui::warn(
            "Programs on this computer load these settings, so an agent can change what they run here.",
        );
    }
    ui::warn("The dungeon can read any API keys stored in them.");
    if import::shared(env) {
        ui::note("They replace the dungeon's own OpenCode settings and imports while shared.");
        let broken = import::unloadable(env);
        if !broken.is_empty() {
            ui::warn(&format!(
                "These load files the dungeon does not have. OpenCode keeps retrying them there:\n{}",
                ui::clean_lines(&broken)
            ));
        }
    }
}

/// A new dungeon sees no files. Offer the current folder, unless it is the home
/// or another place that is never shared.
fn offer_folder(env: &mut Env, cwd: Option<&Path>) -> Result<()> {
    let Some(dir) = cwd.filter(|dir| crate::env::check_project_path(dir).is_ok()) else {
        return Ok(());
    };
    ui::section("Folder");
    eprintln!(
        "Your agent only sees folders you share. Share {} (read/write)?",
        crate::env::tilde(dir)
    );
    ui::warn("Agents can change these files immediately.");
    if import::confirm("Type yes to share it, or press Enter to skip: ")? {
        let project = env.add_project(dir, None, Mode::Live)?.clone();
        settings_warning(env, &project);
    }
    Ok(())
}

fn prompt_harness() -> Result<Harness> {
    use std::io::BufRead;
    if !interactive() {
        return Err(Error::new(
            "no default agent yet: rerun with --agent opencode|claude|codex (it is remembered)",
        ));
    }
    ui::section("Which agent do you want to use?");
    for (i, agent) in Harness::ALL.iter().enumerate() {
        eprintln!("  {}  {}", ui::command(&(i + 1).to_string()), agent.name());
    }
    loop {
        ui::prompt("Choose [1-3, Enter for 1]: ")?;
        let mut line = String::new();
        if std::io::stdin().lock().read_line(&mut line)? == 0 {
            return Err(Error::new("no agent chosen"));
        }
        if let Some(agent) = agent_answer(line.trim()) {
            return Ok(agent);
        }
    }
}

/// A menu number or name; Enter picks the first.
fn agent_answer(answer: &str) -> Option<Harness> {
    match answer {
        "" => Some(Harness::ALL[0]),
        "1" | "2" | "3" => Some(Harness::ALL[answer.parse::<usize>().ok()? - 1]),
        name => Harness::from_str(name, true).ok(),
    }
}

fn ensure_installed(guest: &Guest<'_>, wanted: &[Harness]) -> Result<()> {
    let names: Vec<&str> = wanted.iter().map(|h| h.command()).collect();
    let (status, out) = guest.script(MISSING, &names, None, 60)?;
    if !status.success() {
        return Err(Error::new("could not check the installed agents"));
    }
    let missing: Vec<Harness> = wanted
        .iter()
        .copied()
        .filter(|h| out.lines().any(|l| l == h.command()))
        .collect();
    if !missing.is_empty() && install(guest, &missing)? != 0 {
        return Err(Error::new("agent installation failed"));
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
    ui::section("Agent install");
    let status = ui::run(
        &mut guest.exec_command(&argv, guest_home())?,
        ui::Task {
            running: &format!("Installing {names}"),
            done: &format!("Installed {names}"),
            failed: &format!("Could not install {names}"),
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
                let saved =
                    save_baseline(&env, &project, &report.baseline).and_then(|()| env.save());
                if let Err(e) = saved {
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
                    "This is a safe copy: review changes with {} and write them back with {}.",
                    hint(&env.name, &format!("diff {}", project.name)),
                    hint(&env.name, &format!("apply {}", project.name))
                );
            } else {
                env.save()?;
                settings_warning(&env, &project);
            }
            eprintln!(
                "Added {} ({}) -> {}. Run {} to mount it (home is kept).",
                project.path.display(),
                mode.describe(),
                env.guest_path(&project),
                hint(&env.name, "reload")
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
                        "{} is a safe copy; changes in {} exist nowhere else. Write them back with {}, then delete it with {}",
                        found.name,
                        env.copy_dir(found).display(),
                        hint(&env.name, &format!("apply {}", found.name)),
                        hint(&env.name, &format!("discard {}", found.name))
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
                let _ = std::fs::remove_file(baseline_path(&env, &removed));
                match std::fs::remove_dir_all(env.copy_dir(&removed)) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                    _ => {}
                }
                eprintln!(
                    "Removed copy {} and deleted its data. Run {} to unmount it; {} is untouched.",
                    removed.name,
                    hint(&env.name, "reload"),
                    removed.path.display()
                );
            } else {
                eprintln!(
                    "Removed {}. Run {} to unmount it; host files are untouched.",
                    removed.path.display(),
                    hint(&env.name, "reload")
                );
            }
        }
        ProjectCmd::List => {
            for project in &env.config.projects {
                println!(
                    "{}\t{}\t{}",
                    env.guest_path(project),
                    project.mode.label(),
                    project.path.display()
                );
            }
        }
    }
    Ok(0)
}

/// The copy `diff` and `apply` mean when none is named: the one made from
/// this directory, otherwise the only one.
fn pick_copy(env: &Env, named: Option<String>) -> Result<String> {
    if let Some(named) = named {
        return Ok(named);
    }
    let here = std::env::current_dir()
        .ok()
        .and_then(|p| std::fs::canonicalize(p).ok())
        .and_then(|cwd| env.copied(&cwd));
    if let Some((project, _)) = here {
        return Ok(project.name);
    }
    let copies: Vec<&str> = env
        .config
        .projects
        .iter()
        .filter(|p| p.mode == Mode::Copy)
        .map(|p| p.name.as_str())
        .collect();
    match copies.as_slice() {
        [only] => Ok(only.to_string()),
        [] => Err(Error::new(format!(
            "dungeon {:?} has no safe copies; start one with {}",
            env.name,
            hint(&env.name, "--safe PATH")
        ))),
        _ => Err(Error::new(format!("name the copy: {}", copies.join(", ")))),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Review {
    Diff,
    Apply {
        yes: bool,
    },
    /// After a safe session: ask on a terminal, and a refusal is not an error.
    Offer,
}

/// `COUNT PATH` of plugins OpenCode recently failed to load and that are still
/// installed. Fixed script; the
/// output is guest text and is cleaned and bounded before display.
const PLUGIN_FAILURES: &str = r#"f="$HOME/.local/share/opencode/log/opencode.log"
[ -r "$f" ] || exit 0
tail -n 2000 "$f" | grep -a "failed to load plugin" | sed -n 's/.* target=\([^ ]*\).*/\1/p' | sort | uniq -c | while read -r count path; do
  [ -e "$path" ] && echo "$count $path"
done | head -n 10"#;

fn check(problems: &mut u32, ok: bool, text: &str, fix: &str) {
    if ok {
        ui::ok(text);
    } else {
        *problems += 1;
        ui::failed(text);
        if !fix.is_empty() {
            eprintln!("    {fix}");
        }
    }
}

/// Read-only checks for the setup problems users actually hit. Exit 1 on any failure.
fn doctor(name: &str) -> Result<i32> {
    let mut problems = 0;
    ui::section("Host");
    for tool in ["ssh", "ssh-keygen"] {
        check(
            &mut problems,
            on_path(tool),
            &format!("{tool} is on PATH"),
            "Install the OpenSSH client.",
        );
    }
    match Defaults::load() {
        Ok(_) => ui::ok("defaults.json is valid or absent"),
        Err(e) => check(&mut problems, false, &e.to_string(), ""),
    }
    if remote_session() {
        ui::note(&format!(
            "this is an SSH session: browser sign-in needs a pasted redirect URL or a forwarded\n  \
             callback port, and apps on your computer need {}",
            hint(name, "connect remote")
        ));
    }
    if !exists(name)? {
        match Engine::select(EngineChoice::Auto) {
            Ok(engine) => ui::ok(&format!("container engine: {}", engine.program())),
            Err(e) => check(&mut problems, false, &e.to_string(), ""),
        }
        ui::note(&format!(
            "dungeon {name:?} does not exist yet; {} creates it",
            hint(name, "")
        ));
        return Ok(i32::from(problems > 0));
    }
    ui::section(&format!("Dungeon {name:?}"));
    let env = Env::load(name)?;
    let guest = Guest::new(&env);
    let (state, spec) = match guest.state() {
        Ok(found) => found,
        Err(e) => {
            check(
                &mut problems,
                false,
                &format!("{} is not usable: {e}", env.config.engine.program()),
                "",
            );
            return Ok(1);
        }
    };
    ui::ok(&format!("{} responds", env.config.engine.program()));
    match crate::engine::boot_missing(env.config.engine) {
        Some(missing) if missing.is_empty() => {
            ui::ok("running dungeons start again after a reboot");
        }
        Some(_) => ui::note(&format!(
            "dungeons stay stopped after a reboot; {} changes that",
            ui::command("`dungeon config boot`")
        )),
        None => {}
    }
    for project in &env.config.projects {
        let source = env.mount_source(project);
        check(
            &mut problems,
            source.is_dir(),
            &format!(
                "project {} ({}) is present",
                project.name,
                project.mode.label()
            ),
            &format!("{} is missing.", source.display()),
        );
    }
    if state == State::Absent {
        ui::note(&format!(
            "no container yet; {} creates it",
            hint(name, "up")
        ));
        return Ok(i32::from(problems > 0));
    }
    check(
        &mut problems,
        spec == guest.spec()?,
        "container matches the current configuration",
        &format!(
            "Settings changed since it was created: run {} to review and recreate.",
            hint(name, "")
        ),
    );
    if state != State::Running {
        ui::note(&format!(
            "the dungeon is stopped, so some checks were skipped; start it with {}",
            hint(name, "up")
        ));
        return Ok(i32::from(problems > 0));
    }
    let reachable = require_ssh(&env).is_ok()
        && ssh::command(&env)
            .args(["-o", "BatchMode=yes", "-o", "ConnectTimeout=5"])
            .arg(ssh::alias(&env))
            .arg("true")
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|status| status.success());
    check(
        &mut problems,
        reachable,
        &format!(
            "SSH reaches the dungeon on 127.0.0.1:{}",
            env.config.ssh_port
        ),
        &format!(
            "Reinstall the key and host-key pin with {}.",
            hint(name, "up")
        ),
    );
    if let Ok((status, out)) = guest.script(PLUGIN_FAILURES, &[], None, 30)
        && status.success()
    {
        let failed: Vec<(u32, String)> = out
            .lines()
            .filter_map(|line| {
                let (count, path) = line.trim().split_once(' ')?;
                let file = path.rsplit('/').next()?;
                (!file.is_empty() && file.len() <= 80)
                    .then(|| (count.parse().unwrap_or(1), ui::clean(file)))
            })
            .collect();
        for (count, file) in &failed {
            // A few failures are restarts; many are OpenCode retrying in a loop.
            let looping = if *count > 20 {
                format!(" and keeps retrying ({count} recent failures)")
            } else {
                String::new()
            };
            check(
                &mut problems,
                false,
                &format!("OpenCode could not load plugin {file} in the dungeon{looping}"),
                "It probably loads a file or package the dungeon lacks. Importing again leaves out\n    \
                 plugins that load missing files. Details are in the dungeon's OpenCode log.",
            );
        }
        if failed.is_empty() {
            ui::ok("no plugin load failures in the recent OpenCode log");
        }
    }
    eprintln!();
    if problems == 0 {
        ui::ok("No problems found.");
    } else {
        ui::failed(&format!("{problems} problem(s) found."));
    }
    Ok(i32::from(problems > 0))
}

fn baseline_path(env: &Env, project: &crate::env::Project) -> PathBuf {
    env.dir
        .join("baselines")
        .join(format!("{}.json", project.name))
}

fn save_baseline(
    env: &Env,
    project: &crate::env::Project,
    baseline: &copy::Manifest,
) -> Result<()> {
    let path = baseline_path(env, project);
    crate::env::private_dir(path.parent().expect("baseline has a parent"))?;
    crate::env::write_private(&path, &serde_json::to_vec(baseline)?)
}

/// `diff`, `apply` and the offer after a safe session. The copy is guest
/// content: names are cleaned for display and only reviewed bytes are written.
/// How many guest changes a safe copy holds that are not on the host.
fn pending(env: &Env, project: &crate::env::Project) -> Option<usize> {
    let baseline = load_baseline(env, project).ok()??;
    let (changes, _) = copy::changes(&project.path, &env.copy_dir(project), &baseline).ok()?;
    Some(changes.len())
}

fn load_baseline(env: &Env, project: &crate::env::Project) -> Result<Option<copy::Manifest>> {
    match std::fs::read(baseline_path(env, project)) {
        Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Before reopening a safe copy, bring in host changes to files the guest left alone.
fn refresh_copy(env: &Env, project: &crate::env::Project) -> Result<()> {
    let Some(mut baseline) = load_baseline(env, project)? else {
        return Ok(());
    };
    let done = copy::refresh(&project.path, &env.copy_dir(project), &mut baseline)?;
    save_baseline(env, project, &baseline)?;
    if done.updated + done.removed > 0 {
        ui::note(&format!(
            "safe copy {}: took {} updated and {} removed file(s) from {}",
            project.name,
            done.updated,
            done.removed,
            project.path.display()
        ));
    }
    if done.differing > 0 {
        ui::note(&format!(
            "{} file(s) differ on both sides and were left alone; see {}",
            done.differing,
            hint(&env.name, &format!("diff {}", project.name))
        ));
    }
    Ok(())
}

fn write_back(env: &Env, target: &str, review: Review) -> Result<i32> {
    use std::io::IsTerminal;
    let project = &env.config.projects[env.find_project(target)?];
    if project.mode != Mode::Copy {
        return Err(Error::new(format!(
            "{} is mounted {}; only safe copies have changes to write back",
            project.name,
            project.mode.describe()
        )));
    }
    let (source, copied) = (&project.path, env.copy_dir(project));
    let path = baseline_path(env, project);
    let Some(mut baseline) = load_baseline(env, project)? else {
        let text = format!(
            "{} was copied before write-back existed, so its starting point is unknown. Compare it yourself: git diff --no-index {} {}",
            project.name,
            shell_word(&source.display().to_string()),
            shell_word(&copied.display().to_string())
        );
        if review == Review::Offer {
            ui::note(&text);
            return Ok(0);
        }
        return Err(Error::new(text));
    };
    let (changes, scan) = copy::changes(source, &copied, &baseline)?;
    let apply_hint = hint(&env.name, &format!("apply {}", project.name));
    if review == Review::Offer {
        if changes.is_empty() {
            ui::note(&format!(
                "safe copy {}: nothing to write back",
                project.name
            ));
            return Ok(0);
        }
        ui::section(&format!("Safe copy {}", project.name));
    }
    for change in &changes {
        let letter = match (change.conflict, change.kind) {
            (Some(_), _) => 'C',
            (_, copy::Kind::Added) => 'A',
            (_, copy::Kind::Modified) => 'M',
            (_, copy::Kind::Deleted) => 'D',
        };
        let reason = change
            .conflict
            .map(|c| format!("\t({c})"))
            .unwrap_or_default();
        println!("{letter}\t{}{reason}", ui::clean(&change.rel));
    }
    for (rel, reason) in scan.skipped.iter().filter(|(_, r)| *r != "repository data") {
        eprintln!("  not written back: {} ({reason})", ui::clean(rel));
    }
    let conflicts = changes.iter().filter(|c| c.conflict.is_some()).count();
    let ready = changes.len() - conflicts;
    if conflicts > 0 {
        ui::warn(&format!(
            "{conflicts} conflict(s) marked C are never written: the host file changed too.\n\
             Resolve them by hand. `.git` and credential-like names are never written back."
        ));
    }
    eprintln!(
        "{ready} change(s) ready for {}. Inspect contents: git diff --no-index {} {}",
        source.display(),
        shell_word(&source.display().to_string()),
        shell_word(&copied.display().to_string())
    );
    let yes = match review {
        Review::Diff => {
            if ready > 0 {
                eprintln!("Write them with {apply_hint}.");
            }
            return Ok(0);
        }
        Review::Apply { yes } => yes,
        Review::Offer => false,
    };
    if ready == 0 {
        return Ok(i32::from(conflicts > 0 && review != Review::Offer));
    }
    if review == Review::Offer && !std::io::stdin().is_terminal() {
        eprintln!("Write them with {apply_hint}.");
        return Ok(0);
    }
    if !yes
        && !import::confirm(&format!(
            "Type yes to write {ready} change(s) to {}: ",
            source.display()
        ))?
    {
        if review == Review::Offer {
            eprintln!("Nothing written. The copy keeps them; write them later with {apply_hint}.");
            return Ok(0);
        }
        return Err(Error::new("not approved; nothing changed"));
    }
    let applied = copy::apply(source, &copied, &changes, &mut baseline);
    crate::env::write_private(&path, &serde_json::to_vec(&baseline)?)?;
    for failure in &applied.failed {
        ui::failed(&ui::clean(failure));
    }
    ui::ok(&format!(
        "Wrote {} file(s) and deleted {} in {}.",
        applied.written,
        applied.deleted,
        source.display()
    ));
    Ok(i32::from(conflicts > 0 || !applied.failed.is_empty()))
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
        "This deletes container {}, home volume {} (logins, sessions, agents and home files)\n\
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
    let mut defaults = Defaults::load()?;
    if defaults.forget(&env.name) {
        defaults.save()?;
        ui::note("removed it from your defaults.");
    }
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
    ui::warn("The key gets full access to the dungeon: its logins and writable shared folders.");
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
                hint(
                    name,
                    "connect remote|local|ssh|attach|opencode|vscode|info|key"
                )
            )));
        }
        None => {
            let cwd = std::env::current_dir().ok();
            let preferred = Defaults::load()?.resolve(cwd.as_deref()).connect;
            let order = menu_order(preferred);
            ui::section(&format!("Connect to dungeon {name:?} from"));
            show_menu(&order, preferred);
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
                    "the OpenCode TUI needs OpenCode in the dungeon; create the dungeon with {} instead",
                    hint(name, "--agent opencode")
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
        create(name, None, vec![], None, None)?;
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
        ConnectCmd::Remote => connect_computer(&guest, true, &open_folder(env)),
        ConnectCmd::Local => connect_computer(&guest, false, &open_folder(env)),
        ConnectCmd::Opencode => opencode_line(env),
        ConnectCmd::Info => {
            client_details(env, "SSH details", &ssh::key_path(env), false);
            eprintln!(
                "\nOptional alias `{alias}` (Dungeon never edits ~/.ssh):\n  \
                 add `Include {}` to ~/.ssh/config, then run `ssh {alias}`,\n  \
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
            eprintln!("The running dungeon accepts key {}.", key.fingerprint);
        }
        _ => {
            if added.is_some() && ui::verbose() {
                eprintln!("ssh-copy-id was not used; installing through the engine.");
            }
            ssh::install_access(guest)?;
            eprintln!("Updated SSH access.");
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

/// The line OpenCode Desktop on this computer accepts as an SSH server.
fn opencode_line(env: &Env) -> Result<i32> {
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
         If the client rejects -F, use {info} for the fields or an SSH config alias.\n\
         On another computer, or for other apps: {}",
        ssh::alias(env),
        hint(&env.name, "connect")
    );
    Ok(0)
}

fn show_menu(order: &[Client], preferred: Option<Client>) {
    for (i, client) in order.iter().enumerate() {
        let mark = if i == 0 && preferred == Some(*client) {
            ui::dim(" (preferred)")
        } else {
            String::new()
        };
        eprintln!(
            "  {}  {}{mark}",
            ui::command(&(i + 1).to_string()),
            client.label()
        );
    }
}

/// The guest folder apps should open: the current project, else the first one.
fn open_folder(env: &Env) -> String {
    std::env::current_dir()
        .ok()
        .and_then(|dir| std::fs::canonicalize(dir).ok())
        .and_then(|dir| env.mapped(&dir))
        .or_else(|| env.config.projects.first().map(|p| env.guest_path(p)))
        .unwrap_or_else(|| guest_home().into())
}

/// Print the one command that gives a computer the `dungeon-NAME` SSH name and
/// shows how to open each agent with it.
fn connect_computer(guest: &Guest<'_>, remote: bool, folder: &str) -> Result<i32> {
    use std::io::Write;
    let env = guest.env;
    let command = if remote {
        crate::remote::remote_command(env, folder)?
    } else {
        crate::remote::local_command(env, folder)?
    };
    let place = if remote {
        "in a terminal on that computer (on Windows, Git Bash)"
    } else {
        "in another terminal on this computer"
    };
    ui::section("Paste this whole block");
    eprintln!("Run it {place}. It sets up SSH, tests it and shows how to open each agent.\n");
    let mut out = std::io::stdout().lock();
    writeln!(out, "{command}")?;
    out.flush()?;
    drop(out);
    eprintln!();
    if !guest
        .script("command -v dungeon-session >/dev/null", &[], None, 30)?
        .0
        .success()
    {
        ui::note(&format!(
            "the terminal commands it shows need a newer system image. Run {} once.",
            ui::command(&hint(&env.name, "reload"))
        ));
    }
    Ok(0)
}

/// Offer once per dungeon to connect a computer's apps, before the terminal is
/// handed to the harness.
fn offer_connect(env: &mut Env, folder: &str) -> Result<()> {
    if env.config.connect_offered || !interactive() {
        return Ok(());
    }
    let places = &Client::MENU[..2];
    ui::section("Also use this dungeon from desktop apps or other terminals?");
    show_menu(places, None);
    let names: Vec<&[&str]> = places.iter().map(|c| c.names()).collect();
    let choice = loop {
        ui::prompt("Choose [1-2, Enter to skip]: ")?;
        let mut answer = String::new();
        std::io::stdin().read_line(&mut answer)?;
        if let Some(choice) = menu_choice(answer.trim(), places.len(), &names) {
            break choice;
        }
    };
    if let Some(choice) = choice {
        // Setup problems must not stop the harness from opening.
        let remote = places[choice] == Client::Remote;
        if let Err(e) = connect_computer(&Guest::new(env), remote, folder) {
            ui::warn(&format!("could not prepare the connection: {e}"));
        }
    }
    env.config.connect_offered = true;
    env.save()?;
    connect_note(env);
    if choice.is_some() {
        ui::prompt("Press Enter to open the agent here ")?;
        std::io::stdin().read_line(&mut String::new())?;
    }
    Ok(())
}

fn connect_note(env: &Env) {
    ui::later(&format!(
        "connect apps and other computers at any time with {}",
        ui::command(&hint(&env.name, "connect"))
    ));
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

/// One line per fact, then the one next step that matters most.
fn status(guest: &Guest<'_>) -> Result<i32> {
    let env = guest.env;
    let (state, spec) = guest.state()?;
    let running = state == State::Running;
    println!(
        "{}: {}",
        env.name,
        match &state {
            State::Absent => "not started yet",
            State::Running => "running",
            State::Stopped => "stopped",
            State::Other(other) => other,
        }
    );
    let row = |label: &str, text: &str| println!("  {label:<8} {text}");
    let mut review = None;
    for (i, project) in env.config.projects.iter().enumerate() {
        let detail = match (project.mode, pending(env, project)) {
            (Mode::Copy, Some(count)) if count > 0 => {
                review.get_or_insert(&project.name);
                format!("private copy, {count} change(s) to review")
            }
            (Mode::Copy, Some(_)) => "private copy, nothing to apply".into(),
            (Mode::Live, _) if crate::env::is_settings(&project.path) => {
                "read/write, used by programs on this computer".into()
            }
            (mode, _) => mode.access().to_string(),
        };
        row(
            if i == 0 { "Shares" } else { "" },
            &format!("{} ({detail})", crate::env::tilde(&project.path)),
        );
    }
    if env.config.projects.is_empty() {
        row("Shares", "nothing");
    }
    let mut sign_in = None;
    let mut reachable = true;
    if running {
        let agents: Vec<String> = probe(guest)
            .into_iter()
            .filter(|(_, auth, _)| !matches!(auth.as_str(), "missing" | ""))
            .map(|(agent, auth, version)| {
                let signed = match auth.as_str() {
                    "yes" => " (signed in)",
                    "no" => {
                        sign_in.get_or_insert(agent);
                        " (not signed in)"
                    }
                    _ => "",
                };
                format!("{} {}{signed}", agent.name(), short_version(&version))
            })
            .collect();
        row(
            "Agents",
            &if agents.is_empty() {
                "none installed yet".into()
            } else {
                agents.join(", ")
            },
        );
        reachable = ssh::config_path(env).exists() && ssh::reachable(env);
        row(
            "SSH",
            &format!(
                "{}, port {} on this computer only{}",
                ssh::alias(env),
                env.config.ssh_port,
                if reachable { "" } else { " (not reachable)" }
            ),
        );
    }
    let name = &env.name;
    let next = if state != State::Absent && spec != guest.spec()? {
        for line in changed_briefly(guest, &spec)? {
            println!("{line}");
        }
        format!("Apply changed settings with {}.", hint(name, "reload"))
    } else if !running {
        format!("Start it with {}.", hint(name, ""))
    } else if !reachable {
        format!("Repair SSH access with {}.", hint(name, "up"))
    } else if let Some(copy) = review {
        format!(
            "Review the changes with {}.",
            hint(name, &format!("diff {copy}"))
        )
    } else if env.config.projects.is_empty() {
        format!("Share a folder with {}.", hint(name, "share PATH"))
    } else if let Some(agent) = sign_in {
        format!(
            "Sign in with {}.",
            hint(name, &format!("login {}", agent.command()))
        )
    } else {
        format!("Use it from other apps with {}.", hint(name, "connect"))
    };
    println!("{next}");
    other_dungeons(name)?;
    Ok(0)
}

/// What a reload would change, under a heading.
fn changed_briefly(guest: &Guest<'_>, spec: &str) -> Result<Vec<String>> {
    let Some(old) = guest.recorded_args(spec) else {
        return Ok(vec!["Settings changed.".into()]);
    };
    let changes = describe_changes(guest.env, &old, &guest.create_args()?);
    let mut lines = vec!["Settings changed:".to_string()];
    lines.extend(changes.iter().map(|line| format!("  {}", ui::clean(line))));
    Ok(lines)
}

/// One line per dungeon other than `current`.
fn other_dungeons(current: &str) -> Result<()> {
    let others: Vec<String> = crate::env::list()?
        .into_iter()
        .filter(|name| name != current)
        .collect();
    if others.is_empty() {
        return Ok(());
    }
    println!("\nOther dungeons (use -d NAME):");
    for name in others {
        let line = Env::load(&name).and_then(|env| {
            let state = match Guest::new(&env).state()?.0 {
                State::Absent => "not started".to_string(),
                State::Running => "running".into(),
                State::Stopped => "stopped".into(),
                State::Other(other) => other,
            };
            let shares: Vec<String> = env
                .config
                .projects
                .iter()
                .map(|p| crate::env::tilde(&p.path))
                .collect();
            Ok(if shares.is_empty() {
                state
            } else {
                format!("{state}, shares {}", shares.join(", "))
            })
        });
        match line {
            Ok(line) => println!("  {name:<8} {line}"),
            Err(e) => println!("  {name:<8} not usable: {e}"),
        }
    }
    Ok(())
}

/// Name dungeons whose container does not match this build or their settings.
fn outdated() -> Result<i32> {
    for name in crate::env::list()? {
        let stale = Env::load(&name).and_then(|env| {
            let guest = Guest::new(&env);
            let (state, spec) = guest.state()?;
            Ok(state != State::Absent && spec != guest.spec()?)
        });
        if stale.unwrap_or(false) {
            println!("Dungeon {name:?} needs {}.", hint(&name, "reload"));
        }
    }
    Ok(0)
}

/// The number in text such as `opencode v2.6.7` or `2.1.357 (Claude Code)`.
fn short_version(text: &str) -> &str {
    text.split_whitespace()
        .map(|word| word.trim_start_matches('v'))
        .find(|word| word.starts_with(|c: char| c.is_ascii_digit()))
        .unwrap_or("")
}

/// Each agent with its sign-in state (`yes`, `no`, `unknown`, `missing`) and version.
fn probe(guest: &Guest<'_>) -> Vec<(Harness, String, String)> {
    let out = guest
        .script(PROBE, &[], None, 60)
        .ok()
        .map(|(_, out)| out)
        .unwrap_or_default();
    Harness::ALL
        .into_iter()
        .map(|harness| {
            let line = out
                .lines()
                .find(|l| l.starts_with(&format!("{}|", harness.command())))
                .unwrap_or("");
            let mut parts = line.splitn(3, '|').skip(1);
            let auth = parts.next().unwrap_or("").to_string();
            let version = parts
                .next()
                .unwrap_or("")
                .chars()
                .filter(|c| c.is_ascii_graphic() || *c == ' ')
                .take(60)
                .collect();
            (harness, auth, version)
        })
        .collect()
}

fn status_details(guest: &Guest<'_>) -> Result<i32> {
    let env = guest.env;
    let (state, spec) = guest.state()?;
    let drift = state != State::Absent && spec != guest.spec()?;
    let state_text = match &state {
        State::Absent => format!("absent (run {})", hint(&env.name, "up")),
        State::Running => "running".into(),
        State::Stopped => format!("stopped (run {})", hint(&env.name, "up")),
        State::Other(s) => s.clone(),
    };
    println!("Dungeon      {} ({})", env.name, env.dir.display());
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
            hint(&env.name, "reload")
        );
    }
    let volume = if guest.volume_present()? {
        "present"
    } else {
        "created on next up"
    };
    println!(
        "Home         {} -> {} ({volume}; separate from this computer's home)",
        guest.volume(),
        guest_home()
    );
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
                "{} (safe copy of {}{})",
                env.copy_dir(project).display(),
                project.path.display(),
                match pending(env, project) {
                    Some(0) => ", nothing to apply".into(),
                    Some(count) => format!(", {count} change(s) to review"),
                    None => String::new(),
                }
            )
        } else {
            project.path.display().to_string()
        };
        println!(
            "{label:<12} {source} -> {} ({})",
            env.guest_path(project),
            project.mode.describe()
        );
    }
    let imported = if env.config.opencode_import.is_empty() {
        "nothing imported".to_string()
    } else {
        format!("{} (read-only copy)", env.config.opencode_import.join(", "))
    };
    if import::shared(env) {
        println!("OpenCode cfg shared with this computer (~/.config/opencode)");
    } else {
        println!(
            "OpenCode cfg {}: {imported}",
            env.config.config_mode().label()
        );
    }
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
    for (i, (harness, auth, version)) in probe(guest).into_iter().enumerate() {
        let label = if i == 0 { "Agents" } else { "" };
        let name = harness.command();
        let login = hint(&env.name, &format!("login {name}"));
        let text = match auth.as_str() {
            "missing" | "" => format!(
                "not installed: {}",
                hint(&env.name, &format!("update agent {name}"))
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
    ui::note(&format!(
        "The dungeon runs OpenCode {guest_version}. Installing the latest client into Dungeon's private directory to match; OpenCode on your PATH is not changed."
    ));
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
            "could not install the stable OpenCode client; use `dungeon run opencode` instead",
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
            "OpenCode is not installed in the dungeon: run {} (or open it with {})",
            hint(&env.name, "update agent opencode"),
            hint(&env.name, "--agent opencode")
        )));
    }
    let (client, host_version) = attach_client(version_number(guest_version))?;
    if version_number(guest_version) != host_version {
        ui::warn(&format!(
            "OpenCode here ({host_version}) and in the dungeon ({guest_version}) differ; update one if attachment fails"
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
                return Err(Error::new(
                    "the OpenCode server in the dungeon did not become ready",
                ));
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
        ui::ok(&format!("Attached to OpenCode in the dungeon at {url}"));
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
            "could not confirm that the OpenCode server stopped; {} stops everything",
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
    fn agent_menu_accepts_numbers_names_and_enter() {
        use super::{Harness, agent_answer};
        assert_eq!(agent_answer(""), Some(Harness::Opencode));
        assert_eq!(agent_answer("2"), Some(Harness::Claude));
        assert_eq!(agent_answer("Codex"), Some(Harness::Codex));
        assert_eq!(agent_answer("4"), None);
    }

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
        assert_eq!(menu_order(None), Client::MENU);
        let preferred = menu_order(Some(Client::Vscode));
        assert_eq!(preferred[0], Client::Vscode);
        assert_eq!(preferred.len(), Client::MENU.len() + 1);
        assert_eq!(menu_order(Some(Client::Ssh)).len(), Client::MENU.len());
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
