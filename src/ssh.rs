//! Loopback, key-only SSH: one private client key per environment, a pinned
//! guest host key, and a private ssh_config. In the host's `~/.ssh` only `authorized_keys`
//! is ever changed, when another computer is connected (`let_through`).

use crate::engine::{Guest, capture, exit_code};
use crate::env::Env;
use crate::paths::write_private;
use crate::{Error, Result};
use std::path::{Path, PathBuf};
use std::process::Command;

const HOST_KEY: &str = "cat \"$HOME/.dungeon/sshd/ssh_host_ed25519_key.pub\"";
const INSTALL_KEY: &str = r#"set -eu
umask 077
mkdir -p "$HOME/.dungeon"
cat > "$HOME/.dungeon/authorized_keys.new"
mv -f "$HOME/.dungeon/authorized_keys.new" "$HOME/.dungeon/authorized_keys""#;

/// The dungeon's SSH name on its own computer, which Dungeon's own commands use. Other
/// computers may have a dungeon of the same name; people and apps get `name`.
pub(crate) fn alias(env: &Env) -> String {
    format!("dungeon-{}", env.name)
}

/// The SSH name that says which computer too: `dungeon-NAME.COMPUTER`. A dungeon's name
/// has no dots, so the two parts cannot be confused.
pub(crate) fn name(env: &Env) -> String {
    name_of(&env.name)
}

pub(crate) fn name_of(dungeon: &str) -> String {
    match computer() {
        Some(computer) => format!("dungeon-{dungeon}.{computer}"),
        None => format!("dungeon-{dungeon}"),
    }
}

/// This computer's own name in lower case; on Windows WSL has the same one.
pub(crate) fn computer() -> Option<&'static str> {
    static NAME: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    NAME.get_or_init(|| {
        let mut buffer = [0u8; 256];
        // SAFETY: the length leaves the last byte zero, so the text always ends.
        let code = unsafe { libc::gethostname(buffer.as_mut_ptr().cast(), buffer.len() - 1) };
        let text = std::ffi::CStr::from_bytes_until_nul(&buffer).ok()?;
        (code == 0).then(|| computer_label(&text.to_string_lossy()))?
    })
    .as_deref()
}

fn computer_label(hostname: &str) -> Option<String> {
    let label: String = hostname
        .split('.')
        .next()?
        .chars()
        .map(|c| match c.to_ascii_lowercase() {
            c if c.is_ascii_alphanumeric() => c,
            _ => '-',
        })
        .collect();
    let label = label.trim_matches('-');
    (!label.is_empty() && label != "localhost").then(|| label.to_string())
}

/// Files written by an older Dungeon, or before the computer was renamed, lack `name`.
pub(crate) fn ensure_name(env: &Env) -> Result<()> {
    match std::fs::read_to_string(config_path(env)) {
        Ok(text) if text != render_config(env) => write_config(env),
        _ => Ok(()),
    }
}

pub(crate) fn key_path(env: &Env) -> PathBuf {
    env.dir.join("id_ed25519")
}

pub(crate) fn config_path(env: &Env) -> PathBuf {
    env.dir.join("ssh_config")
}

pub(crate) fn known_hosts(env: &Env) -> PathBuf {
    env.dir.join("known_hosts")
}

fn keygen() -> Command {
    let mut command = Command::new("ssh-keygen");
    command.env_remove("SSH_AUTH_SOCK");
    command
}

/// Generate the environment's client key if it does not exist yet.
pub(crate) fn ensure_key(env: &Env) -> Result<()> {
    if key_path(env).exists() {
        return Ok(());
    }
    generate(env, &key_path(env))
}

fn generate(env: &Env, path: &Path) -> Result<()> {
    crate::paths::private_dir(&env.dir)?;
    let path_text = path
        .to_str()
        .ok_or_else(|| Error::new("key path is not UTF-8"))?;
    let status = keygen()
        .args(["-q", "-t", "ed25519", "-N", "", "-C"])
        .arg(alias(env))
        .args(["-f", path_text])
        .status()
        .map_err(|e| Error::new(format!("ssh-keygen is required: {e}")))?;
    if !status.success() {
        return Err(Error::new("ssh-keygen failed"));
    }
    Ok(())
}

/// Replace the client key. The new public key is installed on the next `up`
/// (immediately when the guest is running); the old key stops working then.
pub(crate) fn rotate(env: &Env) -> Result<()> {
    let staged = env.dir.join("id_ed25519.rotating");
    let _ = std::fs::remove_file(&staged);
    let _ = std::fs::remove_file(staged.with_extension("rotating.pub"));
    generate(env, &staged)?;
    std::fs::rename(
        staged.with_extension("rotating.pub"),
        key_path(env).with_extension("pub"),
    )?;
    std::fs::rename(&staged, key_path(env))?;
    Ok(())
}

pub(crate) fn fingerprint(env: &Env) -> Option<String> {
    let pub_key = key_path(env).with_extension("pub");
    let output = keygen().arg("-lf").arg(pub_key).output().ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    text.split_whitespace().nth(1).map(str::to_string)
}

pub(crate) fn render_config(env: &Env) -> String {
    let text = |path: PathBuf| path.display().to_string();
    render_host(env, &text(key_path(env)), &text(known_hosts(env)))
}

/// The `Host` block for a dungeon, with these paths of its key and pinned host key.
pub(crate) fn render_host(env: &Env, key: &str, known: &str) -> String {
    let mut names = alias(env);
    if computer().is_some() {
        names = format!("{} {names}", name(env));
    }
    format!(
        "Host {names}\n  HostName 127.0.0.1\n  Port {port}\n  User dungeon\n  IdentityFile \"{key}\"\n  IdentitiesOnly yes\n  IdentityAgent none\n  UserKnownHostsFile \"{known}\"\n  StrictHostKeyChecking yes\n  CheckHostIP no\n  PreferredAuthentications publickey\n  PasswordAuthentication no\n  KbdInteractiveAuthentication no\n  ForwardAgent no\n  ForwardX11 no\n",
        port = env.config.ssh_port,
    )
}

/// Write this environment's config and the shared include file.
pub(crate) fn write_config(env: &Env) -> Result<()> {
    write_private(&config_path(env), render_config(env).as_bytes())?;
    let root = crate::paths::root()?;
    let include = format!(
        "# Generated by Dungeon. Add `Include {}` near the top of your SSH config,\n# before any Host or Match block, to use these hosts. SSH keeps the first value\n# it reads, so an earlier `Host *` block would override Dungeon's settings.\nInclude \"{}/envs/*/ssh_config\"\n",
        root.join("ssh_config").display(),
        root.display()
    );
    write_private(&root.join("ssh_config"), include.as_bytes())?;
    crate::windows::ssh::refresh();
    Ok(())
}

/// Validate a guest host key line read through the engine.
fn host_key_line(text: &str) -> Option<String> {
    let mut parts = text.split_whitespace();
    let (kind, key) = (parts.next()?, parts.next()?);
    let valid = kind == "ssh-ed25519"
        && (60..=200).contains(&key.len())
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+/=".contains(c));
    valid.then(|| format!("{kind} {key}"))
}

/// The pinned guest host key as `ssh-ed25519 KEY`, for another computer's `known_hosts`.
pub(crate) fn pinned_host_key(env: &Env) -> Option<String> {
    let text = std::fs::read_to_string(known_hosts(env)).ok()?;
    host_key_line(text.split_once(' ')?.1)
}

pub(crate) fn extra_keys(env: &Env) -> Result<String> {
    match std::fs::read_to_string(env.dir.join("extra_keys")) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        result => Ok(result?),
    }
}

/// A validated Ed25519 public key. `line` is `ssh-ed25519 BASE64` without the
/// file's comment, so nothing else from the file reaches the guest.
#[derive(Clone)]
pub(crate) struct PublicKey {
    pub(crate) path: PathBuf,
    pub(crate) line: String,
    pub(crate) fingerprint: String,
}

/// Read one `.pub` file. Only the named public key file is opened.
pub(crate) fn read_public_key(path: &Path) -> Result<PublicKey> {
    if path.extension().is_none_or(|ext| ext != "pub") {
        return Err(Error::new("expected an Ed25519 .pub file"));
    }
    let named = |e| Error::new(format!("{}: {e}", crate::paths::tilde(path)));
    let meta = std::fs::metadata(path).map_err(named)?;
    if !meta.is_file() || meta.len() > 16 * 1024 {
        return Err(Error::new("expected one Ed25519 public key"));
    }
    let text = std::fs::read_to_string(path).map_err(named)?;
    parse_public_key(&text, path)
}

/// One public key from standard input, for `key --add -` over SSH.
pub(crate) fn read_public_key_stdin() -> Result<PublicKey> {
    use std::io::Read;
    let mut text = String::new();
    std::io::stdin().take(16 * 1024).read_to_string(&mut text)?;
    parse_public_key(&text, Path::new("-"))
}

fn parse_public_key(text: &str, path: &Path) -> Result<PublicKey> {
    let kind = text.split_whitespace().next().unwrap_or_default();
    if (kind.starts_with("ssh-") || kind.starts_with("ecdsa-")) && kind != "ssh-ed25519" {
        return Err(Error::new(format!(
            "{} is an {} key, and dungeons accept only Ed25519 keys. Make one with `ssh-keygen -t ed25519`",
            crate::paths::tilde(path),
            kind.trim_start_matches("ssh-").to_uppercase()
        )));
    }
    let line = host_key_line(text)
        .filter(|_| text.lines().count() == 1)
        .ok_or_else(|| Error::new("expected one Ed25519 public key"))?;
    let mut check = keygen();
    check.args(["-lf", "-"]);
    let (status, out) = capture(check, Some(line.as_bytes()), 10)?;
    let fingerprint = out.split_whitespace().nth(1).map(str::to_string);
    match fingerprint {
        Some(fingerprint) if status.success() => Ok(PublicKey {
            path: std::path::absolute(path)?,
            line,
            fingerprint,
        }),
        _ => Err(Error::new("invalid Ed25519 public key")),
    }
}

/// Ed25519 keys among the regular `*.pub` files directly in `dir`. Symlinks
/// and other files are never opened.
pub(crate) fn public_keys(dir: &Path) -> Vec<PublicKey> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut keys: Vec<PublicKey> = entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|entry| read_public_key(&entry.path()).ok())
        .collect();
    keys.sort_by(|a, b| a.path.cmp(&b.path));
    keys
}

/// Persist an additional key for every future `up`; false if already present.
pub(crate) fn authorize(env: &Env, key: &PublicKey) -> Result<bool> {
    let mut keys = extra_keys(env)?;
    if keys.lines().any(|line| line == key.line) {
        return Ok(false);
    }
    keys.push_str(&key.line);
    keys.push('\n');
    write_private(&env.dir.join("extra_keys"), keys.as_bytes())?;
    Ok(true)
}

/// Forget one additional key; false if it was not there.
pub(crate) fn forget(env: &Env, key: &PublicKey) -> Result<bool> {
    let keys = extra_keys(env)?;
    let kept: String = keys
        .split_inclusive('\n')
        .filter(|line| line.trim_end() != key.line)
        .collect();
    write_private(&env.dir.join("extra_keys"), kept.as_bytes())?;
    Ok(kept.len() != keys.len())
}

/// Change this user's `authorized_keys`; `None` from `change` leaves it alone.
fn edit_logins(change: impl FnOnce(&str) -> Result<Option<String>>) -> Result<()> {
    let file = crate::paths::home()?.join(".ssh/authorized_keys");
    // It may be a link into someone's dotfiles, which has to stay one.
    let file = std::fs::canonicalize(&file).unwrap_or(file);
    let text = match std::fs::read_to_string(&file) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        result => result?,
    };
    match change(&text)? {
        Some(text) => write_private(&file, text.as_bytes()),
        None => Ok(()),
    }
}

/// Let `key` through this computer's own SSH server, to this dungeon only.
pub(crate) fn let_through(env: &Env, key: &PublicKey) -> Result<()> {
    edit_logins(|text| crate::access::add(text, &key.line, &env.name, env.config.ssh_port))
}

/// Undo `let_through` for one key, or for all of this dungeon's.
pub(crate) fn shut_out(env: &Env, key: Option<&PublicKey>) -> Result<()> {
    edit_logins(|text| {
        Ok(match key {
            Some(key) => crate::access::remove_key(text, &key.line),
            None => crate::access::remove_dungeon(text, &env.name, env.config.ssh_port),
        })
    })
}

const HAS_KEY: &str = r#"grep -qxF -- "$1" "$HOME/.dungeon/authorized_keys""#;

/// Paths that ssh-copy-id's internal `eval` cannot misread.
fn plain_path(path: &Path) -> bool {
    path.to_str().is_some_and(|text| {
        text.chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-+@".contains(c))
    })
}

fn copy_id_args(env: &Env, key_file: &Path) -> Vec<std::ffi::OsString> {
    let mut args: Vec<std::ffi::OsString> = vec!["-f".into(), "-i".into(), key_file.into()];
    for arg in ["-t", ".dungeon/authorized_keys", "-F"] {
        args.push(arg.into());
    }
    args.push(config_path(env).into());
    for option in ["BatchMode=yes", "ConnectTimeout=5"] {
        args.extend(["-o".into(), option.into()]);
    }
    args.push(alias(env).into());
    args
}

/// Usage text must offer `-t` (target file) and `-F` (pinned config).
fn copy_id_compatible() -> bool {
    let usage = Command::new("ssh-copy-id")
        .arg("-h")
        .env_remove("SSH_AUTH_SOCK")
        .stdin(std::process::Stdio::null())
        .output();
    usage.is_ok_and(|out| {
        let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
        text.push_str(&String::from_utf8_lossy(&out.stderr));
        text.contains("[-t ") && text.contains("[-F ")
    })
}

/// Add one key to a running guest with the system `ssh-copy-id` over
/// Dungeon's pinned config. Returns false when the caller should install
/// through the engine instead: the presence check errored, ssh-copy-id is
/// missing or too old, a path is not plain, or the copy failed.
pub(crate) fn copy_id(guest: &Guest<'_>, key: &PublicKey) -> Result<bool> {
    let env = guest.env;
    // -f skips ssh-copy-id's own duplicate check, so check first. Only grep's
    // "no match" (1) allows a copy; any other failure uses the engine install.
    match guest.script(HAS_KEY, &[&key.line], None, 30) {
        Ok((status, _)) if status.code() == Some(0) => return Ok(true),
        Ok((status, _)) if status.code() == Some(1) => {}
        _ => return Ok(false),
    }
    if !known_hosts(env).exists() || !plain_path(&config_path(env)) || !copy_id_compatible() {
        return Ok(false);
    }
    let file = tempfile::Builder::new()
        .prefix("copy-id-")
        .suffix(".pub")
        .tempfile_in(&env.dir)
        .and_then(|mut file| {
            std::io::Write::write_all(&mut file, format!("{}\n", key.line).as_bytes())?;
            Ok(file)
        });
    let Ok(file) = file else {
        return Ok(false);
    };
    let mut command = Command::new("ssh-copy-id");
    command
        .env_remove("SSH_AUTH_SOCK")
        .args(copy_id_args(env, file.path()));
    Ok(matches!(capture(command, None, 60), Ok((status, _)) if status.success()))
}

/// The pinned guest host key fingerprint, once `up` has run.
pub(crate) fn host_fingerprint(env: &Env) -> Option<String> {
    let path = known_hosts(env);
    if !path.exists() {
        return None;
    }
    let output = keygen().arg("-lf").arg(path).output().ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    text.split_whitespace().nth(1).map(str::to_string)
}

/// Install the client public key in the guest and pin the guest host key.
pub(crate) fn install_access(guest: &Guest<'_>) -> Result<()> {
    let env = guest.env;
    ensure_key(env)?;
    let mut public = std::fs::read(key_path(env).with_extension("pub"))?;
    public.extend_from_slice(extra_keys(env)?.as_bytes());
    let (status, _) = guest.script(INSTALL_KEY, &[], Some(&public), 60)?;
    if !status.success() {
        return Err(Error::new("could not install the SSH key in the dungeon"));
    }
    let mut line = None;
    for _ in 0..50 {
        if let Ok((status, out)) = guest.script(HOST_KEY, &[], None, 30)
            && status.success()
        {
            line = host_key_line(&out);
            if line.is_some() {
                break;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    let line = line.ok_or_else(|| {
        Error::new(
            "the dungeon's SSH server did not publish a valid host key; check the container logs",
        )
    })?;
    let entry = format!("[127.0.0.1]:{} {line}\n", env.config.ssh_port);
    write_private(&known_hosts(env), entry.as_bytes())?;
    write_config(env)
}

pub(crate) fn command(env: &Env) -> Command {
    let mut command = Command::new("ssh");
    command.arg("-F").arg(config_path(env));
    command
}

/// `ssh dungeon-NAME [ARGS]` with only Dungeon's private SSH configuration.
pub(crate) fn ssh(env: &Env, args: &[String]) -> Result<i32> {
    let status = command(env).arg(alias(env)).args(args).status()?;
    Ok(exit_code(status))
}

// Keep the login attached to the caller's terminal. Only the PID crosses
// between guest processes; the host never parses OAuth URLs or terminal output.
const LOGIN: &str = r#"set -eu
umask 077
mkdir "$0"
trap 'rm -f "$0/pid"; rmdir "$0"' EXIT
echo $$ > "$0/pid"
"$@""#;

// Match listening socket inodes to the login process tree, not other guest
// services. The standard guest includes Node and Linux procfs.
const CALLBACK: &str = r#"exec node - "$1" <<'JS'
const fs = require("node:fs")
const read = path => fs.readFileSync(path, "utf8")
const root = Number(read(process.argv[2] + "/pid"))
const sockets = new Set()
function visit(pid) {
  if (!Number.isSafeInteger(pid) || pid <= 0) return
  const dir = `/proc/${pid}`
  for (const fd of fs.readdirSync(dir + "/fd")) {
    try { sockets.add(fs.readlinkSync(`${dir}/fd/${fd}`)) } catch {}
  }
  for (const tid of fs.readdirSync(dir + "/task")) {
    const children = read(`${dir}/task/${tid}/children`).trim()
    if (children) for (const child of children.split(/\s+/)) visit(Number(child))
  }
}
visit(root)
for (const table of ["tcp", "tcp6"]) {
  const path = "/proc/net/" + table
  if (!fs.existsSync(path)) continue
  for (const row of read(path).trim().split("\n").slice(1)) {
    const fields = row.trim().split(/\s+/)
    if (fields[3] !== "0A" || !sockets.has(`socket:[${fields[9]}]`)) continue
    const [ip, port] = fields[1].split(":")
    if (ip === "0100007F") console.log("4", parseInt(port, 16))
    if (ip === "00000000000000000000000001000000") console.log("6", parseInt(port, 16))
  }
}
JS"#;

#[derive(Clone, Copy, PartialEq)]
struct Callback {
    port: u16,
    target: &'static str,
}

fn callback(text: &str) -> Option<Callback> {
    let (family, port) = text.trim().split_once(' ')?;
    let port = port.parse::<u16>().ok().filter(|p| *p >= 1024)?;
    let target = match family {
        "4" => "127.0.0.1",
        "6" => "[::1]",
        _ => return None,
    };
    Some(Callback { port, target })
}

// OpenCode --standalone starts a private API before showing its provider
// picker. Require that original listener plus exactly one new callback.
fn login_callback(text: &str, standalone: bool, api: &mut Option<Callback>) -> Option<Callback> {
    if !standalone {
        return callback(text);
    }
    if api.is_none() {
        *api = callback(text);
        return None;
    }
    let mut lines = text.lines();
    let first = callback(lines.next()?)?;
    let second = callback(lines.next()?)?;
    if lines.next().is_some() || first == second {
        return None;
    }
    if Some(first) == *api {
        Some(second)
    } else if Some(second) == *api {
        Some(first)
    } else {
        None
    }
}

struct Forward(std::process::Child);

impl Drop for Forward {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Loopback-only forward of one callback port. LogLevel=ERROR drops the
/// per-connection "channel N: open failed" lines printed when a browser retries
/// after the login closed its listener; bind failures are still reported.
fn forward_args(addr: Callback) -> Vec<String> {
    let Callback { port, target } = addr;
    let mut args: Vec<String> = ["-T", "-L"].map(String::from).into();
    args.push(format!("{target}:{port}:{target}:{port}"));
    for option in [
        "LogLevel=ERROR",
        "BatchMode=yes",
        "ExitOnForwardFailure=yes",
        "ConnectTimeout=5",
    ] {
        args.extend(["-o".into(), option.into()]);
    }
    args
}

fn forward(env: &Env, addr: Callback) -> Result<Forward> {
    use std::process::Stdio;
    // Remote cat exits on EOF if Dungeon itself is interrupted.
    let child = command(env)
        .args(forward_args(addr))
        .arg(alias(env))
        .arg("cat")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()?;
    Ok(Forward(child))
}

pub(crate) fn browser_login(guest: &Guest<'_>, login: &[&str]) -> Result<i32> {
    let dir = format!("/tmp/dungeon-login-{}", std::process::id());
    let mut argv = vec!["sh".into(), "-c".into(), LOGIN.into(), dir.clone()];
    argv.extend(login.iter().map(|s| s.to_string()));
    let mut child = guest.spawn_exec(&argv, crate::paths::guest_home(), &[])?;
    let standalone = login.contains(&"--standalone");
    let mut api = None;
    let mut last = None;
    let mut tunnel: Option<Forward> = None;
    loop {
        std::thread::sleep(std::time::Duration::from_millis(350));
        if let Some(status) = child.try_wait()? {
            return Ok(exit_code(status));
        }
        if let Some(ssh) = &mut tunnel
            && ssh.0.try_wait()?.is_some()
        {
            // The vendor CLI may have the terminal in raw mode.
            eprint!(
                "\r\nOAuth tunnel failed. Check for a busy host port before completing sign-in.\r\n"
            );
            tunnel = None;
        }
        let Ok((status, output)) = guest.script(CALLBACK, &[&dir], None, 3) else {
            continue;
        };
        if !status.success() {
            continue;
        }
        let next = login_callback(&output, standalone, &mut api)
            .filter(|a| a.port != guest.env.config.ssh_port);
        if next == last {
            continue;
        }
        last = next;
        tunnel = None;
        if let Some(addr) = next {
            if crate::ui::verbose() {
                eprint!(
                    "\r\nForwarding OAuth callback on {}:{} for this login.\r\n",
                    addr.target, addr.port
                );
            }
            match forward(guest.env, addr) {
                Ok(ssh) => tunnel = Some(ssh),
                Err(e) => eprint!("\r\nCannot start OAuth tunnel: {e}\r\n"),
            }
        }
    }
}

/// Check that the published port accepts this environment's key.
pub(crate) fn reachable(env: &Env) -> bool {
    let mut probe = command(env);
    probe.args(["-o", "BatchMode=yes", "-o", "ConnectTimeout=5"]);
    probe.arg(alias(env)).arg("true");
    matches!(capture(probe, None, 15), Ok((status, _)) if status.success())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computer_names_become_one_plain_label() {
        let label = |text: &str| computer_label(text);
        assert_eq!(label("XPS15").unwrap(), "xps15");
        assert_eq!(label("host.example.test").unwrap(), "host");
        assert_eq!(label("Chris's Mac").unwrap(), "chris-s-mac");
        for none in ["", "localhost", "localhost.localdomain", "---"] {
            assert_eq!(label(none), None, "{none}");
        }
    }
    use crate::engine::Engine;
    use crate::env::{Config, SCHEMA};

    #[test]
    fn opencode_private_api_is_never_selected_as_the_callback() {
        let mut api = None;
        let mut sample = |s| login_callback(s, true, &mut api).map(|a| a.port);
        assert_eq!(sample(""), None);
        assert_eq!(sample("4 31000\n4 1455"), None);
        assert_eq!(sample("4 31000"), None);
        assert_eq!(sample("4 31000\n4 1455"), Some(1455));
        assert_eq!(sample("6 1457\n4 31000"), Some(1457));
        assert_eq!(sample("4 31000\n4 51234"), Some(51234));
        assert_eq!(sample("4 31000\n4 51234\n4 51235"), None);
        assert_eq!(sample("4 31000"), None);
    }

    #[test]
    fn callbacks_accept_only_a_single_unprivileged_loopback_port() {
        assert_eq!(callback("4 1457\n").unwrap().port, 1457);
        assert_eq!(callback("6 50101\n").unwrap().target, "[::1]");
        for bad in [
            "",
            "4 0",
            "4 443",
            "4 65536",
            "4 1455\n4 1457",
            "0.0.0.0 1455",
            "4 1455:other:80",
        ] {
            assert!(callback(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn callback_forward_is_loopback_only_and_hides_refused_connection_noise() {
        let args = forward_args(callback("6 1457").unwrap());
        assert!(args.contains(&"[::1]:1457:[::1]:1457".to_string()));
        for option in ["LogLevel=ERROR", "ExitOnForwardFailure=yes"] {
            assert!(args.windows(2).any(|w| w[0] == "-o" && w[1] == option));
        }
    }

    #[test]
    fn copy_id_targets_the_dungeon_file_through_the_pinned_config_only() {
        let env = demo_env();
        let args: Vec<String> =
            copy_id_args(&env, Path::new("/cfg/dungeon/envs/demo/copy-id-x.pub"))
                .into_iter()
                .map(|a| a.into_string().unwrap())
                .collect();
        assert_eq!(
            args.join(" "),
            "-f -i /cfg/dungeon/envs/demo/copy-id-x.pub -t .dungeon/authorized_keys \
             -F /cfg/dungeon/envs/demo/ssh_config -o BatchMode=yes -o ConnectTimeout=5 dungeon-demo"
        );
        assert!(plain_path(Path::new(
            "/home/me/.config/dungeon/envs/a-1/ssh_config"
        )));
        for bad in ["/home/me/my keys/x", "/a/$(x)", "/a/\"q", "/a/'q", "/a/`x`"] {
            assert!(!plain_path(Path::new(bad)), "{bad}");
        }
    }

    #[test]
    fn key_choices_skip_symlinks_and_files_without_exactly_one_ed25519_key() {
        let dir = tempfile::tempdir().unwrap();
        let key =
            "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGQ9bVbVf3H8a0gq1n1k2P3d9jvX0bJkYw9fX7bH5S2c";
        std::fs::write(dir.path().join("rsa.pub"), "ssh-rsa AAAAB3Nza me").unwrap();
        std::fs::write(dir.path().join("id_ed25519"), "PRIVATE").unwrap();
        std::fs::write(dir.path().join("two.pub"), format!("{key} a\n{key} b\n")).unwrap();
        std::os::unix::fs::symlink(dir.path().join("id_ed25519"), dir.path().join("link.pub"))
            .unwrap();
        assert!(public_keys(dir.path()).is_empty());
        assert!(public_keys(&dir.path().join("missing")).is_empty());
    }

    #[test]
    fn host_keys_are_strictly_parsed() {
        let key = "AAAAC3NzaC1lZDI1NTE5AAAAIGQ9bVbVf3H8a0gq1n1k2P3d9jvX0bJkYw9fX7bH5S2c";
        assert_eq!(
            host_key_line(&format!("ssh-ed25519 {key} dungeon-guest\n")).unwrap(),
            format!("ssh-ed25519 {key}")
        );
        assert!(host_key_line(&format!("ssh-rsa {key}")).is_none());
        assert!(host_key_line("ssh-ed25519 short").is_none());
        assert!(host_key_line(&format!("ssh-ed25519 {key}\"x")).is_none());
        assert!(host_key_line("").is_none());
    }

    fn demo_env() -> Env {
        Env {
            name: "demo".into(),
            dir: "/cfg/dungeon/envs/demo".into(),
            config: Config {
                schema: SCHEMA,
                engine: Engine::Podman,
                image: None,
                ssh_port: 42030,
                projects: vec![],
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
    fn config_is_loopback_key_only_and_pinned() {
        let env = demo_env();
        let text = render_config(&env);
        for line in [
            &format!("Host {} dungeon-demo", name(&env)),
            "  HostName 127.0.0.1",
            "  Port 42030",
            "  IdentitiesOnly yes",
            "  IdentityAgent none",
            "  StrictHostKeyChecking yes",
            "  PasswordAuthentication no",
            "  ForwardAgent no",
            "  UserKnownHostsFile \"/cfg/dungeon/envs/demo/known_hosts\"",
        ] {
            assert!(text.lines().any(|l| l == line), "{line}");
        }
    }
}
