//! Runs the typed command: picks the dungeon it means and dispatches to `cli/*.rs`.

mod args;
mod completion;
mod connect;
mod facts;
mod folders;
mod lifecycle;
mod login;
mod network;
mod open;
mod status;
mod versions;

use crate::engine::{Engine, EngineChoice, Guest, State};
use crate::env::{Config, ConfigMode, Env, Harness, Mode, SCHEMA};
use crate::network::Range;
use crate::paths::guest_home;
use crate::settings::{self, Settings};
use crate::{Error, Result, copy, import, question, ssh, ui};
use args::*;
use clap::{CommandFactory, FromArgMatches, Parser, Subcommand, ValueEnum};
use clap_complete::engine::{ArgValueCandidates, CompletionCandidate};
use completion::*;
use connect::*;
use facts::*;
use folders::*;
use lifecycle::*;
use login::*;
use network::*;
use open::*;
use status::*;
use std::path::{Path, PathBuf};
use versions::*;

/// The guest user's own login shell.
const SHELL: &str =
    r#"shell=$(getent passwd "$(id -u)" | cut -d: -f7); exec "${shell:-/bin/sh}" -l"#;

pub(crate) fn run() -> Result<i32> {
    // Answers the shell and exits when it asks for completions.
    clap_complete::CompleteEnv::with_factory(Cli::command)
        .var(COMPLETE)
        .complete();
    let cli = Cli::from_arg_matches(&Cli::command().override_help(crate::HELP).get_matches())
        .unwrap_or_else(|e| e.exit());
    if let Some(Cmd::Help { all, command }) = &cli.command {
        return help(*all, command);
    }
    if let Some(Cmd::Completion { shell, yes }) = &cli.command {
        if shell == "install" {
            return install_completion(*yes);
        }
        return completion(shell);
    }
    ui::init(cli.verbose);
    question::init(cli.ask)?;
    if let Some(Cmd::Config {
        change: Some(ConfigCmd::Edit),
    }) = &cli.command
    {
        return edit_settings();
    }
    // Before anything else, so that a mistake in it stops every other command.
    let implicit = implicit_name(&Settings::load()?, cli.path.as_deref());
    let _ = NAMED.set(cli.dungeon.is_some());
    let name = cli.dungeon.unwrap_or_else(|| implicit.clone());
    let _ = IMPLICIT.set(implicit);
    crate::env::validate_name(&name)?;
    let Some(command) = cli.command else {
        if question::token().is_some() {
            return Err(Error::new("opening an agent needs a terminal"));
        }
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
    if let Some(path) = cli.path.as_deref().filter(|p| !p.exists()) {
        return Err(unknown_command(path));
    }
    if cli.path.is_some()
        || cli.harness.is_some()
        || cli.config.is_some()
        || cli.auth.is_some()
        || cli.yes
        || cli.safe
    {
        return Err(Error::new(
            "PATH, --agent, --config, --auth, --safe and --yes are for opening an agent; leave them out when you name a command",
        ));
    }
    match command {
        Cmd::Update {
            check: true, json, ..
        } => check_updates(json),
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
        Cmd::Network(change) => network(&name, change),
        Cmd::Init {
            engine,
            projects,
            image,
            ssh_port,
            limits,
        } => init(&name, engine, projects, image, ssh_port, limits),
        Cmd::List { json: false } => list(),
        Cmd::List { json: true } => list_json(),
        Cmd::Config { change } => configure(change),
        Cmd::Status { outdated: true, .. } => outdated(),
        Cmd::Status { json: true, .. } => status_json(&name),
        Cmd::Status { .. } if !exists(&name)? => {
            println!("{}: does not exist yet", ui::name(&name));
            ui::say_out(&format!("Create it with {}.", hint(&name, "")));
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
            let mut env = Env::load(&name)?;
            let project = pick_copy(&env, project)?;
            let index = find_copy(&env, &project)?;
            let pending = pending(&env, &env.config.projects[index]);
            let version = copy_version(&env, &env.config.projects[index]);
            if let Some(count) = pending.filter(|count| *count > 0) {
                ui::warn(&format!(
                    "This loses {} you have not applied. See what changed with {}.",
                    ui::count(count, "change"),
                    hint(&name, &format!("diff {project}"))
                ));
            }
            // Only a warning, so a container engine that does not answer is no obstacle.
            name_work(
                "Work is still running in the dungeon, maybe in this copy:",
                &Guest::new(&env).sessions().unwrap_or_default(),
            );
            if !yes
                && !import::confirm_loss(&format!("Type yes to delete the safe copy {project}: "))?
            {
                return Err(Error::new("cancelled; nothing changed"));
            }
            if version != copy_version(&env, &env.config.projects[index]) {
                return Err(Error::new(format!(
                    "another command changed the safe copy {project} just now, so nothing was deleted. Run this again"
                )));
            }
            discard(&mut env, index)?;
            Ok(0)
        }
        Cmd::Connect { to } => connect(&name, to),
        Cmd::Import {
            harness: ImportHarness::Opencode,
            entries,
            yes,
            add,
            remove,
        } => {
            let mut env = Env::load(&name)?;
            // Before anything is saved: applying it needs a working engine.
            Guest::new(&env).state()?;
            if remove {
                env.config.opencode_config = Some(ConfigMode::None);
                import::remove(&mut env)?;
                apply_import(&env, yes)?;
                ui::note(&format!(
                    "plugins you installed from npm stay in the dungeon. Remove one with {}, with its name as you added it.",
                    hint(&name, "exec -- opencode plugin remove NAME")
                ));
                return Ok(0);
            }
            let imported = import::import(&mut env, &entries, yes, add)?;
            if imported.copied {
                apply_import(&env, yes)?;
            }
            install_packages(&mut env, imported.packages)
        }
        command => {
            let mut env = Env::load(&name)?;
            if let Cmd::Update {
                target: Some(UpdateCmd::Harness { harnesses }),
                ..
            } = &command
                && env.config.select(&or_all(harnesses))
            {
                // Before it is saved: installing them needs a working engine.
                Guest::new(&env).state()?;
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

fn help(all: bool, names: &[String]) -> Result<i32> {
    let mut root = Cli::command();
    root.build();
    let mut command = &mut root;
    for name in names {
        command = command
            .find_subcommand_mut(name)
            .ok_or_else(|| Error::new(format!("no command {name:?}; see `dungeon help --all`")))?;
    }
    if names.is_empty() && !all {
        print!("{}", crate::HELP);
        return Ok(0);
    }
    let text = command.render_help();
    if ui::styled_out() {
        print!("{}", text.ansi());
    } else {
        print!("{text}");
    }
    Ok(0)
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

/// Without `-d`: `DUNGEON_ENV`, then the one `config.toml` names for
/// PATH or the working directory, then the one that shares that folder, then the
/// default, then the only dungeon there is, then `default`. Project files are not read.
fn implicit_name(settings: &Settings, path: Option<&Path>) -> String {
    if let Ok(name) = std::env::var("DUNGEON_ENV") {
        return name;
    }
    let dir = match path {
        Some(path) => std::fs::canonicalize(path).ok(),
        None => std::env::current_dir()
            .ok()
            .and_then(|p| std::fs::canonicalize(p).ok()),
    };
    let name = fallback_name(settings.at(dir.as_deref()).dungeon.as_deref());
    match dir {
        Some(dir) if !settings.names_dungeon(&dir) => only_sharing(&dir, &name).unwrap_or(name),
        _ => name,
    }
}

/// The one dungeon that has `dir`, shared or as a safe copy. None if `usual` has it too,
/// or if several others do, since either would be a guess.
fn only_sharing(dir: &Path, usual: &str) -> Option<String> {
    let has = |name: &str| {
        Env::load(name).is_ok_and(|env| env.mapped(dir).is_some() || env.copied(dir).is_some())
    };
    if has(usual) {
        return None;
    }
    let mut others = crate::env::list()
        .ok()?
        .into_iter()
        .filter(|name| has(name));
    others.next().filter(|_| others.next().is_none())
}

/// The dungeon that commands use outside shared folders.
fn usual_name(settings: &Settings) -> String {
    std::env::var("DUNGEON_ENV")
        .unwrap_or_else(|_| fallback_name(settings.default_dungeon.as_deref()))
}

fn fallback_name(chosen: Option<&str>) -> String {
    if let Some(name) = chosen {
        return name.into();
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
    let here = std::env::current_dir()
        .ok()
        .and_then(|p| std::fs::canonicalize(p).ok());
    let mut cwd = match &here {
        Some(here) => env.guest_cwd(here),
        None => guest_home().into(),
    };
    if matches!(
        command,
        Cmd::Shell
            | Cmd::Ssh { .. }
            | Cmd::Code { .. }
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
    // In safe mode, work in the copy, as `dungeon` does.
    if matches!(
        command,
        Cmd::Shell | Cmd::Code { .. } | Cmd::Exec { .. } | Cmd::Run { .. }
    ) && let Some(here) = here.filter(|here| env.mapped(here).is_none())
        && let Some((project, path)) = env.copied(&here)
        && let Ok(rest) = here.strip_prefix(&project.path)
    {
        let source: PathBuf = env.copy_dir(&project).join(rest).components().collect();
        cwd = in_guest(env, &source, &path, Some(&project))?;
    }
    match command {
        Cmd::Up => {
            guest.up()?;
            ui::ok(&format!(
                "Dungeon {:?} is running. See {}.",
                env.name,
                hint(&env.name, "status")
            ));
            Ok(0)
        }
        Cmd::Down => {
            // No open terminal shows these agents, so they are easily forgotten.
            if Settings::load()?.keep_running {
                let sessions = guest.sessions()?;
                if !sessions.is_empty() && !approve_stop(false, &sessions, "stop the dungeon")? {
                    return Err(Error::new("cancelled; the dungeon keeps running"));
                }
            }
            if guest.down()? {
                ui::ok(&format!(
                    "Stopped dungeon {:?}. Logins, sessions and files are kept.",
                    env.name
                ));
            } else {
                eprintln!("Dungeon {:?} is not running.", env.name);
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
            // The engine's own message for a missing program is hard to read.
            let start = r#"command -v "$1" >/dev/null || exit 127; exec "$@""#;
            let mut argv = ["sh", "-c", start, "sh", harness.command()]
                .map(String::from)
                .to_vec();
            argv.extend(args);
            let code = guest.exec(&argv, &cwd, &[])?;
            if code == 127 {
                ui::say(&format!(
                    "{} is not installed in this dungeon. Install it with {}.",
                    harness.name(),
                    hint(&env.name, &format!("update agent {}", harness.command()))
                ));
            }
            Ok(code)
        }
        Cmd::Login { .. } => unreachable!(),
        Cmd::Update {
            target: Some(UpdateCmd::Harness { harnesses }),
            ..
        } => update_harnesses(&guest, &or_all(&harnesses)),
        Cmd::Update {
            target: None, yes, ..
        } => {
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
        Cmd::Ssh { args } => ssh::ssh(env, &args),
        Cmd::SshConfig => {
            require_ssh(env)?;
            ssh::ensure_name(env)?;
            print!("{}", ssh::render_config(env));
            ui::say(&format!(
                "Written to {}. For VS Code or plain `ssh {}`, add this line near the top\n\
                 of your SSH config, before any Host or Match block:\n  Include {}\n\
                 For a client that uses your own key, run {}.",
                ssh::config_path(env).display(),
                ssh::name(env),
                crate::paths::root()?.join("ssh_config").display(),
                hint(&env.name, "key --add")
            ));
            Ok(0)
        }
        Cmd::Key {
            rotate,
            add,
            via_host,
            remove,
            clear_extra,
        } => {
            if let Some(file) = remove {
                let key = named_key(&file)?;
                let known = ssh::forget(env, &key)?;
                ssh::shut_out(env, Some(&key))?;
                if known {
                    refresh_access(&guest, None)?;
                } else {
                    eprintln!("Key {} was not allowed.", key.fingerprint);
                }
                return Ok(0);
            }
            if let Some(Some(file)) = &add
                && file == Path::new("-")
            {
                let key = ssh::read_public_key_stdin()?;
                ssh::ensure_key(env)?;
                ssh::authorize(env, &key)?;
                if via_host {
                    ssh::let_through(env, &key)?;
                }
                refresh_access(&guest, Some(&key))?;
                return Ok(0);
            }
            if let Some(file) = add {
                let print_own = file.is_some();
                let key = personal_key(env, file)?;
                if via_host {
                    ssh::let_through(env, &key)?;
                }
                return add_personal_key(&guest, &key, print_own);
            }
            if rotate {
                // A running dungeon must learn the new key, or apps are locked out.
                guest.state()?;
                ssh::rotate(env)?;
            } else {
                ssh::ensure_key(env)?;
            }
            if clear_extra {
                crate::paths::write_private(&env.dir.join("extra_keys"), b"")?;
                ssh::shut_out(env, None)?;
            }
            if rotate || clear_extra {
                refresh_access(&guest, None)?;
            }
            print_own_key(env);
            Ok(0)
        }
        Cmd::Code { .. } if crate::windows::home().is_some() => connect_windows(env, &cwd),
        Cmd::Code { path } => {
            ssh::ensure_name(env)?;
            let shared = crate::paths::root()?.join("ssh_config");
            let setup = format!(
                "VS Code needs the Remote - SSH extension and one of these (Dungeon edits neither):\n  \
                 add `Include {shared}` near the top of ~/.ssh/config, before any Host block, or\n  \
                 set the Remote.SSH: Config File setting to {shared}\n\
                 then connect to host {}.",
                ssh::name(env),
                shared = shared.display(),
            );
            if !on_path("code") {
                ui::say(&format!(
                    "VS Code's `code` command is not on PATH, so nothing was opened.\n{setup}"
                ));
                return Ok(1);
            }
            let status = std::process::Command::new("code")
                .arg("--remote")
                .arg(format!("ssh-remote+{}", ssh::name(env)))
                .arg(path.unwrap_or(cwd))
                .stdin(std::process::Stdio::null())
                .status()?;
            ui::say(&setup);
            Ok(crate::engine::exit_code(status))
        }
        Cmd::Tunnel { port, local_port } => {
            require_ssh(env)?;
            let local = local_port.unwrap_or(port);
            eprintln!(
                "Forwarding 127.0.0.1:{local} on this computer to port {port} in the dungeon. Press Ctrl-C to stop."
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
        Cmd::Init { .. }
        | Cmd::List { .. }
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
        | Cmd::Network(_)
        | Cmd::Import { .. } => unreachable!(),
    }
}

fn configure(change: Option<ConfigCmd>) -> Result<i32> {
    match change {
        Some(ConfigCmd::Edit) => unreachable!("run() handles it"),
        Some(ConfigCmd::Agent { agent }) => {
            settings::set_agent(agent)?;
            ui::ok(&format!("`dungeon` now opens {}.", agent.name()));
        }
        Some(ConfigCmd::Default { name }) => {
            crate::env::validate_name(&name)?;
            if !exists(&name)? {
                return Err(Error::new(format!(
                    "there is no dungeon {name:?}. See `dungeon list`"
                )));
            }
            settings::set_default_dungeon(&name)?;
            ui::ok(&format!(
                "Commands now use dungeon {name:?} unless you name another with -d."
            ));
        }
        Some(ConfigCmd::Boot) => return start_at_boot(),
        None => {
            let settings = Settings::load()?;
            let row = |label: &str, text: &str| ui::row(&format!("{label:<8}"), text);
            row(
                "Agent",
                &format!(
                    "{} (change: `dungeon config agent NAME`)",
                    settings.agent.map_or("not chosen yet", Harness::name)
                ),
            );
            row(
                "Dungeon",
                &format!(
                    "{} (change: `dungeon config default NAME`)",
                    fallback_name(settings.default_dungeon.as_deref())
                ),
            );
            row(
                "Closing",
                if settings.keep_running {
                    "agents keep working when you close the terminal"
                } else {
                    "only OpenCode keeps working when you close the terminal"
                },
            );
            // No dungeon has an empty name, so these are the general ones.
            row(
                "Network",
                &format!("dungeons can reach {}", settings.network("").describe()),
            );
            row("Limits", &settings.limits("").describe());
            let boot = Engine::select(EngineChoice::Auto)
                .ok()
                .and_then(crate::boot::missing);
            row(
                "Boot",
                match boot {
                    Some(missing) if missing.is_empty() => {
                        "dungeons you leave running start again after a reboot"
                    }
                    Some(_) => {
                        "dungeons stay stopped after a reboot (change: `dungeon config boot`)"
                    }
                    None => "decided by the container engine",
                },
            );
            row(
                "File",
                &format!(
                    "{} (change anything: `dungeon config edit`)",
                    crate::paths::tilde(&settings::path()?)
                ),
            );
            let dungeons = crate::env::list()?;
            let differ: Vec<&str> = settings.dungeon.keys().map(String::as_str).collect();
            if !differ.is_empty() {
                println!("Dungeons with settings of their own: {}", differ.join(", "));
            }
            for name in differ.iter().filter(|n| !dungeons.iter().any(|d| d == *n)) {
                ui::warn(&format!(
                    "there is no dungeon {name:?} yet, so its settings do nothing. Check the name with `dungeon list`."
                ));
            }
        }
    }
    Ok(0)
}

/// Open `config.toml` in the user's editor, then check it. This works while the
/// file has a mistake, which stops every other command.
fn edit_settings() -> Result<i32> {
    // A file that cannot be read as settings is still there to be corrected.
    let path = settings::ensure_file()?;
    let editor = ["VISUAL", "EDITOR"]
        .iter()
        .filter_map(|key| std::env::var(key).ok())
        .find(|editor| !editor.trim().is_empty())
        .or_else(|| {
            let known = ["nano", "vim", "vi"].iter().find(|e| on_path(e));
            known.map(|editor| editor.to_string())
        });
    let Some(editor) = editor.filter(|_| interactive()) else {
        println!("{}", path.display());
        return Ok(0);
    };
    let settings = loop {
        // As Git does it: the variable may hold options, such as `code --wait`.
        let status = std::process::Command::new("sh")
            .args(["-c", &format!("{editor} \"$1\""), "sh"])
            .arg(&path)
            .status()?;
        if !status.success() {
            return Err(Error::new(format!(
                "{editor} did not close normally. Your settings are in {}",
                path.display()
            )));
        }
        match Settings::load() {
            Ok(settings) => break settings,
            Err(e) => ui::error(e),
        }
        ui::prompt("Press Enter to correct it now, or Ctrl-C to do it later: ")?;
        if std::io::stdin().read_line(&mut String::new())? == 0 {
            return Ok(1);
        }
    };
    ui::ok("Your settings are saved.");
    let _ = IMPLICIT.set(implicit_name(&settings, None));
    let mut code = 0;
    for name in crate::env::list()? {
        match offer_settings(&name) {
            Ok(true) => {}
            Ok(false) => code = 1,
            // It says so again when it is used.
            Err(e) => ui::warn(&format!("dungeon {name:?} could not be checked: {e}")),
        }
    }
    Ok(code)
}

/// Offer a running dungeon the settings just edited. A stopped one shows them when
/// it is opened. False if a restart failed.
fn offer_settings(name: &str) -> Result<bool> {
    let env = Env::load(name)?;
    let guest = Guest::new(&env);
    let (state, spec) = guest.state()?;
    if state == State::Absent || spec == guest.spec()? {
        return Ok(true);
    }
    if state == State::Running && approve_drift(&guest, &spec, false)? {
        if let Err(e) = restart(&guest) {
            ui::failed(&format!(
                "Dungeon {name:?} did not restart: {e}. Try again with {}.",
                hint(name, "reload")
            ));
            return Ok(false);
        }
        ui::ok(&format!(
            "Restarted dungeon {name:?}. Reconnect any open apps."
        ));
    } else {
        ui::note(&format!(
            "dungeon {name:?} keeps its old settings for now. Apply the new ones with {}.",
            hint(name, "reload")
        ));
    }
    Ok(true)
}

/// Whether someone can type at a terminal. To only ask for a yes, see `question::possible`.
fn interactive() -> bool {
    use std::io::IsTerminal;
    std::io::stdin().is_terminal()
}

fn on_path(program: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|paths| {
        std::env::split_paths(&paths).any(|dir| {
            let Ok(meta) = dir.join(program).metadata() else {
                return false;
            };
            use std::os::unix::fs::PermissionsExt;
            meta.is_file() && meta.permissions().mode() & 0o111 != 0
        })
    })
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

#[cfg(test)]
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
        use super::menu_choice;
        assert_eq!(menu_choice("", 2, &[]), Some(None));
        assert_eq!(menu_choice("1", 2, &[]), Some(Some(0)));
        assert_eq!(menu_choice("2", 2, &[]), Some(Some(1)));
        for retry in ["0", "3", "y", "yes", "-1", "1 2"] {
            assert_eq!(menu_choice(retry, 2, &[]), None, "{retry}");
        }
        let names: [&[&str]; 2] = [&["ssh"], &["code", "vscode"]];
        assert_eq!(menu_choice("SSH", 2, &names), Some(Some(0)));
        assert_eq!(menu_choice("VSCode", 2, &names), Some(Some(1)));
        assert_eq!(menu_choice("tui", 2, &names), None);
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
}
