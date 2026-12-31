//! `connect`: set up SSH for apps on this or another computer. Also `key`.

use super::*;

/// The menu, in order: where the apps run, its label, and answers besides the number.
const PLACES: [(ConnectCmd, &str, &[&str]); 2] = [
    (
        ConnectCmd::Remote {
            script: false,
            undo: false,
        },
        "Another computer",
        &["remote", "another"],
    ),
    (
        ConnectCmd::Local { undo: false },
        "This computer",
        &["local", "this"],
    ),
];

fn show_places() -> [&'static [&'static str]; 2] {
    for (i, (_, label, _)) in PLACES.iter().enumerate() {
        eprintln!("  {}  {label}", ui::command(&(i + 1).to_string()));
    }
    PLACES.map(|(_, _, names)| names)
}

/// Interactive choice among ~/.ssh Ed25519 public keys. Nothing is authorized
/// without an explicit number; Enter or end of input cancels.
pub(super) fn choose_public_key(name: &str, authorized: &str) -> Result<ssh::PublicKey> {
    use std::io::IsTerminal;
    let add = hint(name, "key --add FILE.pub");
    if !std::io::stdin().is_terminal() {
        return Err(Error::new(format!(
            "choosing a key needs a terminal. To name one instead, run {add}"
        )));
    }
    let dir = crate::paths::user_home().join(".ssh");
    let keys = ssh::public_keys(&dir);
    if keys.is_empty() {
        return Err(Error::new(format!(
            "there is no Ed25519 public key in {}. Create one with `ssh-keygen -t ed25519`, or name one with {add}",
            dir.display()
        )));
    }
    ui::section(&format!("Allow an SSH key into dungeon {name:?}"));
    ui::warn("Whoever has this key can use the dungeon's logins and edit the folders you share.");
    for (i, key) in keys.iter().enumerate() {
        let known = authorized.lines().any(|line| line == key.line);
        eprintln!(
            "  {}  {}  {}{}",
            ui::command(&(i + 1).to_string()),
            ui::clean(&key.path.display().to_string()),
            ui::dim(&key.fingerprint),
            if known { "  (already allowed)" } else { "" }
        );
    }
    Ok(keys[choose("Authorize", keys.len(), &[])?].clone())
}

/// `dungeon connect`: starts the dungeon if needed, which never adds folders or
/// logins. Only the menu may create a missing dungeon, after confirmation.
pub(super) fn connect(name: &str, to: Option<ConnectCmd>) -> Result<i32> {
    use std::io::IsTerminal;
    let existed = exists(name)?;
    match to {
        Some(ConnectCmd::Remote { undo: true, script }) => {
            return disconnect(name, existed, true, script);
        }
        Some(ConnectCmd::Local { undo: true }) => return disconnect(name, existed, false, false),
        _ => {}
    }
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
                "say where your apps run: {} or {}",
                hint(name, "connect remote"),
                hint(name, "connect local")
            )));
        }
        None => {
            ui::section(&format!("Connect to dungeon {name:?} from"));
            let names = show_places();
            PLACES[choose("Connect", PLACES.len(), &names)?].0
        }
    };
    if !existed {
        eprintln!(
            "\nDungeon {name:?} does not exist yet. A new one starts empty: it shares none of\n\
             your folders and has no logins. Your own ~/.ssh is not changed."
        );
        if !import::confirm(&format!("Type y to create dungeon {name:?}: "))? {
            return Err(Error::new("cancelled; nothing changed"));
        }
        create(name, None, vec![], None, None, LimitArgs::default())?;
    }
    let env = Env::load(name)?;
    let guest = Guest::new(&env);
    if guest.state()?.0 != State::Running {
        guest.up()?;
    }
    ssh::ensure_name(&env)?;
    set_up(&guest, to, &open_folder(&env))
}

fn set_up(guest: &Guest<'_>, to: ConnectCmd, folder: &str) -> Result<i32> {
    match to {
        ConnectCmd::Local { .. } if crate::windows::home().is_some() => {
            connect_windows(guest.env, folder)
        }
        ConnectCmd::Local { .. } => connect_computer(guest, false, folder),
        ConnectCmd::Remote { script: false, .. } => connect_computer(guest, true, folder),
        ConnectCmd::Remote { script: true, .. } => {
            println!("{}", crate::remote::remote_script(guest.env, folder)?);
            Ok(0)
        }
    }
}

/// The key in a file, or from standard input for `-`.
pub(super) fn named_key(file: &Path) -> Result<ssh::PublicKey> {
    if file == Path::new("-") {
        ssh::read_public_key_stdin()
    } else {
        ssh::read_public_key(file)
    }
}

/// A validated personal key: the named file, or a choice from ~/.ssh.
pub(super) fn personal_key(env: &Env, file: Option<PathBuf>) -> Result<ssh::PublicKey> {
    match file {
        Some(path) => ssh::read_public_key(&path),
        None => choose_public_key(&env.name, &ssh::extra_keys(env)?),
    }
}

/// Store an already validated personal key and apply it: `ssh-copy-id` or the
/// engine on a running guest, otherwise the next `up`. `print_own` keeps the
/// script-facing stdout lines for Dungeon's own key.
pub(super) fn add_personal_key(
    guest: &Guest<'_>,
    key: &ssh::PublicKey,
    print_own: bool,
) -> Result<i32> {
    let env = guest.env;
    ssh::ensure_key(env)?;
    if !ssh::authorize(env, key)? {
        eprintln!("Key {} is already allowed.", key.fingerprint);
    }
    refresh_access(guest, Some(key))?;
    if print_own {
        print_own_key(env);
    }
    client_details(env, &key.path.with_extension(""));
    Ok(0)
}

/// Apply stored SSH access now on a running guest, or report the next `up`.
pub(super) fn refresh_access(guest: &Guest<'_>, added: Option<&ssh::PublicKey>) -> Result<()> {
    let (state, _) = guest.state().map_err(|e| {
        Error::new(format!(
            "the change is saved, but the dungeon may not have it yet. {e}, then run {}",
            hint(&guest.env.name, "up")
        ))
    })?;
    if state != State::Running {
        ui::say(&format!(
            "The dungeon accepts the change after {}.",
            hint(&guest.env.name, "up")
        ));
        return Ok(());
    }
    match added {
        Some(key) if ssh::copy_id(guest, key)? => {
            eprintln!("The running dungeon accepts key {}.", key.fingerprint);
        }
        _ => {
            if added.is_some() && ui::verbose() {
                eprintln!("adding the key directly, without ssh-copy-id.");
            }
            ssh::install_access(guest)?;
            eprintln!("The dungeon's SSH access is up to date.");
        }
    }
    Ok(())
}

/// Dungeon's own key path and fingerprint on stdout, read by scripts.
pub(super) fn print_own_key(env: &Env) {
    println!("{}", ssh::key_path(env).display());
    if let Some(fingerprint) = ssh::fingerprint(env) {
        println!("{fingerprint}");
    }
}

/// Copyable fields for an SSH app that uses the added key. `private` is inferred
/// from the `.pub` name and never read.
fn client_details(env: &Env, private: &Path) {
    let up = hint(&env.name, "up");
    let pin = ssh::host_fingerprint(env);
    let test = match &pin {
        None => format!("available after {up}"),
        Some(_) => test_command(env.config.ssh_port, private, &ssh::known_hosts(env))
            .unwrap_or_else(|| "omitted: the key path cannot be shown as a shell word".into()),
    };
    ui::section("Connect an SSH client with this key");
    for (label, value) in [
        ("Host", "127.0.0.1".to_string()),
        ("Port", env.config.ssh_port.to_string()),
        ("User", "dungeon".to_string()),
        (
            "Key file",
            format!(
                "{} (inferred from the .pub name)",
                ui::clean(&private.display().to_string())
            ),
        ),
        (
            "Host key",
            pin.unwrap_or_else(|| format!("pinned on the next {up}")),
        ),
        ("Test", test),
    ] {
        eprintln!("  {}  {value}", ui::dim(&format!("{label:<8}")));
    }
}

/// A copyable login check that uses only the selected identity and Dungeon's
/// pinned host key: no host SSH config, agent or other identities. None when a
/// path is not UTF-8 or contains control characters.
pub(super) fn test_command(port: u16, identity: &Path, known_hosts: &Path) -> Option<String> {
    Some(format!(
        "ssh -F /dev/null -o IdentitiesOnly=yes -o IdentityAgent=none \
         -o StrictHostKeyChecking=yes -o UserKnownHostsFile={} -p {port} -i {} dungeon@127.0.0.1",
        shell_path(known_hosts)?,
        shell_path(identity)?
    ))
}

/// The guest folder apps should open: the current project, else the first one.
pub(super) fn open_folder(env: &Env) -> String {
    std::env::current_dir()
        .ok()
        .and_then(|dir| std::fs::canonicalize(dir).ok())
        .and_then(|dir| env.mapped(&dir))
        .or_else(|| env.config.projects.first().map(|p| env.guest_path(p)))
        .unwrap_or_else(|| guest_home().into())
}

/// Print what to paste to give a computer the dungeon's SSH name and show how to
/// open each agent with it: one line for another computer, a script for this one.
pub(super) fn connect_computer(guest: &Guest<'_>, remote: bool, folder: &str) -> Result<i32> {
    use std::io::Write;
    let env = guest.env;
    let (command, by_address) = if remote {
        crate::remote::remote_lines(env, false)?
    } else {
        (crate::remote::local_command(env, folder)?, None)
    };
    let place = if remote {
        "in a terminal on that computer (on Windows, Git Bash)"
    } else {
        "in another terminal on this computer"
    };
    ui::section(if remote {
        "Paste this line"
    } else {
        "Paste this whole block"
    });
    eprintln!("Run it {place}.\nIt sets up SSH, tests it and shows how to open each agent.\n");
    if remote && crate::windows::home().is_some() {
        ui::note(
            "this needs Windows' SSH server: Settings > System > Optional features > OpenSSH Server. Start it with `Start-Service sshd` as administrator.",
        );
        eprintln!();
    }
    let mut out = std::io::stdout().lock();
    writeln!(out, "{}", ui::paste(&command))?;
    out.flush()?;
    drop(out);
    eprintln!();
    if let Some(line) = by_address {
        by_address_line(&line);
        eprintln!();
    }
    if !guest
        .script("command -v dungeon-session >/dev/null", &[], None, 30)?
        .0
        .success()
    {
        ui::note(&format!(
            "the terminal commands it shows need a newer version of this dungeon. Run {} once.",
            hint(&env.name, "reload")
        ));
    }
    Ok(0)
}

fn by_address_line(line: &str) {
    eprintln!(
        "If that computer does not find the name, use the address:\n\n{}",
        ui::command(line)
    );
}

/// Print what to paste to undo `connect`. It neither needs nor starts the dungeon, but a
/// deleted one can no longer say how to reach this computer, so its script is printed.
fn disconnect(name: &str, exists: bool, remote: bool, script: bool) -> Result<i32> {
    let env = if exists { Some(Env::load(name)?) } else { None };
    match &env {
        Some(env) if remote && !script => {
            ui::section("Paste this line");
            eprintln!(
                "Run it in a terminal on the computer to disconnect (on Windows, Git Bash).\n"
            );
            let (line, by_address) = crate::remote::remote_lines(env, true)?;
            println!("{}", ui::paste(&line));
            if let Some(line) = by_address {
                eprintln!();
                by_address_line(&line);
            }
        }
        env => {
            let command = crate::remote::undo_script(name, remote, env.as_ref())?;
            if script {
                println!("{command}");
                return Ok(0);
            }
            ui::section("Paste this whole block");
            eprintln!(
                "Run it in a terminal on {}.\n",
                if remote {
                    "the computer to disconnect (on Windows, Git Bash)"
                } else {
                    "this computer"
                }
            );
            println!("{}", ui::paste(&command));
        }
    }
    Ok(0)
}

/// Set up SSH for Windows programs and show how to open each agent. Nothing to paste:
/// Dungeon can write the Windows user's SSH files itself.
pub(super) fn connect_windows(env: &Env, folder: &str) -> Result<i32> {
    let home = crate::windows::home().ok_or_else(|| Error::new("this is not Windows"))?;
    crate::windows::ssh::set_up(&home)?;
    let alias = ssh::name(env);
    let folder = &crate::remote::pasteable(env, folder);
    ui::ok(&format!(
        "Windows apps and terminals can now reach dungeon {:?}.",
        env.name
    ));
    eprintln!("Its settings are in ~/.ssh/dungeon, and one line in ~/.ssh/config names them.");
    eprintln!();
    ui::value("SSH name", &alias);
    ui::value("Folder", folder);
    ui::section("Open it in an app");
    for (app, how) in crate::remote::apps(&env.config.harnesses) {
        eprintln!("  {app:<17} {how}");
    }
    let commands = crate::remote::commands(&env.config.harnesses, &alias, folder);
    if !commands.is_empty() {
        ui::section("Or in a terminal");
    }
    for command in commands {
        eprintln!("  {}", ui::command(&command));
    }
    Ok(0)
}

/// Offer once per dungeon to connect a computer's apps, before the terminal is
/// handed to the harness.
pub(super) fn offer_connect(env: &mut Env, folder: &str) -> Result<()> {
    if env.config.connect_offered || !interactive() {
        return Ok(());
    }
    ui::section("Also use this dungeon from desktop apps or other terminals?");
    let names = show_places();
    let choice = loop {
        ui::prompt("Choose [1-2, Enter to skip]: ")?;
        let mut answer = String::new();
        std::io::stdin().read_line(&mut answer)?;
        if let Some(choice) = menu_choice(answer.trim(), PLACES.len(), &names) {
            break choice;
        }
    };
    if let Some(choice) = choice {
        // Setup problems must not stop the harness from opening.
        let done = set_up(&Guest::new(env), PLACES[choice].0, folder);
        if let Err(e) = done {
            ui::warn(&format!("could not set up the connection: {e}"));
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

pub(super) fn connect_note(env: &Env) {
    ui::later(&format!(
        "to use this dungeon from desktop apps or another computer, run {}.",
        hint(&env.name, "connect")
    ));
}

pub(super) fn require_ssh(env: &Env) -> Result<()> {
    if !ssh::config_path(env).exists() {
        return Err(Error::new(format!(
            "SSH is configured by {}; run it first",
            hint(&env.name, "up")
        )));
    }
    Ok(())
}
