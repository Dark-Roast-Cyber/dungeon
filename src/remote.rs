//! The script that gives a computer the dungeon's SSH name and shows how to open each
//! agent with it, and the line that fetches it from another computer. Dungeon only
//! prints them; the user runs them.

use crate::engine::capture;
use crate::env::{Env, Harness};
use crate::{Error, Result, ssh};
use std::net::{IpAddr, UdpSocket};
use std::path::Path;
use std::process::Command;

/// Text placed in the script unquoted or inside double quotes.
fn plain(text: &str) -> bool {
    !text.is_empty()
        && !text.starts_with('-')
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-+@".contains(c))
}

/// This host's address and SSH port as the other computer reached it, or the
/// address of the default route when this is not an SSH session.
fn address() -> Option<(IpAddr, u16)> {
    let session = std::env::var("SSH_CONNECTION").ok().and_then(|text| {
        let mut fields = text.split_whitespace().skip(2);
        let ip: IpAddr = fields.next()?.parse().ok()?;
        Some((ip, fields.next()?.parse().ok()?))
    });
    let windows = std::env::var(crate::windows::ADDRESS).ok();
    session
        .or_else(|| Some((windows?.parse().ok()?, 22)))
        .or_else(|| {
            // Connecting a UDP socket picks a route and sends nothing.
            let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
            socket.connect("192.0.2.1:9").ok()?;
            Some((socket.local_addr().ok()?.ip(), 22))
        })
        .filter(|(ip, _)| !ip.is_loopback() && !ip.is_unspecified())
}

/// The DNS name of `ip`, only when it resolves back to `ip`. `-s dns` skips
/// this host's own short name, which other computers may not resolve.
fn dns_name(ip: IpAddr) -> Option<String> {
    let ask = |database: &str, key: &str| {
        let mut command = Command::new("getent");
        command.args(["-s", "dns", database, key]);
        let (status, out) = capture(command, None, 5).ok()?;
        status.success().then_some(out)
    };
    let found = match std::env::var(crate::windows::DNS_NAME) {
        Ok(name) => name,
        _ => ask("hosts", &ip.to_string())?
            .split_whitespace()
            .nth(1)?
            .into(),
    };
    let name = found.trim_end_matches('.');
    let valid = name.contains('.')
        && !name.starts_with('-')
        && name.len() <= 253
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".-".contains(c));
    if !valid {
        return None;
    }
    ask("ahosts", name)?
        .lines()
        .filter_map(|line| line.split_whitespace().next()?.parse::<IpAddr>().ok())
        .any(|found| found == ip)
        .then(|| name.to_string())
}

/// One SSH destination, valid both as an `ssh` argument and in `ProxyJump`.
fn destination(user: &str, host: &str, port: u16) -> String {
    match (host.contains(':'), port) {
        (false, 22) => format!("{user}@{host}"),
        (false, _) => format!("ssh://{user}@{host}:{port}"),
        (true, _) => format!("ssh://{user}@[{host}]:{port}"),
    }
}

/// How to open each selected agent, and VS Code, once `ssh ALIAS` works.
pub(crate) fn openings(
    harnesses: &[Harness],
    alias: &str,
    folder: &str,
) -> Vec<(&'static str, String)> {
    let mut rows = Vec::new();
    let terminal = |agent: Harness| {
        let command = agent.command();
        format!("ssh -t {alias} dungeon-session {command} {folder}")
    };
    for harness in harnesses {
        match harness {
            Harness::Opencode => rows.push((
                "OpenCode Desktop",
                format!("Add SSH server: {alias}, then open {folder}"),
            )),
            Harness::Claude => rows.push((
                "Claude Desktop",
                format!("Code tab, environment menu, Add SSH connection: {alias}"),
            )),
            Harness::Codex => rows.push((
                "ChatGPT Desktop",
                format!("Settings, Connections, add SSH host: {alias}"),
            )),
        }
        rows.push((harness.name(), terminal(*harness)));
    }
    rows.push(("VS Code", format!("Remote-SSH, Connect to Host: {alias}")));
    rows
}

/// Shell lines that test the connection and print the openings.
fn finish(env: &Env, folder: &str) -> String {
    let alias = ssh::name(env);
    // Host paths may have spaces or quotes; the short link never does.
    let short = env
        .config
        .projects
        .iter()
        .find(|p| Path::new(folder).starts_with(env.guest_path(p)))
        .map_or("/workspace".into(), crate::env::workspace_path);
    let folder = if plain(folder) { folder } else { &short };
    let mut text = format!(
        r#"if [ "$(ssh -n {alias} whoami)" != dungeon ]; then
  echo "Set up, but the test login to {alias} failed."
  exit 1
fi
echo
echo "Connected. Open {folder} from:"
"#
    );
    for (app, how) in openings(&env.config.harnesses, &alias, folder) {
        text.push_str(&format!("echo \"  {app:<17} {how}\"\n"));
    }
    text
}

/// Put `Include PATTERN` first in the SSH config unless it is there already.
fn include(pattern: &str) -> String {
    format!(
        r#"line="Include {pattern}"
if ! grep -qsxF "$line" "$dir/config"; then
  new="$dir/config.dungeon-new"
  {{ echo "$line"; echo; }} > "$new"
  if [ -e "$dir/config" ]; then cat "$dir/config" >> "$new"; fi
  cat "$new" > "$dir/config"
  rm "$new"
fi
"#
    )
}

/// The body is one single-quoted word, so any shell passes it on whole and
/// nothing in it reads the rest of the paste. It must not contain a single
/// quote, nor a backslash before anything but a letter (fish treats both specially there).
fn quoted(name: &str, body: &str) -> String {
    format!(
        "sh -c '\n# Connect this computer to dungeon {name}. Safe to run again.\nset -eu\numask 077\n\
         dir=\"$HOME/.ssh\"\nmkdir -p \"$dir\"\n{body}'"
    )
}

/// For this computer: include Dungeon's own SSH configuration.
pub(crate) fn local_command(env: &Env, folder: &str) -> Result<String> {
    let shared = crate::paths::root()?.join("ssh_config");
    let shared = shared
        .to_str()
        .filter(|path| plain(path))
        .ok_or_else(|| Error::new("the configuration path has characters that cannot be pasted"))?;
    Ok(quoted(&env.name, &(include(shared) + &finish(env, folder))))
}

/// For another computer: authorize its key and reach the guest through this host.
pub(crate) fn remote_script(env: &Env, folder: &str) -> Result<String> {
    let host_key = ssh::pinned_host_key(env).ok_or_else(|| {
        Error::new("the dungeon's host key is not known yet; start the dungeon first")
    })?;
    let targets = targets()?;
    let exe = exe()?;
    let allow = if crate::windows::home().is_some() {
        format!(
            "echo \"$pub\" | ssh \"$jump\" \"{exe} {}\"",
            crate::windows::ALLOW_LOGIN
        )
    } else {
        r#"ssh-copy-id -i "$key.pub" "$jump" >/dev/null"#.into()
    };
    Ok(render(env, &host_key, &targets, &exe, &allow, folder))
}

/// The line that fetches the script over SSH and runs it. If the first uses a DNS
/// name, the second has the address.
pub(crate) fn remote_lines(env: &Env) -> Result<(String, Option<String>)> {
    let exe = exe()?;
    // The script lists how to open the first shared folder, or the one it is made in.
    let first = env.config.projects.first().map(|p| env.guest_path(p));
    let here = std::env::current_dir()
        .ok()
        .filter(|dir| crate::windows::home().is_none() && env.mapped(dir) != first)
        .filter(|dir| env.mapped(dir).is_some())
        .and_then(|dir| dir.to_str().filter(|dir| plain(dir)).map(String::from))
        .map(|dir| format!("cd {dir} && "))
        .unwrap_or_default();
    let mut lines = targets()?.into_iter().map(|target| {
        format!(
            "eval \"$(ssh {target} '{here}{exe} -d {} connect remote --script')\"",
            env.name
        )
    });
    let line = lines.next().expect("the address is always a target");
    Ok((line, lines.next()))
}

/// This computer's account as SSH destinations: by DNS name if it has one, then by address.
fn targets() -> Result<Vec<String>> {
    let windows = crate::windows::home().is_some();
    let user = std::env::var(if windows {
        crate::windows::USER
    } else {
        "USER"
    })
    .ok()
    .filter(|user| plain(user) && !user.contains(['/', '@']))
    .ok_or_else(|| {
        Error::new("your user name on this computer has characters that cannot be pasted")
    })?;
    let (ip, port) = address().ok_or_else(|| {
        Error::new("could not find this computer's network address; run this over SSH from the other computer")
    })?;
    Ok(dns_name(ip)
        .into_iter()
        .chain([ip.to_string()])
        .map(|host| destination(&user, &host, port))
        .collect())
}

/// How another computer runs this program over SSH.
fn exe() -> Result<String> {
    if crate::windows::home().is_some() {
        // A path with other characters cannot be pasted safely; PATH may still find it.
        return Ok(std::env::var(crate::windows::EXE)
            .ok()
            .filter(|exe| plain(&exe.replace([':', '\\'], "/")) && !exe.contains("\\\\"))
            .unwrap_or_else(|| "dungeon".into()));
    }
    let exe = std::env::current_exe()?;
    let exe = exe
        .to_str()
        .filter(|exe| plain(exe))
        .unwrap_or("dungeon")
        .to_string();
    // A non-interactive SSH login may not have the user's shell settings.
    Ok(match std::env::var("XDG_CONFIG_HOME") {
        Ok(dir) if plain(&dir) => format!("env XDG_CONFIG_HOME={dir} {exe}"),
        _ => exe,
    })
}

/// `exe` runs Dungeon on this host, and `allow` lets the other computer's key log in here.
fn render(
    env: &Env,
    host_key: &str,
    targets: &[String],
    exe: &str,
    allow: &str,
    folder: &str,
) -> String {
    let (name, alias, port) = (&env.name, ssh::name(env), env.config.ssh_port);
    let targets = targets.join(" ");
    let body = format!(
        r#"key="$dir/id_ed25519"
if [ ! -e "$key" ] && [ ! -e "$key.pub" ]; then
  echo "This computer has no Ed25519 SSH key yet. Creating one."
  echo "Press Enter for no passphrase. With one, desktop apps need an SSH agent."
  ssh-keygen -t ed25519 -f "$key"
fi
if [ ! -e "$key.pub" ]; then pub=$(ssh-keygen -y -f "$key"); echo "$pub" > "$key.pub"; fi
pub=$(cat "$key.pub")
if [ -e "$dir/{alias}.conf" ] && ! grep -qsxF "{alias} {host_key}" "$dir/{alias}.known_hosts"; then
  old=$(sed -n "s/^  ProxyJump //p" "$dir/{alias}.conf")
  case " {targets} " in
    *" $old "*) ;;
    *)
      echo "This computer already uses the name {alias} for a dungeon it reaches"
      echo "through $old. If that is another computer, rename one of the two."
      echo "If it is this one at a new address, delete $dir/{alias}.conf and run this again."
      exit 1 ;;
  esac
fi
jump=
for target in {targets}; do
  echo "Authorizing this computer through $target"
  code=0
  echo "$pub" | ssh -o ConnectTimeout=5 "$target" "{exe} -d {name} key --add -" || code=$?
  if [ "$code" = 0 ]; then jump=$target; break; fi
  if [ "$code" != 255 ]; then echo "The dungeon host refused the key."; exit 1; fi
done
if [ -z "$jump" ]; then
  echo "Could not log in to the dungeon host over SSH. After several failed logins it may"
  echo "refuse this computer for a short while; then wait a minute and run this again."
  exit 1
fi
unattended() {{ ssh -n -o BatchMode=yes -o ConnectTimeout=5 "$jump" exit >/dev/null 2>&1; }}
login=yes
if ! unattended; then
  login=
  echo
  echo "Desktop apps cannot type a password, and logging in to $jump needs one."
  echo "This computer can use its SSH key instead. The key then opens your whole account"
  echo "there, like your password does, not only the dungeon."
  printf "Type yes to allow it: "
  read -r answer || answer=
  if [ "$answer" = yes ] && {allow} && unattended; then
    login=yes
  fi
fi
echo "{alias} {host_key}" > "$dir/{alias}.known_hosts"
cat > "$dir/{alias}.conf" <<END
Host {alias}
  HostName 127.0.0.1
  Port {port}
  User dungeon
  ProxyJump $jump
  HostKeyAlias {alias}
  UserKnownHostsFile ~/.ssh/{alias}.known_hosts
  StrictHostKeyChecking yes
  IdentityFile ~/.ssh/id_ed25519
  IdentitiesOnly yes
  CheckHostIP no
  ForwardAgent no
END
"#
    );
    quoted(
        name,
        &(body + &include("~/.ssh/dungeon-*.conf") + &finish(env, folder) + UNATTENDED),
    )
}

/// Last, so it is not lost above the list of apps. It does not try again: SSH servers
/// briefly refuse a computer after a few failed logins.
const UNATTENDED: &str = r#"if [ -z "$login" ]; then
  echo
  echo "Desktop apps cannot connect yet: logging in to $jump still asks for something."
  echo "If your SSH key has a passphrase, run ssh-add. Otherwise run this again and type yes."
  exit 1
fi
"#;

#[cfg(test)]
mod tests {
    use super::*;

    /// Fails for the DNS name, then stores the key and answers the test login.
    const SSH: &str = r#"#!/bin/sh
echo "$*" >> "$HOME/calls"
case "$*" in
  *name.example.test*) cat >/dev/null; exit 255 ;;
  *"key --add -"*) cat > "$HOME/received"; exit "$(cat "$HOME/code" 2>/dev/null || echo 0)" ;;
  *whoami*) echo dungeon ;;
  *BatchMode=yes*) [ ! -e "$HOME/password" ] ;;
esac
"#;

    /// Once the key is copied, no password is needed.
    const COPY_ID: &str = r#"#!/bin/sh
echo "$*" > "$HOME/copied"
rm "$HOME/password"
"#;

    fn script(port: u16) -> String {
        let config = serde_json::json!({
            "schema": 1, "engine": "podman", "ssh_port": port, "harnesses": ["claude", "codex"]
        });
        let env = Env {
            name: "work".into(),
            dir: "/nonexistent/work".into(),
            config: serde_json::from_value(config).unwrap(),
        };
        render(
            &env,
            "ssh-ed25519 AAAAhost",
            &["me@name.example.test".into(), "me@192.0.2.2".into()],
            "/opt/dungeon",
            r#"ssh-copy-id -i "$key.pub" "$jump" >/dev/null"#,
            "/workspace/app",
        )
    }

    /// The dungeon's SSH name includes the computer the test runs on.
    fn named(text: &str) -> String {
        match ssh::computer() {
            Some(computer) => text.replace("dungeon-work", &format!("dungeon-work.{computer}")),
            None => text.to_string(),
        }
    }

    fn run(home: &Path, script: &str) -> (bool, String) {
        answer(home, script, "")
    }

    fn answer(home: &Path, script: &str, typed: &str) -> (bool, String) {
        let stdin = home.join("typed");
        std::fs::write(&stdin, typed).unwrap();
        let path = format!("{}:/usr/bin:/bin", home.join("bin").display());
        let out = Command::new("sh")
            .args(["-c", script])
            .env("HOME", home)
            .env("PATH", path)
            .stdin(std::fs::File::open(stdin).unwrap())
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned()
            + &String::from_utf8_lossy(&out.stderr);
        (out.status.success(), text)
    }

    /// A home with fake SSH commands and a public key.
    fn laptop() -> tempfile::TempDir {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        std::fs::create_dir(home.join(".ssh")).unwrap();
        std::fs::create_dir(home.join("bin")).unwrap();
        for (name, text) in [("bin/ssh", SSH), ("bin/ssh-copy-id", COPY_ID)] {
            crate::script::write_script(&home.join(name), text);
        }
        let key = home.join(".ssh/id_ed25519.pub");
        std::fs::write(key, "ssh-ed25519 AAAAlaptop me\n").unwrap();
        temp
    }

    #[test]
    fn pasted_command_offers_a_login_without_a_password() {
        let home = laptop();
        let home = home.path();
        let copied = home.join("copied");

        // Already possible: nothing to ask.
        let (ok, text) = run(home, &script(42001));
        assert!(ok && !text.contains("Type yes"), "{text}");

        // Declined: terminals work, and the end says apps do not.
        std::fs::write(home.join("password"), "").unwrap();
        let (ok, text) = answer(home, &script(42001), "y\n");
        assert!(!ok && text.contains("your whole account"), "{text}");
        let (_, end) = text.split_once("Connected. Open").unwrap();
        assert!(end.contains("Desktop apps cannot connect yet"), "{text}");
        assert!(!copied.exists());

        let (ok, text) = answer(home, &script(42001), "yes\n");
        assert!(ok && !text.contains("cannot connect yet"), "{text}");
        let args = std::fs::read_to_string(copied).unwrap();
        let key = home.join(".ssh/id_ed25519.pub");
        assert_eq!(args, format!("-i {} me@192.0.2.2\n", key.display()));
    }

    #[test]
    fn pasted_command_creates_a_missing_key_but_never_replaces_one() {
        let home = laptop();
        let home = home.path();
        let key = home.join(".ssh/id_ed25519");
        std::fs::remove_file(key.with_extension("pub")).unwrap();
        // `-f FILE` makes a pair; `-y` prints the public half of an existing key.
        crate::script::write_script(
            &home.join("bin/ssh-keygen"),
            r#"#!/bin/sh
[ "$1" != -y ] || { echo "ssh-ed25519 AAAAderived"; exit; }
echo private > "$4"; echo "ssh-ed25519 AAAAnew" > "$4.pub"
"#,
        );
        let received = || std::fs::read_to_string(home.join("received")).unwrap();

        let (ok, text) = run(home, &script(42001));
        assert!(ok && text.contains("has no Ed25519 SSH key yet"), "{text}");
        assert_eq!(received(), "ssh-ed25519 AAAAnew\n");

        std::fs::write(&key, "mine").unwrap();
        std::fs::remove_file(key.with_extension("pub")).unwrap();
        let (ok, text) = run(home, &script(42001));
        assert!(ok && !text.contains("Creating one"), "{text}");
        assert_eq!(received(), "ssh-ed25519 AAAAderived\n");
        assert_eq!(std::fs::read_to_string(&key).unwrap(), "mine");
    }

    #[test]
    fn pasted_command_falls_back_to_the_address_and_can_run_again() {
        let home = laptop();
        let home = home.path();
        let dir = home.join(".ssh");
        std::fs::write(dir.join("config"), "Host other\n  User x\n").unwrap();
        let read = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap();

        // A refused key changes nothing on this computer.
        std::fs::write(home.join("code"), "1").unwrap();
        let (ok, text) = run(home, &script(42001));
        assert!(!ok && text.contains("refused the key"), "{text}");
        assert_eq!(read("config"), "Host other\n  User x\n");
        assert!(!dir.join(named("dungeon-work.conf")).exists());
        std::fs::remove_file(home.join("code")).unwrap();

        let (ok, text) = run(home, &script(42001));
        assert!(ok, "{text}");
        // Only this dungeon's agents are listed.
        for row in [
            &named(
                "  Claude Desktop    Code tab, environment menu, Add SSH connection: dungeon-work\n",
            ),
            &named(
                "  Codex             ssh -t dungeon-work dungeon-session codex /workspace/app\n",
            ),
            &named("  VS Code           Remote-SSH, Connect to Host: dungeon-work\n"),
        ] {
            assert!(text.contains(row), "{text}");
        }
        assert!(!text.contains("OpenCode"), "{text}");
        assert_eq!(
            std::fs::read_to_string(home.join("received")).unwrap(),
            "ssh-ed25519 AAAAlaptop me\n"
        );
        let config = "Include ~/.ssh/dungeon-*.conf\n\nHost other\n  User x\n";
        assert_eq!(read("config"), config);
        assert!(read(&named("dungeon-work.conf")).contains("ProxyJump me@192.0.2.2\n"));
        assert_eq!(
            read(&named("dungeon-work.known_hosts")),
            named("dungeon-work ssh-ed25519 AAAAhost\n")
        );

        // A new port replaces the old one, and the Include is not repeated.
        let (ok, text) = run(home, &script(42002));
        assert!(ok, "{text}");
        assert_eq!(read("config"), config);
        let conf = read(&named("dungeon-work.conf"));
        assert!(conf.contains("Port 42002") && !conf.contains("42001"));

        // Another computer of the same name must not take over.
        let known = dir.join(named("dungeon-work.known_hosts"));
        std::fs::write(&known, "x ssh-ed25519 AAAAother\n").unwrap();
        let conf = conf.replace("me@192.0.2.2", "me@192.0.2.7");
        std::fs::write(dir.join(named("dungeon-work.conf")), &conf).unwrap();
        let _ = std::fs::remove_file(home.join("received"));
        let (ok, text) = run(home, &script(42002));
        assert!(!ok && text.contains("through me@192.0.2.7"), "{text}");
        assert_eq!(read(&named("dungeon-work.conf")), conf);
        assert!(!home.join("received").exists(), "nothing was authorized");
    }

    #[test]
    fn pasted_command_is_one_quoted_word() {
        let script = script(42001);
        let body = script
            .strip_prefix("sh -c '")
            .and_then(|s| s.strip_suffix('\''))
            .unwrap();
        assert!(!body.contains(['\'', '\\']));
    }

    #[test]
    fn destinations_cover_ports_and_ipv6() {
        assert_eq!(destination("me", "h.test", 22), "me@h.test");
        assert_eq!(destination("me", "h.test", 2200), "ssh://me@h.test:2200");
        assert_eq!(
            destination("me", "2001:db8::1", 22),
            "ssh://me@[2001:db8::1]:22"
        );
    }
}
