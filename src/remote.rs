//! The script that gives a computer the dungeon's SSH name and shows how to open each
//! agent with it, and the line that fetches it from another computer. Dungeon only
//! prints them; the user runs them.

use crate::engine::capture;
use crate::env::{Env, Harness};
use crate::{Error, Result, ssh};
use std::net::{IpAddr, UdpSocket};
use std::path::Path;
use std::process::Command;

const STYLE: &str = include_str!("style.sh");
/// Offers to set up desktop apps, as the last part of the script.
const APPS: &str = include_str!("apps.sh");
const CLAUDE: &str = include_str!("claude.pl");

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

/// The apps that can open the dungeon, and where its SSH name goes in each.
pub(crate) fn apps(harnesses: &[Harness]) -> Vec<(&'static str, &'static str)> {
    let mut rows: Vec<_> = harnesses
        .iter()
        .map(|harness| match harness {
            Harness::Opencode => ("OpenCode Desktop", "Add SSH server, then open the folder"),
            Harness::Claude => (
                "Claude Desktop",
                "Code tab, environment menu, Add SSH connection",
            ),
            Harness::Codex => (
                "ChatGPT Desktop",
                "Settings, Connections, turn on the SSH name",
            ),
        })
        .collect();
    rows.push((
        "VS Code",
        "Remote-SSH, Connect to Host, then open the folder",
    ));
    rows
}

/// `folder` as it can be typed in any shell. Host paths may have spaces or quotes; the
/// short link to the shared folder never does.
pub(crate) fn pasteable(env: &Env, folder: &str) -> String {
    if plain(folder) {
        return folder.into();
    }
    let shared = &env.config.projects;
    shared
        .iter()
        .find(|p| Path::new(folder).starts_with(env.guest_path(p)))
        .map_or("/workspace".into(), crate::env::workspace_path)
}

/// The command that opens each selected agent in a terminal. `folder` is `pasteable`.
pub(crate) fn commands(harnesses: &[Harness], alias: &str, folder: &str) -> Vec<String> {
    let open = |agent: &Harness| {
        let command = agent.command();
        format!("ssh -t {alias} dungeon-session {command} {folder}")
    };
    harnesses.iter().map(open).collect()
}

/// Shell lines that test the connection and show how to open the dungeon.
fn finish(env: &Env, folder: &str) -> String {
    let alias = ssh::name(env);
    let folder = pasteable(env, folder);
    let mut text = format!(
        r#"if [ "$(ssh -n -o BatchMode=yes {alias} whoami)" != dungeon ]; then
  fail "Set up, but the test login to {alias} failed."
fi
echo
ok "Connected to dungeon {name}."
echo
value "SSH name" "{alias}"
value "Folder" "{folder}"
heading "Open it in an app"
"#,
        name = env.name
    );
    for (app, how) in apps(&env.config.harnesses) {
        text.push_str(&format!("echo \"  {app:<17} {how}\"\n"));
    }
    let commands = commands(&env.config.harnesses, &alias, &folder);
    if !commands.is_empty() {
        text.push_str("heading \"Or in a terminal\"\n");
    }
    for command in commands {
        text.push_str(&format!("run \"{command}\"\n"));
    }
    let agents: Vec<_> = env.config.harnesses.iter().map(|h| h.command()).collect();
    text + &claude() + &format!("name={alias}\nagents=\"{}\"\n{APPS}", agents.join(" "))
}

/// Shell function `claude check|add|remove NAME`, for Claude Desktop's list.
fn claude() -> String {
    format!(
        "claude() {{\n  command -v perl >/dev/null || return 2\n  \
         perl - \"$1\" \"$2\" \"$HOME/.claude/settings.json\" 2>/dev/null <<\"END\"\n{CLAUDE}END\n}}\n"
    )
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
fn quoted(what: &str, body: &str) -> String {
    format!(
        "sh -c '\n# {what}. Safe to run again.\nset -eu\numask 077\n\
         {STYLE}dir=\"$HOME/.ssh\"\nmkdir -p \"$dir\"\n{body}'"
    )
}

fn connects(name: &str) -> String {
    format!("Connect this computer to dungeon {name}")
}

/// For this computer: include Dungeon's own SSH configuration.
pub(crate) fn local_command(env: &Env, folder: &str) -> Result<String> {
    let shared = crate::paths::root()?.join("ssh_config");
    let shared = shared
        .to_str()
        .filter(|path| plain(path))
        .ok_or_else(|| Error::new("the configuration path has characters that cannot be pasted"))?;
    Ok(quoted(
        &connects(&env.name),
        &(include(shared) + &finish(env, folder)),
    ))
}

/// For another computer: authorize its key and reach the guest through this host.
pub(crate) fn remote_script(env: &Env, folder: &str) -> Result<String> {
    let host_key = ssh::pinned_host_key(env).ok_or_else(|| {
        Error::new("the dungeon's host key is not known yet; start the dungeon first")
    })?;
    let targets = targets()?;
    let exe = exe()?;
    let add = format!("{exe} -d {} key --add -", env.name);
    let (add, allow) = if crate::windows::home().is_some() {
        let (name, port) = (&env.name, env.config.ssh_port);
        let allow = crate::windows::ALLOW_LOGIN;
        let allow = format!("echo \"$pub\" | ssh \"$jump\" \"{exe} {allow} {name} {port}\"\n");
        (add, allow)
    } else {
        (add + " --via-host", String::new())
    };
    Ok(render(env, &host_key, &targets, &add, &allow, folder))
}

/// The line that fetches the script over SSH and runs it. If the first uses a DNS
/// name, the second has the address.
pub(crate) fn remote_lines(env: &Env, undo: bool) -> Result<(String, Option<String>)> {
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
            "eval \"$(ssh {target} '{here}{exe} -d {} connect remote{} --script')\"",
            env.name,
            if undo { " --undo" } else { "" }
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

/// `add` runs on this host and allows the key it reads. `allow` is the second step that
/// Windows needs.
fn render(
    env: &Env,
    host_key: &str,
    targets: &[String],
    add: &str,
    allow: &str,
    folder: &str,
) -> String {
    let (alias, port) = (ssh::name(env), env.config.ssh_port);
    let targets = targets.join(" ");
    let body = format!(
        r#"if [ -e "$dir/{alias}.conf" ] && ! grep -qsxF "{alias} {host_key}" "$dir/{alias}.known_hosts"; then
  old=$(sed -n "s/^# Through //p; s/^  ProxyJump //p" "$dir/{alias}.conf" | head -n 1)
  case " {targets} " in
    *" $old "*) ;;
    *)
      fail "This computer already uses the name {alias} for a dungeon it reaches
through $old. If that is another computer, rename one of the two.
If it is this one at a new address, delete this file and run this again:
  $dir/{alias}.conf" ;;
  esac
fi
key="$dir/{alias}.key"
if [ ! -e "$key" ]; then
  step "Making an SSH key that opens only this dungeon"
  rm -f "$key.pub"
  ssh-keygen -q -t ed25519 -N "" -C "{alias}" -f "$key"
fi
if [ ! -e "$key.pub" ]; then pub=$(ssh-keygen -y -f "$key"); echo "$pub" > "$key.pub"; fi
pub=$(cat "$key.pub")
jump=
for target in {targets}; do
  step "Authorizing this key through $target"
  code=0
  echo "$pub" | ssh -o ConnectTimeout=5 "$target" "{add}" || code=$?
  if [ "$code" = 0 ]; then jump=$target; break; fi
  if [ "$code" != 255 ]; then fail "The dungeon host refused the key."; fi
done
if [ -z "$jump" ]; then
  fail "Could not log in to the dungeon host over SSH. After several failed logins it may
refuse this computer for a short while; then wait a minute and run this again."
fi
{allow}way=$(ssh -G "$jump" | grep -iE "^(hostname|port|user|hostkeyalias|proxyjump|proxycommand) " | grep -v " none$")
echo "{alias} {host_key}" > "$dir/{alias}.known_hosts"
cat > "$dir/{alias}.conf" <<END
# Through $jump
Host {alias}
  HostName 127.0.0.1
  Port {port}
  User dungeon
  ProxyJump {alias}.host
  HostKeyAlias {alias}
  UserKnownHostsFile ~/.ssh/{alias}.known_hosts
  StrictHostKeyChecking yes
  IdentityFile ~/.ssh/{alias}.key
  IdentitiesOnly yes
  CheckHostIP no
  ForwardAgent no

# The computer the dungeon is on. There the key only passes through to the dungeon.
Match originalhost {alias}.host
$way
  IdentityFile ~/.ssh/{alias}.key
  IdentitiesOnly yes
  ForwardAgent no
  ControlMaster no
  ControlPath none
END
"#
    );
    quoted(
        &connects(&env.name),
        &(body + &include(INCLUDE) + &finish(env, folder)),
    )
}

const INCLUDE: &str = "~/.ssh/dungeon-*.conf";

/// Undo `connect` on the computer that runs it. `env` is `None` for this computer, or
/// when the dungeon is gone and has nothing left to revoke.
pub(crate) fn undo_script(name: &str, remote: bool, env: Option<&Env>) -> Result<String> {
    let alias = ssh::name_of(name);
    let mut body = claude();
    if remote {
        body.push_str(&format!("key=\"$dir/{alias}.key\"\n"));
    }
    if let Some(env) = env.filter(|_| remote) {
        let exe = exe()?;
        let shut = if crate::windows::home().is_some() {
            let allow = crate::windows::ALLOW_LOGIN;
            format!(" && ssh \"$target\" \"{exe} {allow} --remove\" < \"$key.pub\"")
        } else {
            String::new()
        };
        body.push_str(&format!(
            r#"if [ -e "$key.pub" ]; then
  done=
  for target in {}; do
    step "Revoking this computer through $target"
    if ssh -o ConnectTimeout=5 "$target" "{exe} -d {} key --remove -" < "$key.pub"{shut}; then done=yes; break; fi
  done
  if [ -z "$done" ]; then fail "Could not revoke the key, so nothing was removed here."; fi
fi
"#,
            targets()?.join(" "),
            env.name
        ));
    }
    body.push_str(&format!(
        r#"if claude check {alias} && ! claude remove {alias}; then
  warn "Remove the SSH connection {alias} from ~/.claude/settings.json yourself."
fi
"#
    ));
    if remote {
        body.push_str(&format!(
            r#"rm -f "$dir/{alias}.conf" "$dir/{alias}.known_hosts" "$key" "$key.pub"
left=
for conf in "$dir"/dungeon-*.conf; do [ ! -e "$conf" ] || left=yes; done
if [ -z "$left" ] && [ -e "$dir/config" ]; then
  kept=$(grep -vxF "Include {INCLUDE}" "$dir/config" || true)
  printf "%s\n" "$kept" | awk "NF || seen {{ seen = 1; print }}" > "$dir/config"
fi
"#
        ));
    }
    let end = if remote {
        format!(
            "echo\nok \"This computer no longer uses {alias}.\"\n\
             echo \"Remove that name yourself in apps where you added it.\"\n"
        )
    } else {
        format!(
            "echo \"Your SSH settings stay, so terminals can still use the name.\"\n\
             echo \"Remove {alias} yourself in apps where you added it.\"\n"
        )
    };
    body.push_str(&end);
    Ok(quoted(
        &format!("Disconnect this computer from dungeon {name}"),
        &body,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fails for the DNS name, then stores the key and answers the test login.
    const SSH: &str = r#"#!/bin/sh
echo "$*" >> "$HOME/calls"
case "$*" in
  *name.example.test*) cat >/dev/null; exit 255 ;;
  *"key --add -"*) cat > "$HOME/received"; exit "$(cat "$HOME/code" 2>/dev/null || echo 0)" ;;
  *"key --remove -"*) cat > "$HOME/revoked"; exit "$(cat "$HOME/code" 2>/dev/null || echo 0)" ;;
  -G*) echo "user me"; echo "hostname 192.0.2.2"; echo "port 22"; echo "proxyjump none"; echo "compression no" ;;
  *whoami*) [ -e "$HOME/refused" ] || echo dungeon ;;
esac
"#;

    /// `-f FILE` makes a pair; `-y` prints the public half of an existing key.
    const KEYGEN: &str = r#"#!/bin/sh
[ "$1" != -y ] || { echo "ssh-ed25519 AAAAderived"; exit; }
while [ "$1" != -f ]; do shift; done
echo private > "$2"; echo "ssh-ed25519 AAAAnew" > "$2.pub"
"#;

    /// VS Code with nothing left to install.
    const CODE: &str = "#!/bin/sh\necho ms-vscode-remote.remote-ssh\n";

    fn script(port: u16) -> String {
        let config = serde_json::json!({
            "schema": 1, "engine": "podman", "ssh_port": port, "harnesses": ["claude", "codex"]
        });
        let env = Env {
            name: "work".into(),
            dir: "/nonexistent/work".into(),
            config: serde_json::from_value(config).unwrap(),
            saved: Default::default(),
            network: Default::default(),
            limits: Default::default(),
        };
        render(
            &env,
            "ssh-ed25519 AAAAhost",
            &["me@name.example.test".into(), "me@192.0.2.2".into()],
            "/opt/dungeon -d work key --add - --via-host",
            "",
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
        // Apps are looked for in the test's home, whatever the developer's settings are.
        let script = format!("unset XDG_CONFIG_HOME; {script}");
        let out = Command::new("sh")
            .args(["-c", &script])
            .env("HOME", home)
            .env("PATH", path)
            // `echo` interprets backslashes, as it does in dash and on some systems.
            .env("BASHOPTS", "xpg_echo")
            .stdin(std::fs::File::open(stdin).unwrap())
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned()
            + &String::from_utf8_lossy(&out.stderr);
        (out.status.success(), text)
    }

    /// A home with fake SSH commands and no key for the dungeon.
    fn laptop() -> tempfile::TempDir {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        std::fs::create_dir(home.join(".ssh")).unwrap();
        std::fs::create_dir(home.join("bin")).unwrap();
        for (name, text) in [
            ("bin/ssh", SSH),
            ("bin/ssh-keygen", KEYGEN),
            ("bin/code", CODE),
        ] {
            crate::script::write_script(&home.join(name), text);
        }
        temp
    }

    #[test]
    fn the_key_is_for_one_dungeon_and_kept() {
        let home = laptop();
        let home = home.path();
        let file = |name: &str| home.join(".ssh").join(named(name));
        let received = || std::fs::read_to_string(home.join("received")).unwrap();

        let (ok, text) = run(home, &script(42001));
        assert!(ok && text.contains("opens only this dungeon"), "{text}");
        assert_eq!(received(), "ssh-ed25519 AAAAnew\n");

        std::fs::write(file("dungeon-work.key"), "mine").unwrap();
        std::fs::remove_file(file("dungeon-work.key.pub")).unwrap();
        let (ok, text) = run(home, &script(42001));
        assert!(ok && !text.contains("Making an SSH key"), "{text}");
        assert_eq!(received(), "ssh-ed25519 AAAAderived\n");
        let kept = std::fs::read_to_string(file("dungeon-work.key")).unwrap();
        assert_eq!(kept, "mine");

        std::fs::write(home.join("refused"), "").unwrap();
        let (ok, text) = run(home, &script(42001));
        assert!(!ok && text.contains("test login"), "{text}");
    }

    /// Claude Desktop is installed, and its settings file holds `text`.
    fn claude_settings(home: &Path, text: &str) -> std::path::PathBuf {
        for dir in [
            ".config/Claude",
            "Library/Application Support/Claude",
            ".claude",
        ] {
            std::fs::create_dir_all(home.join(dir)).unwrap();
        }
        let file = home.join(".claude/settings.json");
        std::fs::write(&file, text).unwrap();
        file
    }

    #[test]
    fn claude_desktop_is_set_up_after_a_yes_and_undone() {
        let undo = undo_script("work", true, None).unwrap();
        let entry =
            named(r#"{"id": "dungeon-work", "name": "dungeon-work", "sshHost": "dungeon-work"}"#);
        let other = r#"{"id":"x","name":"X","sshHost":"x.test"}"#;
        let full = format!("{{\n  \"theme\": \"dark\",\n  \"sshConfigs\": [{other}]\n}}\n");
        let both = full.replace(other, &format!("{entry}, {other}"));
        let some = "{\"b\": 1, \"a\": \"\u{e9}\"}\n";
        let more = format!("{{\"sshConfigs\": [{entry}],\n  \"b\": 1, \"a\": \"\u{e9}\"}}\n");
        let new = format!("{{\n  \"sshConfigs\": [{entry}]\n}}\n");
        for (before, after) in [(full.as_str(), both), (some, more), ("{}\n", new)] {
            let home = laptop();
            let home = home.path();
            let file = claude_settings(home, before);
            let read = || std::fs::read_to_string(&file).unwrap();

            let (ok, text) = answer(home, &script(42001), "\n");
            assert!(ok && text.contains("to ~/.claude/settings.json"), "{text}");
            assert_eq!(read(), before, "skipped");

            let (ok, text) = answer(home, &script(42001), "yes\n");
            assert!(ok && text.contains("[ok] Claude Desktop"), "{text}");
            assert_eq!(read(), after);
            let saved = file.with_extension("json.before-dungeon");
            assert_eq!(std::fs::read_to_string(saved).unwrap(), before);
            let (_, text) = answer(home, &script(42001), "yes\n");
            assert!(!text.contains("settings.json"), "already there: {text}");

            let (ok, text) = run(home, &undo);
            assert!(ok, "{text}");
            let json = |text: &str| serde_json::from_str::<serde_json::Value>(text).unwrap();
            assert_eq!(json(&read()), json(before));
        }
    }

    #[test]
    fn a_claude_settings_file_that_is_not_understood_is_left_alone() {
        for text in [
            "{ // comment\n}",
            "[]",
            r#"{"sshConfigs": {}}"#,
            "{\"a\": 1",
        ] {
            let home = laptop();
            let file = claude_settings(home.path(), text);
            let (ok, out) = answer(home.path(), &script(42001), "yes\n");
            assert!(ok && out.contains("was left as it is"), "{out}");
            assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
        }
    }

    #[test]
    fn undo_leaves_only_what_was_there_before() {
        let home = laptop();
        let home = home.path();
        let dir = home.join(".ssh");
        // `\t` and `\c` mean something to some versions of `echo`.
        let before = "Host other\n  ProxyCommand C:\\tools\\connect.exe %h\n  User x\n";
        std::fs::write(dir.join("config"), before).unwrap();
        assert!(run(home, &script(42001)).0);
        let undo = undo_script("work", true, None).unwrap();
        for _ in 0..2 {
            let (ok, text) = run(home, &undo);
            assert!(
                ok && text.contains("\n[ok] This computer no longer uses"),
                "{text}"
            );
            assert!(!text.contains('\x1b'), "not a terminal: {text}");
        }
        let names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["config"]);
        let config = std::fs::read_to_string(dir.join("config")).unwrap();
        assert_eq!(config, before);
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
                "\n[ok] Connected to dungeon work.\n\n  SSH name\n    dungeon-work\n  Folder\n    /workspace/app\n",
            ),
            "\n  Claude Desktop    Code tab, environment menu, Add SSH connection\n",
            "\n  VS Code           Remote-SSH, Connect to Host, then open the folder\n",
            &named("\n  ssh -t dungeon-work dungeon-session codex /workspace/app\n"),
        ] {
            assert!(text.contains(row), "{text}");
        }
        assert!(!text.contains('\x1b'), "not a terminal: {text}");
        assert!(!text.contains("OpenCode"), "{text}");
        assert_eq!(
            std::fs::read_to_string(home.join("received")).unwrap(),
            "ssh-ed25519 AAAAnew\n"
        );
        let config = "Include ~/.ssh/dungeon-*.conf\n\nHost other\n  User x\n";
        assert_eq!(read("config"), config);
        assert!(read(&named("dungeon-work.conf")).contains("# Through me@192.0.2.2\n"));
        // The jump uses the same key, but is no `Host`, which apps would list.
        let conf = read(&named("dungeon-work.conf"));
        let jump = named("dungeon-work") + ".host";
        for part in [
            format!("ProxyJump {jump}\n"),
            format!("Match originalhost {jump}\nuser me\nhostname 192.0.2.2\nport 22\n  Id"),
        ] {
            assert!(conf.contains(&part), "{part}: {conf}");
        }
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
        let conf = "# Through me@192.0.2.7\\c\n".to_string();
        std::fs::write(dir.join(named("dungeon-work.conf")), &conf).unwrap();
        let _ = std::fs::remove_file(home.join("received"));
        let (ok, text) = run(home, &script(42002));
        assert!(
            !ok && text.contains("through me@192.0.2.7\\c. If"),
            "{text}"
        );
        let end = named("/.ssh/dungeon-work.conf\n");
        assert!(text.ends_with(&end), "cut short: {text}");
        assert_eq!(read(&named("dungeon-work.conf")), conf);
        assert!(!home.join("received").exists(), "nothing was authorized");
    }

    #[test]
    fn pasted_command_is_one_quoted_word() {
        for script in [script(42001), undo_script("work", true, None).unwrap()] {
            let body = script
                .strip_prefix("sh -c '")
                .and_then(|s| s.strip_suffix('\''))
                .unwrap();
            assert!(!body.contains('\''));
            let mut escapes = body.split('\\').skip(1);
            assert!(escapes.all(|rest| rest.starts_with(|c: char| c.is_ascii_alphabetic())));
        }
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
