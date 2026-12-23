//! The one command that connects another computer to a dungeon. Dungeon only
//! prints it; the user runs it on that computer.

use crate::engine::capture;
use crate::env::Env;
use crate::{Error, Result, ssh};
use std::net::{IpAddr, UdpSocket};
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
    session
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
    let found = ask("hosts", &ip.to_string())?;
    let name = found.split_whitespace().nth(1)?.trim_end_matches('.');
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

/// The complete paste-ready command for this dungeon.
pub(crate) fn command(env: &Env) -> Result<String> {
    let host_key = ssh::pinned_host_key(env)
        .ok_or_else(|| Error::new("the guest host key is not pinned yet; start the guest first"))?;
    let user = std::env::var("USER")
        .ok()
        .filter(|user| plain(user) && !user.contains(['/', '@']))
        .ok_or_else(|| Error::new("USER is not set to a plain user name"))?;
    let (ip, port) = address().ok_or_else(|| {
        Error::new("could not find this computer's network address; run this over SSH from the other computer")
    })?;
    let targets: Vec<String> = dns_name(ip)
        .into_iter()
        .chain([ip.to_string()])
        .map(|host| destination(&user, &host, port))
        .collect();
    let exe = std::env::current_exe()?;
    let exe = exe
        .to_str()
        .filter(|exe| plain(exe))
        .unwrap_or("dungeon")
        .to_string();
    // A non-interactive SSH login may not have the user's shell settings.
    let exe = match std::env::var("XDG_CONFIG_HOME") {
        Ok(dir) if plain(&dir) => format!("env XDG_CONFIG_HOME={dir} {exe}"),
        _ => exe,
    };
    let folder = env
        .config
        .projects
        .first()
        .map(Env::guest_path)
        .filter(|path| plain(path));
    Ok(render(
        &env.name,
        &ssh::alias(env),
        env.config.ssh_port,
        &host_key,
        &targets,
        &exe,
        folder.as_deref(),
    ))
}

/// The body is one single-quoted word, so any shell passes it on whole and
/// nothing in it reads the rest of the paste. It must not contain a single
/// quote or a backslash (fish treats both specially there).
fn render(
    name: &str,
    alias: &str,
    port: u16,
    host_key: &str,
    targets: &[String],
    exe: &str,
    folder: Option<&str>,
) -> String {
    let targets = targets.join(" ");
    let folder = folder.map_or(String::new(), |folder| {
        format!("\necho \"Then open {folder}\"")
    });
    format!(
        r#"sh -c '
# Connect this computer to dungeon {name}. Safe to run again.
set -eu
umask 077
dir="$HOME/.ssh"
key="$dir/id_ed25519"
mkdir -p "$dir"
if [ ! -e "$key" ] && [ ! -e "$key.pub" ]; then
  echo "This computer has no Ed25519 SSH key yet. Creating one."
  ssh-keygen -t ed25519 -f "$key"
fi
if [ -e "$key.pub" ]; then pub=$(cat "$key.pub"); else pub=$(ssh-keygen -y -f "$key"); fi
jump=
for target in {targets}; do
  echo "Authorizing this computer through $target"
  code=0
  echo "$pub" | ssh -o ConnectTimeout=5 "$target" "{exe} -d {name} key --add -" || code=$?
  if [ "$code" = 0 ]; then jump=$target; break; fi
  if [ "$code" != 255 ]; then echo "The dungeon host refused the key."; exit 1; fi
done
if [ -z "$jump" ]; then echo "Could not log in to the dungeon host over SSH."; exit 1; fi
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
line="Include ~/.ssh/dungeon-*.conf"
if ! grep -qsxF "$line" "$dir/config"; then
  new="$dir/config.dungeon-new"
  {{ echo "$line"; echo; }} > "$new"
  if [ -e "$dir/config" ]; then cat "$dir/config" >> "$new"; fi
  cat "$new" > "$dir/config"
  rm "$new"
fi
if [ "$(ssh -n {alias} whoami)" != dungeon ]; then
  echo "Set up, but the test login to {alias} failed."
  exit 1
fi
echo
echo "Connected. In OpenCode Desktop, add an SSH server and enter: {alias}"{folder}
'"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    /// Fails for the DNS name, then stores the key and answers the test login.
    const SSH: &str = r#"#!/bin/sh
echo "$*" >> "$HOME/calls"
case "$*" in
  *name.example.test*) cat >/dev/null; exit 255 ;;
  *"key --add -"*) cat > "$HOME/received"; exit "$(cat "$HOME/code" 2>/dev/null || echo 0)" ;;
  *whoami*) echo dungeon ;;
esac
"#;

    fn script(port: u16) -> String {
        render(
            "work",
            "dungeon-work",
            port,
            "ssh-ed25519 AAAAhost",
            &["me@name.example.test".into(), "me@192.0.2.2".into()],
            "/opt/dungeon",
            Some("/workspace/app"),
        )
    }

    fn run(home: &Path, script: &str) -> (bool, String) {
        let path = format!("{}:/usr/bin:/bin", home.join("bin").display());
        let out = Command::new("sh")
            .args(["-c", script])
            .env("HOME", home)
            .env("PATH", path)
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned()
            + &String::from_utf8_lossy(&out.stderr);
        (out.status.success(), text)
    }

    #[test]
    fn pasted_command_falls_back_to_the_address_and_can_run_again() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        let dir = home.join(".ssh");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir(home.join("bin")).unwrap();
        std::fs::write(home.join("bin/ssh"), SSH).unwrap();
        std::fs::set_permissions(home.join("bin/ssh"), std::fs::Permissions::from_mode(0o755))
            .unwrap();
        std::fs::write(dir.join("id_ed25519.pub"), "ssh-ed25519 AAAAlaptop me\n").unwrap();
        std::fs::write(dir.join("config"), "Host other\n  User x\n").unwrap();
        let read = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap();

        // A refused key changes nothing on this computer.
        std::fs::write(home.join("code"), "1").unwrap();
        let (ok, text) = run(home, &script(42001));
        assert!(!ok && text.contains("refused the key"), "{text}");
        assert_eq!(read("config"), "Host other\n  User x\n");
        assert!(!dir.join("dungeon-work.conf").exists());
        std::fs::remove_file(home.join("code")).unwrap();

        let (ok, text) = run(home, &script(42001));
        assert!(ok, "{text}");
        assert!(text.contains("enter: dungeon-work") && text.contains("/workspace/app"));
        assert_eq!(
            std::fs::read_to_string(home.join("received")).unwrap(),
            "ssh-ed25519 AAAAlaptop me\n"
        );
        let config = "Include ~/.ssh/dungeon-*.conf\n\nHost other\n  User x\n";
        assert_eq!(read("config"), config);
        assert!(read("dungeon-work.conf").contains("ProxyJump me@192.0.2.2\n"));
        assert_eq!(
            read("dungeon-work.known_hosts"),
            "dungeon-work ssh-ed25519 AAAAhost\n"
        );

        // A new port replaces the old one, and the Include is not repeated.
        let (ok, text) = run(home, &script(42002));
        assert!(ok, "{text}");
        assert_eq!(read("config"), config);
        let conf = read("dungeon-work.conf");
        assert!(conf.contains("Port 42002") && !conf.contains("42001"));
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
