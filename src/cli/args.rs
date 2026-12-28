//! Command-line arguments and the everyday help text.

use super::*;

/// The everyday commands. `dungeon help --all` lists everything.
pub(super) const HELP: &str = "\
A persistent container for your coding agents

Usage: dungeon [PATH]        open your agent, here or in PATH

  share PATH     share a folder with the dungeon (--read-only to protect it)
  unshare PATH   stop sharing it
  connect        use it from desktop apps, VS Code or another computer
  status         what is running, shared and signed in
  reload         restart it to apply changes
  update         update the agents and the system
  stop           stop it; everything is kept

Safe mode, on a private copy of a folder:
  dungeon --safe PATH, then: diff, apply or discard

Options:
  -d NAME        use another dungeon, with its own home and logins
  --agent NAME   open opencode, claude or codex
  -y, --yes      skip approval prompts; stopping running work still asks
  -v, --verbose  show full build and install output

Options of one command:  dungeon COMMAND --help
Everything:              dungeon help --all
Tab completion:          dungeon completion install
";

#[derive(Parser)]
#[command(
    name = "dungeon",
    version = env!("DUNGEON_VERSION"),
    about = "A persistent container for your coding agents",
    disable_help_subcommand = true
)]
pub(super) struct Cli {
    /// Dungeon to use (default: see `dungeon config`)
    #[arg(
        short = 'd',
        long = "dungeon",
        short_alias = 'e',
        alias = "env",
        display_order = 900,
        value_name = "NAME",
        add = ArgValueCandidates::new(dungeon_names),
        global = true
    )]
    pub(super) dungeon: Option<String>,
    /// Stream image build and npm output instead of a progress line (before any
    /// command: `dungeon -v up`)
    #[arg(short, long)]
    pub(super) verbose: bool,
    /// Agent to open (default: your remembered choice; remembered if none is set)
    #[arg(
        long = "agent",
        visible_alias = "harness",
        value_enum,
        value_name = "AGENT"
    )]
    pub(super) harness: Option<Harness>,
    /// Your OpenCode settings in the dungeon: follow (offer changes for review),
    /// copy (keep the imported ones), renew (review them again once) or none
    #[arg(long, value_enum, value_name = "MODE")]
    pub(super) config: Option<ConfigArg>,
    /// Sign in inside this dungeon (browser: Codex browser OAuth instead of a device code)
    /// or skip sign-in and keep any existing login
    #[arg(long, value_enum)]
    pub(super) auth: Option<Auth>,
    /// Approve sharing (or, with --safe, copying) PATH and changed settings
    /// without prompting. Stopping running sessions still asks
    #[arg(short = 'y', long)]
    pub(super) yes: bool,
    /// Safe mode: work on a private copy of PATH (default: this directory) instead of
    /// the live files. Review with `dungeon diff`, write back with `dungeon apply`
    #[arg(long)]
    pub(super) safe: bool,
    /// Folder to open; it is shared only when named here (or with `share`)
    #[arg(value_hint = clap::ValueHint::DirPath)]
    pub(super) path: Option<PathBuf>,
    #[command(subcommand)]
    pub(super) command: Option<Cmd>,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(super) enum Auth {
    Login,
    Browser,
    Skip,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(super) enum ConfigArg {
    Follow,
    Copy,
    Renew,
    None,
}

#[derive(Subcommand)]
pub(super) enum Cmd {
    /// Share a folder with the dungeon, read/write unless --read-only
    #[command(
        arg_required_else_help = true,
        after_help = "Examples:\n\
                      \x20 dungeon share ~/src/app               agents can edit it\n\
                      \x20 dungeon share ~/docs --read-only      agents can only read it\n\
                      \x20 dungeon --safe ~/src/app              agents work on a copy instead"
    )]
    Share {
        /// Folder to share. Share it again to change its access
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
    #[command(arg_required_else_help = true)]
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
    /// Restart the dungeon to apply changes. Logins, sessions and files are kept
    #[command(
        after_help = "It shows what changes and asks first. To also get new versions, use `dungeon update`."
    )]
    Reload {
        /// The default; accepted for scripts written before `update` existed
        #[arg(long, hide = true)]
        quick: bool,
        /// Do not ask before applying changes. Stopping running work still asks
        #[arg(short = 'y', long)]
        yes: bool,
    },
    /// Update the agents and the system image, then restart the dungeon
    #[command(
        args_conflicts_with_subcommands = true,
        after_help = "Examples:\n\
                      \x20 dungeon update                  everything: agents, image, restart\n\
                      \x20 dungeon update agent            only the agents, without a restart\n\
                      \x20 dungeon update agent codex      add or update one agent\n\
                      \x20 dungeon update self             Dungeon itself, if built from source"
    )]
    Update {
        /// Do not ask before applying changes. Stopping running work still asks
        #[arg(short = 'y', long)]
        yes: bool,
        #[command(subcommand)]
        target: Option<UpdateCmd>,
    },
    /// Sign an agent in; the login stays in the dungeon
    #[command(
        arg_required_else_help = true,
        after_help = "Examples:\n\
                      \x20 dungeon login claude\n\
                      \x20 dungeon login codex --browser     when device codes are disabled"
    )]
    Login {
        /// Agent to sign in; it is installed first if needed
        #[arg(value_enum, value_name = "AGENT")]
        harness: Harness,
        /// Use browser OAuth for Codex instead of the default device code
        #[arg(long)]
        browser: bool,
    },
    /// Start the dungeon without opening an agent
    #[command(visible_alias = "start")]
    Up,
    /// Stop the dungeon; logins, sessions and files are kept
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
        /// Most processes and threads it may run (default: the engine's own limit)
        #[arg(long, value_name = "N", value_parser = clap::value_parser!(u32).range(64..))]
        pids_limit: Option<u32>,
        /// Keep agents from changing Git settings and hooks in shared folders, for
        /// repositories you don't trust
        #[arg(long)]
        git_guard: bool,
    },
    /// List shared folders and copies, or add and remove them without restarting
    #[command(subcommand)]
    Project(ProjectCmd),
    /// Copy your OpenCode settings into the dungeon, read-only, after a review
    #[command(
        arg_required_else_help = true,
        after_help = "Examples:\n\
                      \x20 dungeon import opencode                  the usual settings\n\
                      \x20 dungeon import opencode --add plugins    also your plugins\n\
                      \x20 dungeon share ~/.config/opencode         share them live instead"
    )]
    Import {
        /// Whose settings to copy
        #[arg(value_enum, value_name = "AGENT")]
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
    #[command(after_help = "Examples:\n\
                      \x20 dungeon config                  show your defaults\n\
                      \x20 dungeon config agent claude     what `dungeon` opens\n\
                      \x20 dungeon config default work     what commands use without -d")]
    Config {
        #[command(subcommand)]
        change: Option<ConfigCmd>,
    },
    /// Delete the dungeon with its home: logins, sessions, agents and settings
    Destroy {
        /// Delete without asking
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
    #[command(
        arg_required_else_help = true,
        after_help = "Examples:\n\
                      \x20 dungeon exec git status\n\
                      \x20 dungeon exec -- npm test --watch"
    )]
    Exec {
        /// Command and its arguments; it runs in the current folder if that is shared
        #[arg(required = true, trailing_var_arg = true, allow_hyphen_values = true)]
        command: Vec<String>,
    },
    /// Run an agent with your own arguments
    #[command(
        arg_required_else_help = true,
        after_help = "Examples:\n\
                      \x20 dungeon run claude --continue\n\
                      \x20 dungeon run opencode run 'fix the tests'"
    )]
    Run {
        /// Agent to run
        #[arg(value_enum, value_name = "AGENT")]
        harness: Harness,
        /// Arguments passed on to the agent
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
        /// Replace Dungeon's own key for this dungeon
        #[arg(long)]
        rotate: bool,
        /// Allow another Ed25519 public key, for example for an SSH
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
        arg_required_else_help = true,
        after_help = "Example: a server on port 3000 in the running dungeon `work`:\n\
                      \x20 dungeon -d work tunnel 3000 --local-port 13000\n\
                      Then connect to 127.0.0.1:13000 on this computer.\n\n\
                      The local port defaults to the same number. If it is in use, SSH exits;\n\
                      choose a free --local-port. The server may listen on 127.0.0.1 or ::1.\n\
                      The tunnel does not check that it is ready. Press Ctrl-C to stop.\n\
                      Other local users can reach the local port, so keep the server's own authentication."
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
    /// Set up tab completion, or print it for your shell
    #[command(
        arg_required_else_help = true,
        after_help = "Examples:\n\
                      \x20 dungeon completion install     set it up for the shell you use\n\
                      \x20 dungeon completion zsh         only print the script, to set it up yourself"
    )]
    Completion {
        /// `install` sets it up; a shell name prints its script
        #[arg(value_name = "ACTION", value_parser = ["install", "bash", "zsh", "fish"])]
        shell: String,
        /// Install without asking
        #[arg(short = 'y', long)]
        yes: bool,
    },
    /// Show help for everything (--all) or one command
    Help {
        /// List every command and option
        #[arg(long)]
        all: bool,
        /// Command to explain, for example `share` or `config agent`
        command: Vec<String>,
    },
}

#[derive(Subcommand)]
pub(super) enum ConfigCmd {
    /// Choose the agent `dungeon` opens
    #[command(arg_required_else_help = true)]
    Agent {
        /// Agent to open from now on
        #[arg(value_enum, value_name = "AGENT")]
        agent: Harness,
    },
    /// Choose the dungeon that commands use without -d
    #[command(arg_required_else_help = true)]
    Default {
        /// One of the names in `dungeon list`
        #[arg(value_name = "DUNGEON", add = ArgValueCandidates::new(dungeon_names))]
        name: String,
    },
    /// Start running dungeons again after this computer restarts
    Boot,
}

#[derive(Subcommand)]
pub(super) enum ProjectCmd {
    /// Share a folder at the next `dungeon reload`, read/write by default
    #[command(arg_required_else_help = true)]
    Add {
        /// Folder to share
        path: PathBuf,
        /// Name for Dungeon commands (default: folder name)
        #[arg(long)]
        name: Option<String>,
        /// Copy the folder once into private storage; agents write only the copy
        #[arg(long, visible_alias = "safe", conflicts_with = "readonly")]
        copy: bool,
        /// Let the dungeon read the folder but not change it
        #[arg(long)]
        readonly: bool,
    },
    /// Stop sharing a folder, by name or path, at the next `dungeon reload`
    #[command(arg_required_else_help = true)]
    Remove {
        /// Folder, or its name in `dungeon project list`
        project: String,
        /// Required for a copy: delete the copy and any changes in it
        #[arg(long)]
        delete_copy: bool,
    },
    /// List shared folders and safe copies
    List,
}

#[derive(Subcommand)]
pub(super) enum ConnectCmd {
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
    /// Setup (optional): allow your own Ed25519 key (same as `key --add`)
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

#[derive(Subcommand)]
pub(super) enum UpdateCmd {
    /// Install or update only the agents (default: all)
    #[command(name = "agent", visible_alias = "harness")]
    Harness {
        /// Agents to install or update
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
pub(super) enum ImportHarness {
    Opencode,
}
