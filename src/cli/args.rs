//! Command-line arguments and the everyday help text.

use super::*;
use crate::windows::inside;
use clap::builder::{OsStringValueParser, TypedValueParser};

/// A file or folder; on Windows it may be typed the Windows way.
fn path_argument() -> impl TypedValueParser<Value = PathBuf> {
    OsStringValueParser::new().try_map(|text| inside::path_argument(text).map_err(Error::new))
}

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
    /// Ask another program instead of a terminal; see `question.rs`
    #[arg(long, hide = true, global = true, value_name = "TOKEN")]
    pub(super) ask: Option<String>,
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
    #[arg(value_hint = clap::ValueHint::DirPath, value_parser = path_argument())]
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

// Restrictions `init` can put on a new dungeon, all off by default. Not a doc
// comment: clap would show it as the help of `init`.
#[derive(Default, clap::Args)]
pub(super) struct LimitArgs {
    /// Most processes and threads it may run (default: the engine's own limit)
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u32).range(64..))]
    pub(super) pids_limit: Option<u32>,
    /// Keep agents from changing Git settings and hooks in shared folders, for
    /// repositories you don't trust
    #[arg(long)]
    pub(super) git_guard: bool,
    /// Keep programs in it from making containers or sandboxes of their own, which
    /// exposes less of this computer's kernel. Codex's own sandbox stops working
    #[arg(long)]
    pub(super) no_nested_containers: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(super) enum Switch {
    #[value(alias = "true", alias = "yes")]
    On,
    #[value(alias = "false", alias = "no")]
    Off,
}

// Not a doc comment, as for `LimitArgs`.
#[derive(clap::Args)]
pub(super) struct NetworkArgs {
    /// Servers on this computer. Those listening only on 127.0.0.1 are never reachable
    #[arg(long, value_enum)]
    pub(super) localhost: Option<Switch>,
    /// Other devices near you: private, VPN (Tailscale) and link-local addresses
    #[arg(long, value_enum)]
    pub(super) local_network: Option<Switch>,
    /// Everything else. Agents need it to work and to be installed
    #[arg(long, value_enum)]
    pub(super) internet: Option<Switch>,
    /// Always allow an IPv4 address or range (repeatable)
    #[arg(long, value_name = "ADDRESS")]
    pub(super) allow: Vec<Range>,
    /// Never allow an IPv4 address or range (repeatable)
    #[arg(long, value_name = "ADDRESS")]
    pub(super) block: Vec<Range>,
    /// Take an address or range off both lists (repeatable)
    #[arg(long, value_name = "ADDRESS")]
    pub(super) remove: Vec<Range>,
    /// Forget what was set for this dungeon, before applying the other options
    #[arg(long)]
    pub(super) reset: bool,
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
        #[arg(value_hint = clap::ValueHint::DirPath, value_parser = path_argument())]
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
        /// Folder, or its name in `dungeon list`
        #[arg(add = ArgValueCandidates::new(shared_folders), value_parser = inside::folder_argument)]
        path: String,
    },
    /// Show or choose what the dungeon can reach on the network
    #[command(
        after_help = "Without options it shows the current settings. Changing them restarts the dungeon.\n\
                      Blocked addresses win over allowed ones, and both win over the three settings.\n\n\
                      Examples:\n\
                      \x20 dungeon network --localhost off --local-network off    only the internet\n\
                      \x20 dungeon network --allow 192.168.1.50                   that computer as well\n\
                      \x20 dungeon network --block 203.0.113.0/24                 never these\n\
                      \x20 dungeon network --reset                                as for every dungeon\n\n\
                      This is for one dungeon. To limit all of them, use for example\n\
                      `dungeon config set network.local_network off`."
    )]
    Network(NetworkArgs),
    /// Use this dungeon from apps and terminals on this or another computer
    #[command(
        after_help = "Related: `dungeon ssh` opens a shell, `dungeon code` opens VS Code, `dungeon tunnel PORT`\n\
                      reaches a server in the dungeon, and `dungeon key --add` allows your own SSH key.\n\
                      `dungeon status -v` shows the SSH details for any other app."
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
        /// Print everything about this dungeon as JSON, for other programs
        #[arg(long, conflicts_with_all = ["verbose", "outdated"])]
        json: bool,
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
                      \x20 dungeon update self             Dungeon itself, and its desktop app\n\
                      \x20 dungeon update --check          only look for new versions, of everything"
    )]
    Update {
        /// Do not ask before applying changes. Stopping running work still asks
        #[arg(short = 'y', long)]
        yes: bool,
        /// Only say which newer versions there are, for Dungeon and every dungeon. It asks
        /// GitHub and npm, and changes nothing
        #[arg(long, conflicts_with = "yes")]
        check: bool,
        /// With --check: print it as JSON, for other programs
        #[arg(long, requires = "check")]
        json: bool,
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
    /// Safe mode: show what changed in a copy (A added, M modified, D deleted, C conflict)
    Diff {
        /// Copy (default: the copy of this folder, or the only copy)
        #[arg(add = ArgValueCandidates::new(copies))]
        project: Option<String>,
    },
    /// Safe mode: bring a copy's changes back, as a branch if the agent made commits
    Apply {
        /// Copy (default: the copy of this folder, or the only copy)
        #[arg(add = ArgValueCandidates::new(copies))]
        project: Option<String>,
        /// Write the changed files without prompting; commits stay in the copy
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
        #[arg(long = "project", value_name = "PATH", value_parser = path_argument())]
        projects: Vec<PathBuf>,
        /// Use a custom image built FROM Dungeon's own image
        #[arg(long)]
        image: Option<String>,
        /// Local port for SSH
        #[arg(long)]
        ssh_port: Option<u16>,
        #[command(flatten)]
        limits: LimitArgs,
    },
    /// Copy your OpenCode settings into the dungeon, read-only, after a review
    #[command(
        arg_required_else_help = true,
        after_help = "Examples:\n\
                      \x20 dungeon import opencode                  the usual settings\n\
                      \x20 dungeon import opencode --add plugins    also your plugins, with those from npm\n\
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
    /// Show or change your settings
    #[command(after_help = "Examples:\n\
                      \x20 dungeon config                  show your settings\n\
                      \x20 dungeon config edit             change any of them in one file\n\
                      \x20 dungeon config set --help       change one, and what there is\n\
                      \x20 dungeon config agent claude     what `dungeon` opens\n\
                      \x20 dungeon config default work     what commands use outside shared folders")]
    Config {
        /// Print every setting as JSON, for other programs
        #[arg(long)]
        json: bool,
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
    List {
        /// Print them as JSON, for other programs
        #[arg(long)]
        json: bool,
    },
    /// Show the processor time, memory and disk space your dungeons use
    #[command(
        after_help = "It shows all dungeons, or with -d only one. 100% is one processor of this computer, so\n\
                      a busy dungeon can have more. Memory leaves out files that Linux only keeps in case\n\
                      they are read again."
    )]
    Usage {
        /// Also measure the home, the safe copies and the system image of each, which can
        /// take a minute
        #[arg(long)]
        disk: bool,
        /// Print it as JSON, for other programs
        #[arg(long)]
        json: bool,
    },
    /// Check for common problems; changes nothing
    Doctor,
    /// Open a shell in the dungeon, in this folder if it is shared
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
            value_parser = path_argument(),
            num_args = 0..=1,
            conflicts_with_all = ["rotate", "clear_extra"]
        )]
        add: Option<Option<PathBuf>>,
        /// With --add: also let the key through this computer's SSH server, to this
        /// dungeon only. `connect remote` uses this
        #[arg(long, requires = "add")]
        via_host: bool,
        /// Revoke one additional key; `-` reads it from standard input
        #[arg(
            long,
            value_name = "FILE.pub",
            value_parser = path_argument(),
            conflicts_with_all = ["rotate", "add", "clear_extra"]
        )]
        remove: Option<PathBuf>,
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
    /// Set up tab completion, or print it for your shell
    #[command(
        arg_required_else_help = true,
        after_help = "Examples:\n\
                      \x20 dungeon completion install     set it up for the shell you use\n\
                      \x20 dungeon completion zsh         only print the script, to set it up yourself"
    )]
    Completion {
        /// `install` sets it up; a shell name prints its script
        #[arg(value_name = "ACTION", value_parser = ["install", "bash", "zsh", "fish", "powershell"])]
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
    /// Open your settings file, made with every setting explained if there is none.
    /// Without a terminal it only prints where the file is
    Edit,
    /// Change one setting, for everything or only for one dungeon (-d) or folder
    #[command(arg_required_else_help = true, after_help = set_help())]
    Set {
        /// Setting to change; they are listed below
        #[arg(add = ArgValueCandidates::new(setting_keys))]
        key: String,
        /// Its new value. Switches take on or off; lists take several
        #[arg(value_name = "VALUE", required_unless_present_any = ["add", "remove"])]
        values: Vec<String>,
        /// Add to a list and keep what is there
        #[arg(long, value_name = "VALUE", num_args = 1.., conflicts_with = "values")]
        add: Vec<String>,
        /// Take off a list and keep the rest
        #[arg(long, value_name = "VALUE", num_args = 1.., conflicts_with = "values")]
        remove: Vec<String>,
        /// Only for this folder and those in it
        #[arg(long, value_name = "PATH", value_hint = clap::ValueHint::DirPath, value_parser = path_argument())]
        folder: Option<PathBuf>,
    },
    /// Go back to the default for one setting
    #[command(
        arg_required_else_help = true,
        after_help = "With -d or --folder, the dungeon or folder follows your general settings again.\n\
                      `dungeon config set --help` lists the settings."
    )]
    Unset {
        /// Setting to forget
        #[arg(add = ArgValueCandidates::new(setting_keys))]
        key: String,
        /// Only what this folder has of its own
        #[arg(long, value_name = "PATH", value_hint = clap::ValueHint::DirPath, value_parser = path_argument())]
        folder: Option<PathBuf>,
    },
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

/// Where the apps run. Without one, `connect` asks.
#[derive(Clone, Copy, PartialEq, Eq, Subcommand)]
pub(super) enum ConnectCmd {
    /// Another computer: print one line to paste there. It sets up SSH through
    /// this host and shows how to open each agent
    Remote {
        /// Print the setup script itself, which that line fetches and runs
        #[arg(long)]
        script: bool,
        /// Instead, disconnect a computer: revoke its key and remove what was set up
        #[arg(long)]
        undo: bool,
    },
    /// This computer: print one command that sets up SSH here and shows how to open
    /// each agent
    Local {
        /// Instead, remove this dungeon from the apps that were set up
        #[arg(long)]
        undo: bool,
    },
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
    /// Update Dungeon itself, and its desktop app if you have it
    #[command(name = "self")]
    Cli,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(super) enum ImportHarness {
    Opencode,
}
