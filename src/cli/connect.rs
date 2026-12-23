//! Connect clients: the menu, SSH keys and connection details.

use super::*;

/// Menu order: the preferred client from `defaults.json` first.
pub(super) fn menu_order(preferred: Option<Client>) -> Vec<Client> {
    let mut order: Vec<Client> = Client::MENU.to_vec();
    if crate::windows::home().is_some() {
        order.retain(|c| *c != Client::Remote);
    }
    if let Some(first) = preferred {
        order.retain(|c| *c != first);
        order.insert(0, first);
    }
    order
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
    let dir = crate::env::user_home().join(".ssh");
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

/// `dungeon connect`: one menu over existing handlers. Destinations that need
/// SSH start an initialized guest with `up`, which never adds mounts or logins.
/// Only the interactive menu may create a missing dungeon, after confirmation.
pub(super) fn connect(name: &str, to: Option<ConnectCmd>) -> Result<i32> {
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
            "\nDungeon {name:?} does not exist yet. A new one starts empty: it shares none of\n\
             your folders and has no logins. Your own ~/.ssh is not changed."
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
    ssh::ensure_name(env)?;
    match to {
        ConnectCmd::Remote if crate::windows::home().is_some() => Err(Error::new(format!(
            "reaching a dungeon on Windows from another computer is not supported yet. On this computer, use {}",
            hint(name, "connect local")
        ))),
        ConnectCmd::Local | ConnectCmd::Opencode | ConnectCmd::Vscode { .. } | ConnectCmd::Info
            if crate::windows::home().is_some() =>
        {
            connect_windows(env, &open_folder(env))
        }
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
                alias = ssh::name(env),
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
    client_details(
        env,
        "Connect an SSH client with this key",
        &key.path.with_extension(""),
        true,
    );
    Ok(0)
}

/// Apply stored SSH access now on a running guest, or report the next `up`.
pub(super) fn refresh_access(guest: &Guest<'_>, added: Option<&ssh::PublicKey>) -> Result<()> {
    if guest.state()?.0 != State::Running {
        eprintln!(
            "The dungeon accepts the change after {}.",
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

/// Copyable connection fields. `private` is Dungeon's generated key or, with
/// `own`, the private key inferred from a selected `.pub`; neither is read.
pub(super) fn client_details(env: &Env, title: &str, private: &Path, own: bool) {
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

pub(super) fn customize(env: &Env) {
    eprintln!(
        "Optional: use your own SSH key instead with {}.",
        hint(&env.name, "connect key")
    );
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

/// The line OpenCode Desktop on this computer accepts as an SSH server.
pub(super) fn opencode_line(env: &Env) -> Result<i32> {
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
        writeln!(out, "ssh -F {config} {}", ssh::name(env))?;
        out.flush()?;
    }
    ui::section("OpenCode Desktop: Add SSH server");
    eprintln!(
        "Paste the line above into \"Host or SSH command\". Server name (optional): {}\n\
         It uses Dungeon's key and pinned host key for this dungeon, with no SSH agent.\n\
         If the client rejects -F, use {info} for the fields or an SSH config alias.\n\
         On another computer, or for other apps: {}",
        ssh::name(env),
        hint(&env.name, "connect")
    );
    Ok(0)
}

pub(super) fn show_menu(order: &[Client], preferred: Option<Client>) {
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
pub(super) fn open_folder(env: &Env) -> String {
    std::env::current_dir()
        .ok()
        .and_then(|dir| std::fs::canonicalize(dir).ok())
        .and_then(|dir| env.mapped(&dir))
        .or_else(|| env.config.projects.first().map(|p| env.guest_path(p)))
        .unwrap_or_else(|| guest_home().into())
}

/// Print the one command that gives a computer the dungeon's SSH name and
/// shows how to open each agent with it.
pub(super) fn connect_computer(guest: &Guest<'_>, remote: bool, folder: &str) -> Result<i32> {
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
            "the terminal commands it shows need a newer version of this dungeon. Run {} once.",
            ui::command(&hint(&env.name, "reload"))
        ));
    }
    Ok(0)
}

/// Set up SSH for Windows programs and show how to open each agent. Nothing to paste:
/// Dungeon can write the Windows user's SSH files itself.
pub(super) fn connect_windows(env: &Env, folder: &str) -> Result<i32> {
    let home = crate::windows::home().ok_or_else(|| Error::new("this is not Windows"))?;
    crate::windows::ssh::set_up(&home)?;
    let alias = ssh::name(env);
    ui::ok(&format!(
        "Windows apps and terminals can now reach this dungeon as {alias}."
    ));
    eprintln!("Its settings are in ~/.ssh/dungeon, and one line in ~/.ssh/config names them.");
    ui::section(&format!("Open {folder} from"));
    for (app, how) in crate::remote::openings(&env.config.harnesses, &alias, folder) {
        eprintln!("  {}  {how}", ui::dim(&format!("{app:<17}")));
    }
    Ok(0)
}

/// Offer once per dungeon to connect a computer's apps, before the terminal is
/// handed to the harness.
pub(super) fn offer_connect(env: &mut Env, folder: &str) -> Result<()> {
    if env.config.connect_offered || !interactive() {
        return Ok(());
    }
    let windows = crate::windows::home().is_some();
    let places = &Client::MENU[usize::from(windows)..2];
    ui::section("Also use this dungeon from desktop apps or other terminals?");
    show_menu(places, None);
    let valid = if windows { "1" } else { "1-2" };
    let names: Vec<&[&str]> = places.iter().map(|c| c.names()).collect();
    let choice = loop {
        ui::prompt(&format!("Choose [{valid}, Enter to skip]: "))?;
        let mut answer = String::new();
        std::io::stdin().read_line(&mut answer)?;
        if let Some(choice) = menu_choice(answer.trim(), places.len(), &names) {
            break choice;
        }
    };
    if let Some(choice) = choice {
        // Setup problems must not stop the harness from opening.
        let remote = places[choice] == Client::Remote;
        let done = if windows {
            connect_windows(env, folder)
        } else {
            connect_computer(&Guest::new(env), remote, folder)
        };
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
        ui::command(&hint(&env.name, "connect"))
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
