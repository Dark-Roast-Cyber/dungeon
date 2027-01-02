//! A home, two folders and a synthetic engine on `PATH` for running the real binary.
//! They establish arguments and state handling, not live container behavior.
#![allow(dead_code)]

mod script;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

pub const ENGINE: &str = r#"#!/bin/sh
s="$HOME/../fake"
printf '%s\n' "$*" >> "$s/calls"
[ -z "${DOCKER_HOST:-}${CONTAINER_HOST:-}" ] || echo leaked >> "$s/leaked"
[ "$(basename "$0")" = docker ] && [ "$1" = --context ] && shift 2
[ ! -e "$s/$(basename "$0")-down" ] || exit 125
[ "$2" != inspect ] || [ ! -e "$s/inspect-fails" ] || exit 125
case "$1 $2" in
  "container ls") [ ! -e "$s/container" ] || echo dungeon-default; exit 0 ;;
  "volume ls") [ ! -e "$s/volume" ] || echo dungeon-default-home; exit 0 ;;
esac
case "$1" in
  info|version)
    case "$*" in *SECCOMPProfilePath*) echo "$s/seccomp" ;; esac
    [ ! -e "$s/$(basename "$0")-broken" ] ;;
  build|pull)
    [ ! -e "$s/build-failed" ] || {
      echo "STEP 3/9: RUN apt-get update"; echo "synthetic build error" >&2; exit 125; }
    touch "$s/image" ;;
  image)
    case "$*" in *dungeon.home*) cat "$s/image-home" 2>/dev/null || echo "$HOME" ;;
      *.Created*) [ ! -e "$s/image" ] || echo '"2026-12-30T15:54:45.5Z"' ;;
      *.Size*) echo 1940000000 ;; esac
    [ "$2" = prune ] || [ -e "$s/image" ] ;;
  run) [ ! -e "$s/home-blocked" ] || { echo "$HOME/src/my app"; exit 9; } ;;
  volume)
    case "$2" in
      inspect) case "$*" in *.Mountpoint*) echo "$s/mountpoint" ;;
        *) [ -e "$s/volume" ] && cat "$s/volume" ;; esac ;;
      create) echo "$4" | sed 's/^dev.dungeon.env=//' > "$s/volume" ;;
      rm) rm "$s/volume" ;;
    esac ;;
  network)
    for name in "$@"; do :; done
    case "$2" in
      create)
        [ ! -e "$s/net.$name" ] || exit 125
        printf '%s\n' "$@" > "$s/network-args"
        echo "$4|$(sed -n 's/^--route=\(.*\),.*/\1/p' "$s/network-args")" | sed 's/^dev.dungeon.env=//' > "$s/net.$name" ;;
      inspect) [ -e "$s/net.$name" ] || exit 125
        case "$*" in *Subnets*) echo "10.89.9.0/24 10.89.9.1" ;; *) cat "$s/net.$name" ;; esac ;;
      ls) for net in "$s"/net.*; do [ ! -e "$net" ] || echo "${net##*/net.}"; done ;;
      rm) [ ! -e "$s/container" ] || ! grep -qx -- "--network=$name" "$s/create-args" || exit 2
        rm "$s/net.$name" ;;
    esac ;;
  system) cat "$s/volume-sizes" 2>/dev/null ;;
  container) case "$*" in *.State.Pid*) cat "$s/process"; exit ;; esac
    [ -e "$s/container" ] && cat "$s/container" ;;
  create)
    printf '%s\n' "$@" > "$s/create-args"
    spec=$(printf '%s\n' "$@" | sed -n 's/^dev.dungeon.spec=//p')
    env=$(printf '%s\n' "$@" | sed -n 's/^dev.dungeon.env=//p')
    echo "created|$env|$spec" > "$s/container" ;;
  start) sed -i 's/^[a-z]*|/running|/' "$s/container" ;;
  stop) sed -i 's/^[a-z]*|/exited|/' "$s/container" ;;
  rm) rm "$s/container" ;;
  exec)
    case "$*" in
      *'echo "self $$"'*) [ ! -e "$s/meanwhile" ] || . "$s/meanwhile"; echo "self 90"; cat "$s/sessions" 2>/dev/null || true ;;
      *"/proc/net/route"*)
        [ ! -e "$s/network-unknown" ] || exit 1
        echo "Iface Destination Gateway Flags RefCnt Use Metric Mask"
        [ ! -e "$s/network-ignored" ] || echo "eth0 00000000 0109590A 0003 0 0 0 00000000"
        sed 's/.*|//' "$s/net.$(sed -n 's/^--network=//p' "$s/create-args")" | while IFS=./ read -r a b c d bits; do
          [ -n "$a" ] || continue
          mask=$(( bits ? (0xffffffff << (32 - bits)) & 0xffffffff : 0 ))
          printf 'eth0 %02X%02X%02X%02X 0109590A 0003 0 0 0 %02X%02X%02X%02X\n' "$d" "$c" "$b" "$a" \
            $((mask & 255)) $((mask >> 8 & 255)) $((mask >> 16 & 255)) $((mask >> 24))
        done ;;
      *"/.dungeon/gitconfig"*) cat > "$s/identity" ;;
      *'cd "$1" && '*" dungeon-script /workspace/"*)
        while [ "$1" != -c ]; do shift; done
        [ ! -e "$s/pack" ] || case "$2" in *bundle*) echo "guest noise" >&2; cat "$s/pack"; exit 0 ;; esac
        script=$2 dir="$HOME/.config/dungeon/envs/default/copies/${4##*/}"; shift 4
        sh -c "$script" sh "$dir" "$@" ;;
      *"unshare --user"*) [ ! -e "$s/nesting-works" ] || exit 4 ;;
      *"service stop"*) ;;
      *"service restart"*|*"service start"*) [ ! -e "$s/service-failed" ] ;;
      *"service status"*) [ ! -e "$s/service" ] || echo yes ;;
      *"grep -qxF"*) eval "key=\${$#}"
        [ ! -e "$s/grep-broken" ] || exit 127
        cat "$s/stdin" "$s/copied" 2>/dev/null | grep -qxF -- "$key" ;;
      *"exec cat -- "*/opencode.json) [ ! -e "$s/guest-opencode.json" ] || cat "$s/guest-opencode.json" ;;
      *"exec cat -- "*/opencode.jsonc) ;;
      *"opencode plugin add "*) eval "spec=\${$#}"
        ! grep -qxF -- "$spec" "$s/no-such-package" 2>/dev/null || { echo "synthetic 404" >&2; exit 1; } ;;
      *"auth login"*|*"login --device-auth"*) [ ! -e "$s/login-failed" ] || exit 17 ;;
      *"opencode --version"*) echo "opencode v2.6.3" ;;
      *"failed to load plugin"*) [ ! -e "$s/plugin-failed" ] || echo '     25 /home/me/.config/opencode/plugins/host.js' ;;
      *ssh_host_ed25519_key.pub*) echo "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGQ9bVbVf3H8a0gq1n1k2P3d9jvX0bJkYw9fX7bH5S2c dungeon-guest" ;;
      *"for h in opencode"*) printf 'opencode|unknown|2.5.1\nclaude|no|2.1.0 (Claude Code)\ncodex|missing|\n' ;;
      *"command -v"*) for h in opencode claude codex; do
          case " $* " in *" $h "*) grep -qx "$h" "$s/installed" 2>/dev/null || echo "$h" ;; esac
        done ;;
      *"npm install"*) echo "synthetic npm progress"
        [ ! -e "$s/work-starts" ] || echo "143 0 pts/0 01:02 claude" > "$s/sessions"
        [ ! -e "$s/npm-failed" ] || { echo "synthetic npm error" >&2; exit 1; }
        for p in "$@"; do case "$p" in
          @opencode/cli@*) echo opencode ;; @anthropic-ai/claude-code@*) echo claude ;; @openai/codex@*) echo codex ;;
        esac; done >> "$s/installed" ;;
      *--interactive*sh\ -c*) cat > "$s/stdin" ;;
    esac ;;
esac
"#;

pub const KEYGEN: &str = r#"#!/bin/sh
if [ "$1" = -lf ] && [ "$2" = - ]; then
    cat >/dev/null || exit 1
fi
case "$*" in
  -lf*) echo "256 SHA256:synthetic dungeon (ED25519)"; exit 0 ;;
esac
while [ "$#" -gt 0 ]; do [ "$1" = -f ] && f=$2; shift; done
echo synthetic-private > "$f"
echo "ssh-ed25519 AAAAsynthetic dungeon" > "$f.pub"
"#;

pub const SSH: &str = "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$FAKE/ssh-calls\"\n";

pub const COPY_ID: &str = r#"#!/bin/sh
[ "$1" = -h ] && { echo "Usage: ssh-copy-id [-i [identity_file]] [-t target_path] [-F ssh_config] [[-o ssh_option] ...] [-p port] [user@]hostname"; exit 1; }
printf '%s\n' "$*" >> "$FAKE/copy-id-calls"
cat "$3" >> "$FAKE/copied"
"#;

pub const OLD_COPY_ID: &str = r#"#!/bin/sh
[ "$1" = -h ] && { echo "Usage: ssh-copy-id [-i [identity_file]] [-p port] [[-o ssh_option] ...] [user@]hostname" >&2; exit 1; }
printf '%s\n' "$*" >> "$FAKE/copy-id-calls"
"#;

/// `dungeon-NAME` with this computer's name, as shown to people and apps.
pub fn ssh_name(name: &str) -> String {
    let host = fs::read_to_string("/proc/sys/kernel/hostname").unwrap();
    let host = host.trim().split('.').next().unwrap().to_ascii_lowercase();
    match host.as_str() {
        "" | "localhost" => format!("dungeon-{name}"),
        host => format!("dungeon-{name}.{host}"),
    }
}

pub const ASK_TOKEN: &str = "synthetic0123456789";

pub struct Fixture {
    _root: tempfile::TempDir,
    pub root: PathBuf,
    pub home: PathBuf,
    pub fake: PathBuf,
    pub tools: PathBuf,
}

impl Fixture {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let (home, fake, tools) = (root.join("home"), root.join("fake"), root.join("tools"));
        for d in [
            &home,
            &fake,
            &tools,
            &root.join("work/app"),
            &root.join("work/lib"),
        ] {
            fs::create_dir_all(d).unwrap();
        }
        for tool in ["basename", "cat", "touch", "sed", "grep", "rm"] {
            std::os::unix::fs::symlink(Path::new("/usr/bin").join(tool), tools.join(tool)).unwrap();
        }
        for (name, body) in [
            ("podman", ENGINE),
            ("docker", ENGINE),
            ("ssh-keygen", KEYGEN),
            ("ssh", SSH),
        ] {
            script::write_script(&tools.join(name), body);
        }
        Self {
            _root: dir,
            root,
            home,
            fake,
            tools,
        }
    }

    pub fn tool(&self, name: &str, body: &str) {
        script::write_script(&self.tools.join(name), body);
    }

    pub fn run(&self, args: &[&str]) -> Output {
        self.run_in(args, "work/app", &[])
    }

    pub fn run_in(&self, args: &[&str], cwd: &str, vars: &[(&str, &str)]) -> Output {
        self.command(args, cwd, vars).output().unwrap()
    }

    fn command(&self, args: &[&str], cwd: &str, vars: &[(&str, &str)]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_dungeon"));
        command
            .args(args)
            .env_clear()
            .envs(vars.iter().copied())
            .env("HOME", &self.home)
            .env("FAKE", &self.fake)
            .env("DOCKER_HOST", "tcp://remote.invalid:2375")
            .env("CONTAINER_HOST", "ssh://remote.invalid")
            .env("PATH", &self.tools)
            .current_dir(self.root.join(cwd))
            .stdin(std::process::Stdio::null());
        command
    }

    pub fn ok(&self, args: &[&str]) -> String {
        let out = self.run(args);
        assert!(
            out.status.success(),
            "{args:?}: {}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    }

    /// Run a command that must succeed with `input` typed on a terminal, then end of file.
    pub fn answer(&self, args: &[&str], input: &str) -> String {
        use std::io::Write;
        use std::os::fd::{FromRawFd, OwnedFd};
        let (mut terminal, mut stdin) = (0, 0);
        let none = std::ptr::null_mut();
        // SAFETY: both point to integers; the other arguments may be null.
        let opened =
            unsafe { libc::openpty(&mut terminal, &mut stdin, none, none.cast(), none.cast()) };
        assert_eq!(opened, 0);
        // SAFETY: openpty just made both, and nothing else owns them.
        let (terminal, stdin) =
            unsafe { (OwnedFd::from_raw_fd(terminal), OwnedFd::from_raw_fd(stdin)) };
        let mut terminal = fs::File::from(terminal);
        write!(terminal, "{input}{}", "\x04".repeat(8)).unwrap();
        let out = self
            .command(args, "work/app", &[])
            .stdin(stdin)
            .output()
            .unwrap();
        let text = [out.stdout, out.stderr].concat();
        let text = String::from_utf8_lossy(&text).into_owned();
        assert!(out.status.success(), "{args:?}: {text}");
        text
    }

    /// Run a command as another program does, with `answers` to its questions.
    pub fn ask_json(&self, args: &[&str], answers: &str) -> (bool, String) {
        use std::io::Write;
        let mut child = self
            .command(&[&["--ask", ASK_TOKEN], args].concat(), "work/app", &[])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        // It may end without reading them.
        let _ = child.stdin.take().unwrap().write_all(answers.as_bytes());
        let out = child.wait_with_output().unwrap();
        let text = [out.stdout, out.stderr].concat();
        (
            out.status.success(),
            String::from_utf8_lossy(&text).into_owned(),
        )
    }

    /// Run a command while an agent works, so it saves a change without applying it.
    pub fn while_busy(&self, args: &[&str]) -> String {
        let sessions = self.fake.join("sessions");
        fs::write(&sessions, "143 0 pts/0 01:02 claude\n").unwrap();
        let out = self.ok(args);
        fs::remove_file(sessions).unwrap();
        out
    }

    pub fn err(&self, args: &[&str]) -> String {
        let out = self.run(args);
        assert!(!out.status.success(), "{args:?} unexpectedly succeeded");
        String::from_utf8_lossy(&out.stderr).into_owned()
    }

    pub fn read(&self, name: &str) -> String {
        fs::read_to_string(self.fake.join(name)).unwrap_or_default()
    }

    /// The names of the engine's networks.
    pub fn networks(&self) -> Vec<String> {
        let files = fs::read_dir(&self.fake).unwrap();
        files
            .filter_map(|f| f.unwrap().file_name().into_string().ok())
            .filter_map(|f| f.strip_prefix("net.").map(String::from))
            .collect()
    }

    pub fn env_dir(&self) -> PathBuf {
        self.home.join(".config/dungeon/envs/default")
    }

    pub fn work(&self, name: &str) -> String {
        self.root.join("work").join(name).display().to_string()
    }

    pub fn init(&self) {
        self.ok(&[
            "init",
            "--project",
            &self.work("app"),
            "--ssh-port",
            "42999",
        ]);
    }
}
