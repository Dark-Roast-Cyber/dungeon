//! CLI behavior against a synthetic engine. These tests establish argument and
//! state handling only; they do not establish live container behavior.
#![cfg(target_os = "linux")]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const ENGINE: &str = r#"#!/bin/sh
s="$HOME/../fake"
printf '%s\n' "$*" >> "$s/calls"
[ -z "${DOCKER_HOST:-}${CONTAINER_HOST:-}" ] || echo leaked >> "$s/leaked"
[ "$(basename "$0")" = docker ] && [ "$1" = --context ] && shift 2
case "$1" in
  info|version) [ ! -e "$s/$(basename "$0")-broken" ] ;;
  build|pull)
    [ ! -e "$s/build-failed" ] || {
      echo "STEP 3/9: RUN apt-get update"; echo "synthetic build error" >&2; exit 125; }
    touch "$s/image" ;;
  image)
    case "$*" in *dungeon.home*) cat "$s/image-home" 2>/dev/null || echo "$HOME" ;; esac
    [ "$2" = prune ] || [ -e "$s/image" ] ;;
  run) [ ! -e "$s/home-blocked" ] || { echo "$HOME/src/my app"; exit 9; } ;;
  volume)
    case "$2" in
      inspect) [ -e "$s/volume" ] && cat "$s/volume" ;;
      create) echo "$4" | sed 's/^dev.dungeon.env=//' > "$s/volume" ;;
      rm) rm "$s/volume" ;;
    esac ;;
  container) [ -e "$s/container" ] && cat "$s/container" ;;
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
      *'echo "self $$"'*) echo "self 90"; cat "$s/sessions" 2>/dev/null || true ;;
      *"service stop"*) ;;
      *"service restart"*|*"service start"*) [ ! -e "$s/service-failed" ] ;;
      *"service status"*) [ ! -e "$s/service" ] || echo yes ;;
      *"grep -qxF"*) eval "key=\${$#}"
        [ ! -e "$s/grep-broken" ] || exit 127
        cat "$s/stdin" "$s/copied" 2>/dev/null | grep -qxF -- "$key" ;;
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

const KEYGEN: &str = r#"#!/bin/sh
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

const SSH: &str = "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$FAKE/ssh-calls\"\n";

const COPY_ID: &str = r#"#!/bin/sh
[ "$1" = -h ] && { echo "Usage: ssh-copy-id [-i [identity_file]] [-t target_path] [-F ssh_config] [[-o ssh_option] ...] [-p port] [user@]hostname"; exit 1; }
printf '%s\n' "$*" >> "$FAKE/copy-id-calls"
cat "$3" >> "$FAKE/copied"
"#;

const OLD_COPY_ID: &str = r#"#!/bin/sh
[ "$1" = -h ] && { echo "Usage: ssh-copy-id [-i [identity_file]] [-p port] [[-o ssh_option] ...] [user@]hostname" >&2; exit 1; }
printf '%s\n' "$*" >> "$FAKE/copy-id-calls"
"#;

struct Fixture {
    _root: tempfile::TempDir,
    root: PathBuf,
    home: PathBuf,
    fake: PathBuf,
    tools: PathBuf,
}

impl Fixture {
    fn new() -> Self {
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
            let path = tools.join(name);
            fs::write(&path, body).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        Self {
            _root: dir,
            root,
            home,
            fake,
            tools,
        }
    }

    fn tool(&self, name: &str, body: &str) {
        let path = self.tools.join(name);
        fs::write(&path, body).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn run(&self, args: &[&str]) -> Output {
        self.run_in(args, "work/app", &[])
    }

    fn run_in(&self, args: &[&str], cwd: &str, vars: &[(&str, &str)]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_dungeon"))
            .args(args)
            .env_clear()
            .envs(vars.iter().copied())
            .env("HOME", &self.home)
            .env("FAKE", &self.fake)
            .env("DOCKER_HOST", "tcp://remote.invalid:2375")
            .env("CONTAINER_HOST", "ssh://remote.invalid")
            .env("PATH", &self.tools)
            .current_dir(self.root.join(cwd))
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap()
    }

    fn ok(&self, args: &[&str]) -> String {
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

    fn err(&self, args: &[&str]) -> String {
        let out = self.run(args);
        assert!(!out.status.success(), "{args:?} unexpectedly succeeded");
        String::from_utf8_lossy(&out.stderr).into_owned()
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.fake.join(name)).unwrap_or_default()
    }

    fn env_dir(&self) -> PathBuf {
        self.home.join(".config/dungeon/envs/default")
    }

    fn work(&self, name: &str) -> String {
        self.root.join("work").join(name).display().to_string()
    }

    fn init(&self) {
        self.ok(&[
            "init",
            "--project",
            &self.work("app"),
            "--ssh-port",
            "42999",
        ]);
    }
}

fn config(path: &Path) -> serde_json::Value {
    serde_json::from_slice(&fs::read(path.join("config.json")).unwrap()).unwrap()
}

impl Fixture {
    fn defaults(&self) -> PathBuf {
        self.home.join(".config/dungeon/defaults.json")
    }

    /// Engine calls since the last `take_calls`.
    fn take_calls(&self) -> String {
        let calls = self.read("calls");
        let _ = fs::remove_file(self.fake.join("calls"));
        calls
    }
}

fn opened(calls: &str, workdir: &str, container: &str, harness: &str) -> bool {
    let line = format!("--workdir {workdir} {container} {harness}");
    calls
        .lines()
        .any(|l| l.starts_with("exec ") && l.ends_with(&line))
}

#[test]
fn bare_dungeon_creates_starts_and_opens_the_remembered_harness_without_sharing_cwd() {
    let f = Fixture::new();
    assert!(f.err(&[]).contains("--agent"));
    assert!(!f.env_dir().exists() && !f.defaults().exists());

    f.ok(&["--agent", "claude"]);
    let defaults: serde_json::Value =
        serde_json::from_slice(&fs::read(f.defaults()).unwrap()).unwrap();
    assert_eq!(defaults, serde_json::json!({"harness": "claude"}));
    let cfg = config(&f.env_dir());
    assert_eq!(cfg["harnesses"], serde_json::json!(["claude"]));
    assert_eq!(cfg["opencode_config"], "follow");
    let args = f.read("create-args");
    assert_eq!(args.lines().filter(|l| l.starts_with("type=")).count(), 1);
    assert!(!args.contains(&f.work("app")), "cwd was shared: {args}");
    let calls = f.take_calls();
    assert!(
        calls
            .contains("npm install --global --no-fund --no-audit @anthropic-ai/claude-code@latest")
    );
    assert!(
        opened(
            &calls,
            f.home.to_str().unwrap(),
            "dungeon-default",
            "claude"
        ),
        "{calls}"
    );

    f.ok(&[]);
    let calls = f.take_calls();
    assert!(
        opened(
            &calls,
            f.home.to_str().unwrap(),
            "dungeon-default",
            "claude"
        ),
        "{calls}"
    );
    assert!(!calls.contains("npm install"));
    assert!(
        !calls
            .lines()
            .any(|l| l.starts_with("create") || l.starts_with("rm "))
    );

    f.ok(&["-d", "work", "init", "--project", &f.work("app")]);
    let hinted = f.ok(&[]);
    assert!(
        hinted.contains("dungeon \"default\" could not see this folder")
            && hinted.contains("`dungeon -d work`"),
        "{hinted}"
    );
    let elsewhere = f.run_in(&[], "work/lib", &[]);
    let elsewhere = String::from_utf8_lossy(&elsewhere.stderr).into_owned();
    assert!(
        elsewhere.contains("`dungeon share .`") && !elsewhere.contains("dungeon -d work"),
        "{elsewhere}"
    );
    f.take_calls();

    f.ok(&["shell"]);
    f.ok(&["exec", "ls", "-d", "x"]);
    let calls = f.take_calls();
    assert!(calls.contains("sh -c shell=$(getent passwd"), "{calls}");
    assert!(calls.contains("dungeon-default ls -d x"), "{calls}");
    assert!(
        f.err(&["--agent", "codex", "status"])
            .contains("leave them out")
    );

    // Naming the path once records the directory's dungeon in defaults.json.
    let f = Fixture::new();
    let app = f.work("app");
    let named = f.ok(&["-d", "work", "--agent", "claude", "--yes", &app]);
    assert!(named.contains("now opens dungeon \"work\""), "{named}");
    let defaults: serde_json::Value =
        serde_json::from_slice(&fs::read(f.defaults()).unwrap()).unwrap();
    assert_eq!(defaults["projects"][&app]["dungeon"], "work");
    f.take_calls();
    let again = f.ok(&[]);
    assert!(!again.contains("now opens dungeon") && !again.contains("could not see this folder"));
    let calls = f.take_calls();
    assert!(
        opened(&calls, "/workspace/app", "dungeon-work", "claude"),
        "{calls}"
    );
    assert!(f.ok(&["status"]).starts_with("work: "));
    // Only naming a dungeon records it, not being the only one.
    f.ok(&["--yes", &f.work("lib")]);
    let defaults = fs::read_to_string(f.defaults()).unwrap();
    assert!(!defaults.contains("work/lib"), "{defaults}");
    // DUNGEON_ENV still wins. Elsewhere the only dungeon is used; with a second
    // one, plain commands mean `default` until another is chosen.
    let status = |cwd: &str, vars: &[(&str, &str)]| {
        let out = f.run_in(&["status"], cwd, vars);
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    assert!(!status("work/app", &[("DUNGEON_ENV", "default")]).starts_with("work: "));
    assert!(status("work/lib", &[]).starts_with("work: "));
    f.ok(&["-d", "other", "init"]);
    assert!(!status("work/lib", &[]).starts_with("work: "));
    assert!(f.err(&["config", "default", "nope"]).contains("no dungeon"));
    f.ok(&["config", "default", "work"]);
    let both = status("work/lib", &[]);
    assert!(
        both.starts_with("work: ")
            && both.contains("\nOther dungeons (choose one with -d NAME):\n  other "),
        "{both}"
    );
    assert!(f.ok(&["config"]).contains("Dungeon  work"));

    // A destroyed dungeon is not selected, and so not created again.
    f.ok(&["-d", "work", "destroy", "--yes"]);
    let defaults = fs::read_to_string(f.defaults()).unwrap();
    assert!(!defaults.contains("work"), "{defaults}");
    assert!(status("work/app", &[]).starts_with("other: "));
}

#[test]
fn direct_login_installs_only_the_missing_harness_before_authentication() {
    let f = Fixture::new();
    f.init();
    for (name, package, login) in [
        ("claude", "@anthropic-ai/claude-code", "claude auth login"),
        ("codex", "@openai/codex", "codex login"),
        ("opencode", "@opencode/cli", "opencode auth login"),
    ] {
        f.ok(&["login", name, "--browser"]);
        let calls = f.take_calls();
        let install = format!("npm install --global --no-fund --no-audit {package}@latest\n");
        assert!(
            calls
                .find(&install)
                .is_some_and(|i| i < calls.find(login).unwrap()),
            "{calls}"
        );
    }
    let device = f.ok(&["login", "codex"]);
    assert!(device.contains("in any browser"), "{device}");
    assert!(!f.take_calls().contains("npm install"));
    let local = f.ok(&["login", "claude"]);
    assert!(local.contains("sign-in URL on this computer"), "{local}");
    let remote = f.run_in(
        &["login", "claude"],
        "work/app",
        &[("SSH_CONNECTION", "192.0.2.1 50000 192.0.2.2 22")],
    );
    let remote = String::from_utf8_lossy(&remote.stderr);
    assert!(
        remote.contains("paste the full redirected URL")
            && remote.contains("ssh -N -L PORT:localhost:PORT")
            && !remote.contains("sign-in URL on this computer"),
        "{remote}"
    );
    f.take_calls();
    f.ok(&["-d", "default", "update"]);
    let calls = f.take_calls();
    assert!(
        calls.contains("@openai/codex@latest")
            && calls.contains("@anthropic-ai/claude-code@latest")
    );
}

#[test]
fn auth_setup_is_per_harness_and_a_failed_login_does_not_launch_or_mark_setup() {
    let f = Fixture::new();
    f.ok(&["--agent", "claude", "--auth", "skip"]);
    assert!(!f.take_calls().contains("claude auth login"));
    fs::write(f.fake.join("login-failed"), "").unwrap();
    let failed = f.run(&["--agent", "codex", "--auth", "login"]);
    assert_eq!(failed.status.code(), Some(17));
    let calls = f.take_calls();
    assert!(calls.contains("codex login --device-auth"));
    assert!(!opened(
        &calls,
        f.home.to_str().unwrap(),
        "dungeon-default",
        "codex"
    ));
    assert_eq!(
        config(&f.env_dir())["auth_setup"],
        serde_json::json!(["claude"])
    );
    fs::remove_file(f.fake.join("login-failed")).unwrap();
    f.ok(&["login", "codex"]);
    assert_eq!(
        config(&f.env_dir())["auth_setup"],
        serde_json::json!(["claude", "codex"])
    );
}

#[test]
fn installs_are_quiet_unless_verbose_and_replay_output_on_failure() {
    let f = Fixture::new();
    f.init();
    f.ok(&["up"]);
    let quiet = f.ok(&["update", "harness", "claude"]);
    assert!(quiet.contains("[ok] Installed claude"), "{quiet}");
    assert!(!quiet.contains("synthetic npm"), "{quiet}");
    let verbose = f.ok(&["--verbose", "update", "harness", "codex"]);
    assert!(verbose.contains("synthetic npm progress"), "{verbose}");
    fs::write(f.fake.join("npm-failed"), "").unwrap();
    let failed =
        String::from_utf8_lossy(&f.run(&["update", "harness", "opencode"]).stderr).into_owned();
    assert!(
        failed.contains("[failed] Could not install opencode"),
        "{failed}"
    );
    let replay = failed.split("Install output:\n").nth(1).unwrap_or_default();
    assert!(
        replay.contains("synthetic npm progress\nsynthetic npm error\n"),
        "{failed}"
    );
    assert!(!failed.contains('\x1b'), "{failed}");
}

#[test]
fn a_failed_build_reports_its_step_and_replays_the_output_once_without_terminal_control() {
    let f = Fixture::new();
    f.init();
    fs::write(f.fake.join("build-failed"), "").unwrap();
    let failed = f.err(&["up"]);
    assert!(
        failed.contains("-- Image build\nBuilding system image ...\n[failed] System image build failed  step 3/9  "),
        "{failed}"
    );
    assert!(
        failed.contains("Build output:\nSTEP 3/9: RUN apt-get update\nsynthetic build error\n\ndungeon: podman build failed"),
        "{failed}"
    );
    assert_eq!(failed.matches("synthetic build error").count(), 1);
    assert!(!failed.contains(['\x1b', '\r']), "{failed}");
}

#[test]
fn codex_browser_auth_uses_browser_oauth_instead_of_a_device_code() {
    let f = Fixture::new();
    let out = f.ok(&["--agent", "codex", "--auth", "browser"]);
    let calls = f.take_calls();
    let login = calls
        .lines()
        .find(|l| l.contains("codex login"))
        .unwrap_or_default();
    assert!(
        !login.is_empty() && !login.contains("--device-auth"),
        "{calls}"
    );
    assert!(out.contains("[ok] Signed in to Codex"), "{out}");
    fs::write(f.fake.join("login-failed"), "").unwrap();
    let failed = String::from_utf8_lossy(&f.run(&["login", "codex"]).stderr).into_owned();
    assert!(
        failed.contains("Codex sign-in failed (exit 17)")
            && failed.contains("`dungeon login codex --browser`"),
        "{failed}"
    );
}

#[test]
fn dungeon_path_mounts_only_after_approval_and_reuses_matching_projects() {
    let f = Fixture::new();
    assert!(
        f.err(&["--agent", "claude", &f.work("lib")])
            .contains("--yes")
    );
    assert!(!f.defaults().exists() && !f.env_dir().exists());
    f.ok(&["--agent", "codex"]);
    let lib = f.work("lib");
    let refused = f.err(&[&lib]);
    assert!(refused.contains("--yes"), "{refused}");
    assert!(refused.contains("This restarts the dungeon"), "{refused}");
    assert_eq!(config(&f.env_dir())["projects"], serde_json::json!([]));
    f.take_calls();

    f.ok(&[&lib, "--yes"]);
    let calls = f.take_calls();
    assert_eq!(
        calls.lines().filter(|l| *l == "rm dungeon-default").count(),
        1
    );
    assert!(f.read("create-args").contains("dst=/workspace/lib"));
    assert!(
        opened(&calls, "/workspace/lib", "dungeon-default", "codex"),
        "{calls}"
    );

    fs::create_dir(f.root.join("work/lib/sub")).unwrap();
    f.ok(&[&format!("{lib}/sub/../sub")]);
    let calls = f.take_calls();
    assert!(!calls.lines().any(|l| l.starts_with("rm ")));
    assert!(
        opened(&calls, "/workspace/lib/sub", "dungeon-default", "codex"),
        "{calls}"
    );

    // The synthetic engine models one container, so the named dungeon gets its own fixture.
    // A read-only project is reused; -e and -d select the same dungeon; --harness overrides once.
    let g = Fixture::new();
    g.ok(&["--agent", "codex"]);
    g.ok(&["destroy", "--yes"]);
    g.ok(&["-e", "work", "init", "--ssh-port", "42996"]);
    g.ok(&["-e", "work", "project", "add", &g.work("app"), "--readonly"]);
    g.take_calls();
    g.ok(&["-d", "work", &g.work("app"), "--agent", "claude"]);
    let calls = g.take_calls();
    assert!(
        opened(&calls, "/workspace/app", "dungeon-work", "claude"),
        "{calls}"
    );
    let defaults = fs::read_to_string(g.defaults()).unwrap();
    assert!(defaults.contains("codex") && !defaults.contains("claude"));
}

#[test]
fn defaults_pick_image_and_harnesses_and_named_update_refreshes_them() {
    let f = Fixture::new();
    let lib = f.work("lib");
    let write = |image: &str| {
        let text = serde_json::json!({
            "image": image,
            "harnesses": ["codex"],
            "projects": { lib.clone(): { "harness": "claude" } }
        });
        fs::create_dir_all(f.defaults().parent().unwrap()).unwrap();
        fs::write(f.defaults(), text.to_string()).unwrap();
    };
    write("localhost/custom:1");
    f.ok(&["-d", "work", &lib, "--yes"]);
    let work = f.home.join(".config/dungeon/envs/work");
    assert_eq!(config(&work)["image"], "localhost/custom:1");
    let calls = f.take_calls();
    assert!(calls.contains("pull localhost/custom:1"));
    assert!(calls.contains("@anthropic-ai/claude-code@latest @openai/codex@latest"));
    assert!(
        opened(&calls, "/workspace/lib", "dungeon-work", "claude"),
        "{calls}"
    );

    write("localhost/other:2");
    assert!(
        f.ok(&["-d", "work", &lib])
            .contains("keeps localhost/custom:1")
    );
    assert_eq!(config(&work)["image"], "localhost/custom:1");
    f.take_calls();

    for flag in ["-d", "-e"] {
        f.ok(&[flag, "work", "update"]);
        assert!(
            f.take_calls()
                .contains("npm install --global --no-fund --no-audit @anthropic-ai/claude-code@latest @openai/codex@latest")
        );
    }
    let status = f.ok(&["-d", "work", "status", "-v"]);
    assert!(status.contains("`dungeon login claude`"), "{status}");
    assert!(status.contains("`dungeon update agent codex`"), "{status}");
}

#[test]
fn attach_installs_and_reuses_a_private_stable_client_over_an_old_path_binary() {
    let f = Fixture::new();
    f.init();
    for (name, script) in [
        ("opencode", "#!/bin/sh\necho v2.5.1\n"),
        (
            "npm",
            r#"#!/bin/sh
set -eu
test "$PWD" = "$HOME/.config/dungeon/client"
test "$4" = "$PWD"
test "$7" = "@opencode/cli@latest"
echo install >> "$FAKE/client-installs"
/usr/bin/mkdir -p bin
printf '#!/bin/sh\necho opencode v2.6.3\n' > bin/opencode
/usr/bin/chmod +x bin/opencode
"#,
        ),
    ] {
        let path = f.tools.join(name);
        fs::write(&path, script).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    // The fake SSH process exits instead of forwarding a real server.
    // Opening OpenCode uses the guest's own client and installs nothing here.
    f.ok(&["--agent", "opencode"]);
    assert!(f.read("client-installs").is_empty());
    for _ in 0..2 {
        let error = f.err(&["attach"]);
        assert!(error.contains("SSH tunnel exited"), "{error}");
        assert!(!error.contains("differ"), "{error}");
    }
    assert_eq!(f.read("client-installs"), "install\n");
    assert_eq!(
        fs::read_to_string(f.tools.join("opencode")).unwrap(),
        "#!/bin/sh\necho v2.5.1\n"
    );
}

#[test]
fn opencode_config_modes_are_persisted_and_applied_with_one_recreate() {
    let f = Fixture::new();
    f.init();
    let source = f.home.join(".config/opencode");
    fs::create_dir_all(&source).unwrap();
    fs::write(source.join("AGENTS.md"), "synthetic").unwrap();
    f.ok(&["import", "opencode", "--yes"]);
    assert_eq!(config(&f.env_dir())["opencode_config"], "copy");
    f.ok(&["up"]);
    f.take_calls();

    // Declined (non-interactive) copy changes nothing.
    assert!(
        !f.run(&["--agent", "claude", "--config", "copy"])
            .status
            .success()
    );
    assert_eq!(config(&f.env_dir())["opencode_config"], "copy");

    f.ok(&[
        "--agent",
        "claude",
        "--config",
        "none",
        &f.work("lib"),
        "--yes",
    ]);
    let calls = f.take_calls();
    assert_eq!(
        calls.lines().filter(|l| l.starts_with("rm ")).count(),
        1,
        "{calls}"
    );
    assert!(!f.env_dir().join("import/opencode").exists());
    let cfg = config(&f.env_dir());
    assert_eq!(cfg["opencode_config"], "none");
    assert_eq!(cfg["opencode_import"], serde_json::json!([]));
    assert!(!f.read("create-args").contains(".config/opencode"));

    // Follow is non-interactive here, so it never prompts or changes the snapshot.
    f.ok(&["--agent", "opencode", "--config", "follow"]);
    assert_eq!(config(&f.env_dir())["opencode_config"], "follow");
    assert!(!f.take_calls().lines().any(|l| l.starts_with("rm ")));
    f.ok(&["import", "opencode", "--remove"]);
    assert_eq!(config(&f.env_dir())["opencode_config"], "none");
}

#[test]
fn engine_auto_prefers_podman_then_docker_and_override_is_explicit() {
    let f = Fixture::new();
    f.init();
    assert_eq!(config(&f.env_dir())["engine"], "podman");

    fs::write(f.fake.join("podman-broken"), "").unwrap();
    f.ok(&["-e", "second", "init", "--ssh-port", "42998"]);
    let second = f.home.join(".config/dungeon/envs/second");
    assert_eq!(config(&second)["engine"], "docker");
    assert!(
        f.err(&["-e", "third", "init", "--engine", "podman"])
            .contains("podman does not work here")
    );
    assert!(
        f.read("calls")
            .lines()
            .any(|l| l.starts_with("--context default version"))
    );
}

#[test]
fn up_creates_a_loopback_guest_with_persistent_home_and_pinned_host_key() {
    let f = Fixture::new();
    f.init();
    f.ok(&["up"]);
    let args = f.read("create-args");
    assert!(!args.contains("--pids-limit"), "no process cap by default");
    let record: serde_json::Value =
        serde_json::from_slice(&fs::read(f.env_dir().join("created.json")).unwrap()).unwrap();
    assert!(
        f.read("container")
            .trim()
            .ends_with(record["spec"].as_str().unwrap())
    );
    assert!(
        record["args"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a == "--cap-drop=ALL")
    );
    let lines: Vec<&str> = args.lines().collect();
    for expected in [
        "127.0.0.1:42999:2222",
        &format!(
            "type=volume,src=dungeon-default-home,dst={}",
            f.home.display()
        ),
        "--userns=keep-id",
        "--cap-drop=ALL",
        "label=disable",
        "dev.dungeon.env=default",
    ] {
        assert!(lines.contains(&expected), "missing {expected}: {args}");
    }
    assert!(
        lines.contains(&format!("type=bind,src={},dst=/workspace/app", f.work("app")).as_str())
    );
    assert_eq!(lines.iter().filter(|l| l.starts_with("type=")).count(), 2);
    assert!(!args.contains(".sock"));
    // The host home gives the guest home its path, never its content.
    assert!(!args.contains(&format!("src={}", f.home.display())));
    assert!(f.read("calls").contains("--build-arg DUNGEON_UID="));
    assert_eq!(f.read("stdin"), "ssh-ed25519 AAAAsynthetic dungeon\n");
    let known = fs::read_to_string(f.env_dir().join("known_hosts")).unwrap();
    assert!(known.starts_with("[127.0.0.1]:42999 ssh-ed25519 AAAAC3"));
    let ssh_config = fs::read_to_string(f.env_dir().join("ssh_config")).unwrap();
    assert!(
        ssh_config.contains("HostName 127.0.0.1")
            && ssh_config.contains("StrictHostKeyChecking yes")
    );
    assert!(
        f.read("leaked").is_empty(),
        "engine overrides leaked to the engine client"
    );
    let mode = fs::metadata(f.env_dir()).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o700);
}

#[test]
fn process_limit_is_opt_in_at_init() {
    let f = Fixture::new();
    assert!(f.err(&["init", "--pids-limit", "10"]).contains("10"));
    f.ok(&["init", "--ssh-port", "42999", "--pids-limit", "8192"]);
    assert_eq!(config(&f.env_dir())["pids_limit"], 8192);
    f.ok(&["up"]);
    assert!(
        f.read("create-args")
            .lines()
            .any(|l| l == "--pids-limit=8192")
    );
}

#[test]
fn git_guard_is_opt_in_at_init() {
    let plain = Fixture::new();
    fs::create_dir_all(Path::new(&plain.work("app")).join(".git")).unwrap();
    fs::write(Path::new(&plain.work("app")).join(".git/config"), "").unwrap();
    plain.init();
    plain.ok(&["up"]);
    assert!(
        !plain.read("create-args").contains("/.git"),
        "no guard by default"
    );

    let f = Fixture::new();
    let app = f.work("app");
    fs::create_dir_all(Path::new(&app).join(".git")).unwrap();
    fs::write(Path::new(&app).join(".git/config"), "").unwrap();
    f.ok(&[
        "init",
        "--project",
        &app,
        "--ssh-port",
        "42999",
        "--git-guard",
    ]);
    assert_eq!(config(&f.env_dir())["git_guard"], true);
    f.ok(&["up"]);
    let args = f.read("create-args");
    let lines: Vec<&str> = args.lines().collect();
    let config = format!("type=bind,src={app}/.git/config,dst=/workspace/app/.git/config,readonly");
    assert!(lines.contains(&config.as_str()), "{args}");
    // Changes are told per repository, not per mount.
    let file = f.env_dir().join("config.json");
    let mut off = self::config(&f.env_dir());
    off["git_guard"] = false.into();
    fs::write(&file, off.to_string()).unwrap();
    let change = f.ok(&["status"]);
    assert_eq!(change.matches("no longer read-only").count(), 1, "{change}");
    f.ok(&["project", "remove", "app"]);
    let change = f.ok(&["status"]);
    assert!(
        change.contains("app is no longer shared") && !change.contains("Git settings"),
        "{change}"
    );
}

#[test]
fn added_projects_need_recreate_which_keeps_the_home_volume() {
    let f = Fixture::new();
    f.init();
    f.ok(&["up"]);
    f.ok(&["project", "add", &f.work("lib")]);
    assert!(f.err(&["up"]).contains("dungeon reload"));
    f.ok(&["recreate"]);
    let calls = f.read("calls");
    assert!(calls.lines().any(|l| l == "rm dungeon-default"));
    assert!(!calls.contains("volume rm"));
    assert!(f.read("create-args").contains("dst=/workspace/lib"));
    f.ok(&["project", "remove", "lib"]);
    assert!(
        f.ok(&["status"])
            .contains("work/lib is no longer shared\nApply this with `dungeon reload`")
    );

    // Changes are described; raw container options only appear with --verbose.
    f.ok(&["project", "add", &f.work("lib"), "--readonly"]);
    let change = f.ok(&["reload"]);
    assert!(
        change.contains("lib becomes read-only (was read/write)")
            && change.contains("Agents can edit /tmp")
            && change.contains("Agents can read /tmp")
            && !change.contains("SSH"),
        "{change}"
    );
    assert!(!change.contains("type=bind"), "{change}");
    f.ok(&["project", "remove", "lib"]);
    let change = f.ok(&["--verbose", "reload"]);
    assert!(change.contains("- type=bind,src="), "{change}");
}

#[test]
fn named_env_copy_is_isolated_persistent_and_removed_only_explicitly() {
    let f = Fixture::new();
    let lib = f.root.join("work/lib");
    fs::write(lib.join("main.rs"), "original").unwrap();
    fs::write(lib.join(".env.local"), "synthetic").unwrap();
    fs::write(f.root.join("outside"), "synthetic").unwrap();
    std::os::unix::fs::symlink(f.root.join("outside"), lib.join("link")).unwrap();
    f.ok(&[
        "-e",
        "work",
        "init",
        "--project",
        &f.work("app"),
        "--ssh-port",
        "42997",
    ]);
    assert!(
        f.err(&[
            "-e",
            "work",
            "project",
            "add",
            &f.work("lib"),
            "--copy",
            "--readonly"
        ])
        .contains("cannot be used with")
    );
    let added = f.ok(&[
        "-e",
        "work",
        "project",
        "add",
        &f.work("lib"),
        "--copy",
        "--name",
        "scratch",
    ]);
    assert!(added.contains("skipped .env.local") && added.contains("skipped link (symlink)"));
    f.ok(&["-e", "work", "project", "add", &f.work("lib"), "--readonly"]);
    let env_dir = f.home.join(".config/dungeon/envs/work");
    let copy = env_dir.join("copies/scratch");
    assert_eq!(
        fs::read_to_string(copy.join("main.rs")).unwrap(),
        "original"
    );
    assert!(!copy.join(".env.local").exists() && fs::symlink_metadata(copy.join("link")).is_err());

    f.ok(&["-e", "work", "up"]);
    let args = f.read("create-args");
    let lines: Vec<&str> = args.lines().collect();
    let copy_mount = format!("type=bind,src={},dst=/workspace/scratch", copy.display());
    let ro_mount = format!(
        "type=bind,src={},dst=/workspace/lib,readonly",
        f.work("lib")
    );
    assert!(lines.contains(&copy_mount.as_str()), "{args}");
    assert!(lines.contains(&ro_mount.as_str()), "{args}");
    assert!(!args.contains("dst=/workspace/scratch,readonly"));

    let listed = f.ok(&["-e", "work", "project", "list"]);
    assert!(listed.contains(&format!("/workspace/scratch\tcopy\t{}", f.work("lib"))));
    assert!(listed.contains(&format!("/workspace/lib\treadonly\t{}", f.work("lib"))));
    assert!(
        f.ok(&["list"])
            .contains("work\tpodman\t127.0.0.1:42997\tapp(live) scratch(copy) lib(readonly)")
    );
    let status = f.ok(&["-e", "work", "status", "-v"]);
    assert!(
        status.contains("at /workspace/scratch (safe copy)"),
        "{status}"
    );
    assert!(status.contains("at /workspace/lib (read-only)"), "{status}");

    // Guest writes land in the copy only; the copy survives losing its source.
    fs::write(copy.join("main.rs"), "guest edit").unwrap();
    assert_eq!(fs::read_to_string(lib.join("main.rs")).unwrap(), "original");

    // Reviewed write-back: diff changes nothing and apply needs approval.
    fs::write(copy.join("new.rs"), "guest file").unwrap();
    fs::write(copy.join(".npmrc"), "guest").unwrap();
    let diff = f.run(&["-e", "work", "diff", "scratch"]);
    assert_eq!(
        String::from_utf8_lossy(&diff.stdout),
        "M\tmain.rs\nA\tnew.rs\n"
    );
    assert!(String::from_utf8_lossy(&diff.stderr).contains(".npmrc (may hold credentials)"));
    assert_eq!(fs::read_to_string(lib.join("main.rs")).unwrap(), "original");
    assert!(f.err(&["-e", "work", "apply", "scratch"]).contains("--yes"));
    assert!(!lib.join("new.rs").exists());
    let applied = f.ok(&["-e", "work", "apply", "scratch", "--yes"]);
    assert!(
        applied.contains("2 files written and 0 deleted"),
        "{applied}"
    );
    assert_eq!(
        fs::read_to_string(lib.join("main.rs")).unwrap(),
        "guest edit"
    );
    assert!(lib.join("new.rs").is_file() && !lib.join(".npmrc").exists());
    let diff = f.run(&["-e", "work", "diff", "scratch"]);
    assert!(diff.status.success() && diff.stdout.is_empty());
    fs::write(lib.join("main.rs"), "host edit").unwrap();
    fs::write(copy.join("main.rs"), "second guest edit").unwrap();
    let conflict = f.run(&["-e", "work", "apply", "scratch", "--yes"]);
    assert!(!conflict.status.success());
    assert_eq!(
        String::from_utf8_lossy(&conflict.stdout),
        "C\tmain.rs\t(changed in your folder)\n"
    );
    assert_eq!(
        fs::read_to_string(lib.join("main.rs")).unwrap(),
        "host edit"
    );
    assert!(
        f.err(&["-e", "work", "diff", "app"])
            .contains("no copy to compare")
    );
    fs::write(copy.join("main.rs"), "guest edit").unwrap();
    assert!(env_dir.join("baselines/scratch.json").is_file());

    f.ok(&["-e", "work", "project", "remove", "lib"]);
    fs::remove_dir_all(&lib).unwrap();
    f.ok(&["-e", "work", "recreate"]);
    assert!(f.read("create-args").lines().any(|l| l == copy_mount));
    assert_eq!(
        fs::read_to_string(copy.join("main.rs")).unwrap(),
        "guest edit"
    );

    let refused = f.err(&["-e", "work", "project", "remove", "scratch"]);
    assert!(refused.contains("`dungeon discard scratch`"), "{refused}");
    assert!(copy.join("main.rs").is_file());
    assert!(
        f.err(&["-e", "work", "project", "remove", "app", "--delete-copy"])
            .contains("only for safe copies")
    );
    f.ok(&[
        "-e",
        "work",
        "project",
        "remove",
        "scratch",
        "--delete-copy",
    ]);
    assert!(!copy.exists() && !env_dir.join("baselines/scratch.json").exists());
    assert!(f.ok(&["-e", "work", "status"]).contains("After a restart:"));
    assert!(
        !f.env_dir().exists(),
        "the default environment was never touched"
    );
}

#[test]
fn safe_mode_opens_a_copy_refreshes_it_and_writes_back_only_on_request() {
    let f = Fixture::new();
    let lib = f.work("lib");
    let host = f.root.join("work/lib");
    fs::write(host.join("main.rs"), "original").unwrap();
    fs::write(host.join("notes.md"), "v1").unwrap();
    assert!(
        f.err(&["--agent", "codex", "--safe", &lib])
            .contains("--yes")
    );
    assert!(!f.env_dir().exists());

    let first = f.ok(&["--agent", "codex", "--safe", &lib, "--yes"]);
    let copy = f.env_dir().join("copies/lib");
    assert!(first.contains("has no changes to apply"), "{first}");
    assert!(
        f.read("create-args")
            .contains(&format!("src={},dst=/workspace/lib", copy.display()))
    );
    assert!(opened(
        &f.take_calls(),
        "/workspace/lib",
        "dungeon-default",
        "codex"
    ));

    // The guest edits one file; the host edits another. Reopening from the
    // directory needs no flag, takes the host edit and writes nothing back.
    fs::write(copy.join("main.rs"), "guest edit").unwrap();
    fs::write(host.join("notes.md"), "v2").unwrap();
    let again = f.run_in(&[], "work/lib", &[]);
    let again = String::from_utf8_lossy(&again.stderr).into_owned();
    assert!(
        again.contains("latest changes from")
            && again.contains("Apply them with `dungeon apply lib`"),
        "{again}"
    );
    assert_eq!(fs::read_to_string(copy.join("notes.md")).unwrap(), "v2");
    assert_eq!(
        fs::read_to_string(host.join("main.rs")).unwrap(),
        "original"
    );
    let calls = f.take_calls();
    assert!(opened(&calls, "/workspace/lib", "dungeon-default", "codex"));
    assert!(!calls.lines().any(|l| l.starts_with("rm ")), "{calls}");
    assert!(f.err(&[&lib, "--yes"]).contains("works on a safe copy"));

    let diff = f.run_in(&["diff"], "work/lib", &[]);
    assert_eq!(String::from_utf8_lossy(&diff.stdout), "M\tmain.rs\n");
    assert!(f.ok(&["status"]).contains("1 change to review"));
    f.ok(&["apply", "--yes"]);
    assert_eq!(
        fs::read_to_string(host.join("main.rs")).unwrap(),
        "guest edit"
    );
    assert!(f.ok(&["status"]).contains("no changes to apply"));

    fs::write(copy.join("main.rs"), "unsaved").unwrap();
    assert!(f.err(&["discard"]).contains("--yes"));
    let discarded = f.ok(&["discard", "--yes"]);
    assert!(discarded.contains("loses 1 change"), "{discarded}");
    assert!(!copy.exists());
    assert_eq!(
        fs::read_to_string(host.join("main.rs")).unwrap(),
        "guest edit"
    );
    assert!(f.err(&["diff"]).contains("no safe copies"));
}

#[test]
fn host_home_and_foreign_containers_are_refused() {
    let f = Fixture::new();
    f.init();
    let home = f.home.display().to_string();
    assert!(
        f.err(&["project", "add", &home])
            .contains("your whole home")
    );
    assert!(
        f.err(&["project", "add", &f.root.display().to_string()])
            .contains("your whole home")
    );
    fs::create_dir_all(f.home.join(".ssh")).unwrap();
    let ssh_dir = format!("{home}/.ssh");
    for extra in [None, Some("--copy"), Some("--readonly")] {
        let mut args = vec!["project", "add", ssh_dir.as_str()];
        args.extend(extra);
        assert!(f.err(&args).contains("holds logins"), "{args:?}");
    }
    assert!(
        f.err(&["project", "add", &home, "--copy"])
            .contains("your whole home")
    );
    assert!(!f.env_dir().join("copies").exists());
    fs::write(f.fake.join("container"), "running|someone-else|x\n").unwrap();
    assert!(f.err(&["down"]).contains("does not belong"));
    assert!(f.err(&["recreate"]).contains("does not belong"));
    let calls = f.read("calls");
    assert!(
        !calls
            .lines()
            .any(|l| l.starts_with("stop") || l.starts_with("rm "))
    );
}

#[test]
fn host_extensions_are_skipped_with_guidance_unless_explicitly_named() {
    let f = Fixture::new();
    f.init();
    let source = f.home.join(".config/opencode");
    for dir in ["plugin", "plugins", "tool", "tools"] {
        fs::create_dir_all(source.join(dir)).unwrap();
        fs::write(source.join(dir).join("host.js"), "synthetic").unwrap();
    }
    let empty = f.err(&["import", "opencode", "--yes"]);
    assert!(
        empty.contains("Skipped") && empty.contains("plugins") && empty.contains("tools"),
        "{empty}"
    );
    fs::write(source.join("AGENTS.md"), "instructions").unwrap();
    let out = f.run(&["import", "opencode", "--yes"]);
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("Skipped"));
    let snapshot = f.env_dir().join("import/opencode");
    assert_eq!(fs::read_dir(&snapshot).unwrap().count(), 1);
    assert!(snapshot.join("AGENTS.md").exists());
    f.ok(&["import", "opencode", "AGENTS.md", "plugins", "--yes"]);
    assert!(snapshot.join("plugins/host.js").exists());
    assert!(!snapshot.join("tools").exists());

    // --add keeps the current selection; the default review names the command.
    let hint = f.err(&["import", "opencode"]);
    assert!(
        hint.contains("`dungeon import opencode --add plugin plugins tool tools`"),
        "{hint}"
    );
    f.ok(&["import", "opencode", "--add", "tools", "--yes"]);
    assert_eq!(
        config(&f.env_dir())["opencode_import"],
        serde_json::json!(["AGENTS.md", "plugins", "tools"])
    );
    assert!(snapshot.join("plugins/host.js").exists() && snapshot.join("tools/host.js").exists());
    assert!(f.err(&["import", "opencode", "--add"]).contains("ENTRIES"));

    // A plugin that loads an unshared host file is left out; the others stay.
    let missing = f.home.join(".local/share/x.mjs").display().to_string();
    fs::write(
        source.join("plugins/broken.js"),
        format!("import x from \"{missing}\";\n"),
    )
    .unwrap();
    let review = f.ok(&["import", "opencode", "plugins", "--yes"]);
    assert!(
        review.contains(&format!("plugins/broken.js imports {missing}")),
        "{review}"
    );
    assert!(snapshot.join("plugins/host.js").exists());
    assert!(!snapshot.join("plugins/broken.js").exists());
}

#[test]
fn opencode_import_is_a_reviewed_read_only_snapshot_without_credentials() {
    let f = Fixture::new();
    f.init();
    let source = f.home.join(".config/opencode");
    fs::create_dir_all(source.join("agents")).unwrap();
    fs::write(source.join("AGENTS.md"), "synthetic").unwrap();
    fs::write(source.join("agents/a.md"), "synthetic").unwrap();
    fs::create_dir_all(source.join("agents/nested")).unwrap();
    fs::write(source.join("agents/nested/b\x1bc.md"), "synthetic").unwrap();
    fs::write(source.join("auth.json"), "synthetic").unwrap();
    fs::write(source.join("opencode.json"), "{}").unwrap();
    assert!(f.err(&["import", "opencode"]).contains("--yes"));
    let review = f.ok(&["import", "opencode", "--yes"]);
    assert!(review.contains("uses them when it starts"), "{review}");
    assert!(
        review.contains("  agents/ (2, 18 B)\n") && review.contains("2 documents not listed"),
        "{review}"
    );
    assert!(!review.contains("a.md"), "{review}");
    fs::write(source.join("agents/run.sh"), "synthetic").unwrap();
    let review = f.ok(&["import", "opencode", "--yes"]);
    assert!(
        review.contains("  agents/ (3, 27 B)\n        9 B    run.sh\n")
            && review.contains("2 documents not listed"),
        "{review}"
    );
    fs::remove_file(source.join("agents/run.sh")).unwrap();
    let review = f.ok(&["--verbose", "import", "opencode", "--yes"]);
    assert!(
        review.contains("  agents/ (2)\n        9 B    a.md\n        9 B    nested/b?c.md\n"),
        "{review}"
    );
    let snapshot = f.env_dir().join("import/opencode");
    assert!(snapshot.join("agents/a.md").is_file());
    assert!(!snapshot.join("auth.json").exists() && !snapshot.join("opencode.json").exists());
    assert_eq!(
        config(&f.env_dir())["opencode_import"],
        serde_json::json!(["AGENTS.md", "agents"])
    );
    f.ok(&["up"]);
    let args = f.read("create-args");
    assert!(args.contains(&format!(
        "type=bind,src={}/agents,dst={}/agents,readonly",
        snapshot.display(),
        source.display()
    )));
    assert!(!args.contains(&format!("src={}", source.display())));
    let pending = f.ok(&["import", "opencode", "--yes"]);
    assert!(
        pending.contains("Restart the dungeon with `dungeon reload`"),
        "{pending}"
    );
    assert!(!f.read("calls").lines().any(|l| l.starts_with("rm ")));
    f.ok(&["import", "opencode", "--remove"]);
    assert!(!snapshot.exists());
}

#[test]
fn lifecycle_updates_status_and_destroy() {
    let f = Fixture::new();
    let fresh = f.ok(&["doctor"]);
    assert!(
        fresh.contains("podman works") && fresh.contains("does not exist yet"),
        "{fresh}"
    );
    assert!(!f.env_dir().exists());
    f.init();
    assert!(f.ok(&["doctor"]).contains("not been started yet"));
    f.ok(&["up"]);
    let calls = f.read("calls").len();
    let healthy = f.ok(&["doctor"]);
    for text in [
        "work/app exists (read/write)",
        "the dungeon runs with your current settings",
        "over SSH (port 42999)",
        "No problems found.",
    ] {
        assert!(healthy.contains(text), "missing {text}: {healthy}");
    }
    let made = &f.read("calls")[calls..];
    assert!(
        !made
            .lines()
            .any(|l| ["create", "start", "stop", "rm", "build"]
                .iter()
                .any(|verb| l.starts_with(verb))),
        "doctor changed something: {made}"
    );
    fs::write(f.fake.join("plugin-failed"), "").unwrap();
    f.ok(&["project", "add", &f.work("lib")]);
    let sick = f.run(&["doctor"]);
    assert_eq!(sick.status.code(), Some(1));
    let sick = String::from_utf8_lossy(&sick.stderr);
    assert!(
        sick.contains("could not load the plugin host.js and keeps trying (25")
            && sick.contains("changes are waiting for a restart")
            && sick.contains("2 problems found."),
        "{sick}"
    );
    fs::remove_file(f.fake.join("plugin-failed")).unwrap();
    f.ok(&["project", "remove", "lib"]);
    f.ok(&["update", "harness", "claude"]);
    assert!(
        f.read("calls")
            .contains("npm install --global --no-fund --no-audit @anthropic-ai/claude-code@latest")
    );
    let short = f.ok(&["status"]);
    assert!(
        short.contains("OpenCode 2.5.1, Claude Code 2.1.0 (not signed in)")
            && short.ends_with("Sign in with `dungeon login claude`.\n"),
        "{short}"
    );
    let status = f.ok(&["status", "-v"]);
    for text in [
        "running",
        "127.0.0.1:42999, key only",
        "claude: 2.1.0 (Claude Code), not signed in; use `dungeon login claude`",
        "codex: not installed; add it with `dungeon update agent codex`",
        "works: `dungeon connect`",
    ] {
        assert!(status.contains(text), "missing {text}: {status}");
    }
    f.ok(&["update", "system"]);
    assert!(f.read("calls").contains("--pull --no-cache"));
    f.ok(&["down"]);
    assert!(f.read("container").starts_with("exited|"));
    assert!(f.err(&["destroy"]).contains("--yes"));
    f.ok(&["destroy", "--yes"]);
    assert!(f.read("container").is_empty() && f.read("volume").is_empty());
    assert!(!f.env_dir().exists());
}

#[test]
fn reload_refreshes_everything_but_yes_never_stops_running_sessions() {
    let f = Fixture::new();
    f.ok(&["--agent", "claude"]);
    f.take_calls();
    let position = |calls: &str, text: &str| {
        calls
            .lines()
            .position(|l| l.contains(text))
            .unwrap_or_else(|| panic!("missing {text}: {calls}"))
    };

    // Build and harness install run before the old guest stops.
    f.ok(&["update", "-y"]);
    let calls = f.take_calls();
    let order = [
        "--pull --no-cache",
        "@anthropic-ai/claude-code@latest",
        "opencode service stop",
        "stop --time",
        "rm dungeon-default",
        "create ",
        "start dungeon-default",
        "image prune --force --filter label=dev.dungeon.env=image",
    ]
    .map(|text| position(&calls, text));
    assert!(order.is_sorted(), "{order:?} {calls}");
    assert!(!calls.contains("volume rm"));
    assert!(f.read("create-args").contains("--restart=unless-stopped"));

    f.ok(&["reload", "--quick"]);
    let calls = f.take_calls();
    assert!(calls.contains("rm dungeon-default"), "{calls}");
    assert!(!calls.contains("npm install") && !calls.lines().any(|l| l.starts_with("build")));

    // With work running, no flag or alias stops the guest without a terminal.
    fs::write(
        f.fake.join("sessions"),
        "active {\"data\":{\"ses_a\":{\"type\":\"running\"}}}\n143 0 pts/0 01:02 claude\n",
    )
    .unwrap();
    let lib = f.work("lib");
    for args in [
        &["reload", "--quick", "-y"][..],
        &["recreate"],
        &["update", "system"],
        &["-y", &lib],
        &["-y", "--safe", &lib],
    ] {
        let refused = f.err(args);
        assert!(
            refused.contains("1 OpenCode agent working")
                && refused.contains("claude (running 01:02)")
                && refused.contains("--yes never stops work"),
            "{args:?}: {refused}"
        );
        let calls = f.take_calls();
        assert!(
            !calls
                .lines()
                .any(|l| l.starts_with("stop") || l.starts_with("rm ")),
            "{args:?}: {calls}"
        );
    }
    assert_eq!(config(&f.env_dir())["projects"], serde_json::json!([]));

    // A running service moves to the new version, unless an agent is working.
    fs::write(f.fake.join("service"), "").unwrap();
    let busy = f.ok(&["update", "harness", "opencode"]);
    assert!(busy.contains("keeps its old version"), "{busy}");
    assert!(!f.take_calls().contains("service restart"));
    fs::remove_file(f.fake.join("sessions")).unwrap();
    f.ok(&["update", "harness", "opencode"]);
    assert!(f.take_calls().contains("service restart"));

    // `-y` applies changed settings when nothing is running.
    f.ok(&["project", "add", &lib]);
    f.ok(&["-y"]);
    assert!(f.take_calls().contains("rm dungeon-default"));
    assert!(f.read("create-args").contains("dst=/workspace/lib"));

    // `update` means this dungeon; the CLI is updated with `update self`.
    f.ok(&["update"]);
    assert!(f.take_calls().contains("npm install"));
    assert!(
        f.err(&["update", "self"])
            .contains("not installed from source here")
    );
}

#[test]
fn doctor_reports_whether_dungeons_return_after_a_reboot() {
    let f = Fixture::new();
    f.init();
    assert!(!f.ok(&["doctor"]).contains("reboot"));
    f.tool("systemctl", "#!/bin/sh\necho disabled\nexit 1\n");
    f.tool("loginctl", "#!/bin/sh\necho yes\n");
    assert!(f.ok(&["doctor"]).contains("`dungeon config boot`"));
    // Only the missing part is offered, and never without a terminal.
    let offer = f.run(&["config", "boot"]);
    let offer = String::from_utf8_lossy(&offer.stderr).into_owned();
    assert!(
        offer.contains("  systemctl --user enable podman-restart.service\n")
            && offer.contains("in a terminal"),
        "{offer}"
    );
    f.tool("systemctl", "#!/bin/sh\necho enabled\n");
    assert!(f.ok(&["doctor"]).contains("start again after a reboot"));
    assert!(f.ok(&["config", "boot"]).contains("already start again"));
    f.tool("loginctl", "#!/bin/sh\necho no\n");
    assert!(f.ok(&["doctor"]).contains("stay stopped after a reboot"));
}

#[test]
fn ssh_commands_use_only_the_private_config() {
    let f = Fixture::new();
    f.init();
    assert!(f.err(&["ssh"]).contains("dungeon up"));
    f.ok(&["up"]);
    f.ok(&["ssh", "--", "uname", "-a"]);
    // Dungeon's own -v/--verbose must not swallow pass-through arguments.
    f.ok(&["ssh", "-vvv", "true"]);
    f.ok(&["run", "claude", "--verbose"]);
    assert!(f.read("calls").contains("dungeon-default claude --verbose"));
    let help = f.ok(&["tunnel", "--help"]);
    assert!(help.contains("dungeon -d work tunnel 3000 --local-port 13000"));
    assert!(help.contains("Other local users"));
    f.ok(&["tunnel", "3000"]);
    let forward = f.run(&["tunnel", "8080", "--local-port", "18080"]);
    assert!(forward.status.success() && forward.stdout.is_empty());
    let message = String::from_utf8_lossy(&forward.stderr);
    assert!(message.contains("Forwarding 127.0.0.1"));
    assert!(message.contains("127.0.0.1:18080") && message.contains("port 8080"));
    assert!(!message.contains("http://"));
    let calls = f.read("ssh-calls");
    let config = f.env_dir().join("ssh_config").display().to_string();
    assert!(calls.contains(&format!("-F {config} dungeon-default uname -a")));
    assert!(calls.contains(&format!("-F {config} dungeon-default -vvv true")));
    assert!(calls.contains("-L 127.0.0.1:3000:localhost:3000"));
    let forward = "-N -o ExitOnForwardFailure=yes -L 127.0.0.1:18080:localhost:8080";
    assert!(calls.contains(&format!("-F {config} dungeon-default {forward}")));
    let printed = f.ok(&["ssh-config"]);
    assert!(printed.contains("Host dungeon-default") && printed.contains("Include"));
}

#[test]
fn added_keys_persist_and_reach_a_running_guest_through_ssh_copy_id() {
    let f = Fixture::new();
    f.init();
    let key = |c: char| {
        format!(
            "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAI{}",
            c.to_string().repeat(43)
        )
    };
    let file = |name: &str, c: char| {
        let path = f.root.join(format!("{name}.pub"));
        fs::write(&path, format!("{} me@{name}\n", key(c))).unwrap();
        path.display().to_string()
    };
    let (laptop, phone, tablet) = (file("laptop", 'A'), file("phone", 'B'), file("tablet", 'C'));
    let rsa = f.root.join("rsa.pub");
    fs::write(&rsa, "ssh-rsa AAAAB3NzaC1yc2E me\n").unwrap();
    assert!(
        f.err(&["key", "--add", &rsa.display().to_string()])
            .contains("Ed25519")
    );
    assert!(f.err(&["key", "--add"]).contains("needs a terminal"));
    assert!(!f.env_dir().join("extra_keys").exists());

    let stopped = f.ok(&["key", "--add", &laptop]);
    assert!(stopped.contains("next `dungeon up`"), "{stopped}");
    assert!(stopped.contains(&format!(
        "{}/laptop (inferred from the .pub name",
        f.root.display()
    )));
    assert!(stopped.contains("available after `dungeon up`") && !stopped.contains("ssh -F"));
    let relative = f.ok(&["key", "--add", "../../laptop.pub"]);
    let absolute = format!("{}/work/app/../../laptop (inferred", f.root.display());
    assert!(relative.contains(&absolute), "{relative}");
    let generated = f.env_dir().join("id_ed25519").display().to_string();
    let out = f.run(&["key", "--add", &laptop]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(
        stdout,
        format!("{generated}\nSHA256:synthetic\n"),
        "script stdout kept"
    );
    f.ok(&["up"]);
    assert!(f.read("stdin").ends_with(&format!("{}\n", key('A'))));

    f.tool("ssh-copy-id", COPY_ID);
    let running = f.ok(&["key", "--add", &phone]);
    let config = f.env_dir().join("ssh_config").display().to_string();
    let calls = f.read("copy-id-calls");
    assert!(calls.starts_with(&format!("-f -i {}/copy-id-", f.env_dir().display())));
    assert!(calls.ends_with(&format!(
        ".pub -t .dungeon/authorized_keys -F {config} -o BatchMode=yes -o ConnectTimeout=5 dungeon-default\n"
    )));
    assert_eq!(
        f.read("copied"),
        format!("{}\n", key('B')),
        "only normalized key material"
    );
    assert!(
        !f.read("stdin").contains(&key('B')),
        "no engine rewrite needed"
    );
    let leftovers = fs::read_dir(f.env_dir()).unwrap().flatten();
    assert!(
        !leftovers
            .into_iter()
            .any(|e| e.file_name().to_string_lossy().starts_with("copy-id-"))
    );
    for expected in [
        "127.0.0.1",
        "42999",
        "SHA256:synthetic",
        "/phone (inferred from the .pub name",
        &format!(
            "ssh -F /dev/null -o IdentitiesOnly=yes -o IdentityAgent=none -o StrictHostKeyChecking=yes \
             -o UserKnownHostsFile={}/known_hosts -p 42999 -i {}/phone dungeon@127.0.0.1",
            f.env_dir().display(),
            f.root.display()
        ),
    ] {
        assert!(running.contains(expected), "{expected}: {running}");
    }

    assert!(f.ok(&["key", "--add", &phone]).contains("already allowed"));
    assert_eq!(
        f.read("copy-id-calls").lines().count(),
        1,
        "no duplicate copy"
    );

    f.tool("ssh-copy-id", OLD_COPY_ID);
    f.ok(&["key", "--add", &tablet]);
    assert_eq!(
        f.read("copy-id-calls").lines().count(),
        1,
        "incompatible ssh-copy-id unused"
    );
    assert!(
        f.read("stdin").contains(&key('C')),
        "engine install fallback"
    );
    f.tool("ssh-copy-id", COPY_ID);
    fs::write(f.fake.join("grep-broken"), "").unwrap();
    let desk = file("desk", 'D');
    f.ok(&["key", "--add", &desk]);
    assert_eq!(
        f.read("copy-id-calls").lines().count(),
        1,
        "a failed presence check never copies"
    );
    assert!(
        f.read("stdin").contains(&key('D')),
        "engine install after a check error"
    );
    let extra = fs::read_to_string(f.env_dir().join("extra_keys")).unwrap();
    let all: String = "ABCD".chars().map(|c| format!("{}\n", key(c))).collect();
    assert_eq!(extra, all);

    f.ok(&["key", "--clear-extra"]);
    assert_eq!(f.read("stdin"), "ssh-ed25519 AAAAsynthetic dungeon\n");
}

#[test]
fn connect_routes_to_existing_handlers_and_starts_only_initialized_guests() {
    let f = Fixture::new();
    f.init();
    let help = f.ok(&["connect", "--help"]);
    let another = help.find("Another computer: print one command").unwrap();
    let session = help.find("Session: OpenCode TUI").unwrap();
    assert!(another < session, "computers are listed first: {help}");
    let menu = f.err(&["connect"]);
    assert!(
        menu.contains("`dungeon connect remote|local|ssh|attach|opencode|vscode|info|key`"),
        "{menu}"
    );
    assert!(
        f.read("container").is_empty(),
        "no destination, no lifecycle change"
    );
    for args in [
        &["-d", "ghost", "connect"][..],
        &["-d", "ghost", "connect", "info"],
    ] {
        let missing = f.err(args);
        assert!(
            missing.contains("does not exist; run `dungeon -d ghost connect` on a terminal"),
            "{missing}"
        );
    }
    assert!(!f.home.join(".config/dungeon/envs/ghost").exists());

    let info = f.ok(&["connect", "info"]);
    assert!(
        f.read("container").starts_with("running|"),
        "initialized guest started"
    );
    let create = f.read("create-args");
    assert_eq!(create.lines().filter(|l| l.starts_with("type=")).count(), 2);
    assert!(!f.read("calls").contains("login"), "no implicit sign-in");
    let config = f.env_dir().join("ssh_config").display().to_string();
    for expected in [
        "42999",
        &format!("{}/id_ed25519", f.env_dir().display()),
        "SHA256:synthetic",
        "`dungeon connect ssh`",
        "Include ",
        &format!("ssh -F {config} dungeon-default"),
        "`dungeon connect key`",
    ] {
        assert!(info.contains(expected), "{expected}: {info}");
    }

    f.ok(&["down"]);
    f.ok(&["connect", "ssh", "uname", "-a"]);
    assert!(
        f.read("container").starts_with("running|"),
        "stopped guest restarted"
    );
    assert!(
        f.read("ssh-calls")
            .contains(&format!("-F {config} dungeon-default uname -a"))
    );

    let missing = f.run(&["connect", "vscode"]);
    let missing = String::from_utf8_lossy(&missing.stderr);
    assert!(
        missing.contains("not on PATH") && missing.contains("Remote.SSH: Config File"),
        "{missing}"
    );
    assert!(f.read("code-calls").is_empty());
    f.tool(
        "code",
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$FAKE/code-calls\"\n",
    );
    f.ok(&["connect", "vscode", "/workspace/app"]);
    assert_eq!(
        f.read("code-calls"),
        "--remote ssh-remote+dungeon-default /workspace/app\n"
    );

    let key = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGQ9bVbVf3H8a0gq1n1k2P3d9jvX0bJkYw9fX7bH5S2c";
    let laptop = f.root.join("laptop.pub");
    fs::write(&laptop, format!("{key} me\n")).unwrap();
    let own = f.ok(&["connect", "key", &laptop.display().to_string()]);
    assert!(own.contains("inferred from the .pub name"), "{own}");
    let extra = fs::read_to_string(f.env_dir().join("extra_keys")).unwrap();
    assert_eq!(extra, format!("{key}\n"));
    assert!(f.err(&["connect", "key"]).contains("needs a terminal"));

    let g = Fixture::new();
    let setup = g.ok(&["-d", "work", "init", "--ssh-port", "42996"]);
    assert!(setup.contains("`dungeon -d work up`"), "{setup}");
    let over_ssh = [
        ("USER", "synthetic"),
        ("SSH_CONNECTION", "192.0.2.1 50000 192.0.2.2 22"),
    ];
    let connect = ["-d", "work", "connect", "remote"];
    let targets = || {
        let out = g.run_in(&connect, "work/app", &over_ssh);
        assert!(out.status.success());
        let script = String::from_utf8(out.stdout).unwrap();
        // Only the pasteable command is on stdout.
        assert!(script.starts_with("sh -c '\n") && script.ends_with("\n'\n"));
        assert!(script.contains("  Port 42996\n"), "{script}");
        assert!(script.contains("dungeon-work ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGQ9"));
        assert!(script.contains(" -d work key --add -\""), "{script}");
        let line = script.lines().find(|l| l.starts_with("for target in "));
        line.unwrap().to_string()
    };
    let address_only = "for target in synthetic@192.0.2.2; do";
    assert_eq!(targets(), address_only, "no DNS name");
    // The DNS name comes first, but only when it resolves back here.
    let getent = |name: &str, back: &str| {
        let body = format!(
            "#!/bin/sh\ncase \"$*\" in\n  '-s dns hosts 192.0.2.2') echo '192.0.2.2 {name}' ;;\n  \
             '-s dns ahosts '*) echo '{back} STREAM' ;;\nesac\n"
        );
        g.tool("getent", &body);
    };
    getent("host.example.test", "192.0.2.2");
    assert_eq!(
        targets(),
        "for target in synthetic@host.example.test synthetic@192.0.2.2; do"
    );
    getent("host.example.test", "192.0.2.9");
    assert_eq!(targets(), address_only, "resolves elsewhere");
    getent("$(id).example.test", "192.0.2.2");
    assert_eq!(targets(), address_only, "not a host name");
    let unnamed = g.run_in(&connect, "work/app", &over_ssh[1..]);
    assert!(!unnamed.status.success() && unnamed.stdout.is_empty());

    // The printed command authorizes the other computer's key over stdin.
    let mut add = Command::new(env!("CARGO_BIN_EXE_dungeon"))
        .args(["-d", "work", "key", "--add", "-"])
        .env_clear()
        .env("HOME", &g.home)
        .env("FAKE", &g.fake)
        .env("PATH", &g.tools)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let line = format!("{key} me\n");
    std::io::Write::write_all(&mut add.stdin.take().unwrap(), line.as_bytes()).unwrap();
    assert!(add.wait().unwrap().success());
    let extra = g.home.join(".config/dungeon/envs/work/extra_keys");
    assert_eq!(fs::read_to_string(extra).unwrap(), format!("{key}\n"));

    // On this computer the same name comes from Dungeon's own SSH config.
    let local = g.run(&["-d", "work", "connect", "local"]);
    let local = String::from_utf8(local.stdout).unwrap();
    let shared = g.home.join(".config/dungeon/ssh_config");
    assert!(
        local.contains(&format!("line=\"Include {}\"\n", shared.display())),
        "{local}"
    );
    assert!(local.contains("$(ssh -n dungeon-work whoami)"), "{local}");

    let named = g.run(&["-d", "work", "connect", "opencode"]);
    assert!(named.status.success());
    let work = g.home.join(".config/dungeon/envs/work/ssh_config");
    assert_eq!(
        String::from_utf8_lossy(&named.stdout),
        format!("ssh -F {} dungeon-work\n", work.display()),
        "only the pasteable command on stdout"
    );
    let hints = String::from_utf8_lossy(&named.stderr);
    for expected in [
        "\"Host or SSH command\"",
        "Server name (optional): dungeon-work",
        "Dungeon's key",
        "`dungeon connect info`",
    ] {
        assert!(hints.contains(expected), "{expected}: {hints}");
    }
}

#[test]
fn projects_under_the_home_keep_their_path_in_a_home_with_the_same_path() {
    let f = Fixture::new();
    let app = f.home.join("src/my app");
    fs::create_dir_all(app.join("sub")).unwrap();
    let app = app.display().to_string();
    f.ok(&["init", "--project", &app, "--ssh-port", "42999"]);
    f.ok(&["up"]);
    let args = f.read("create-args");
    assert!(
        args.contains(&format!("type=bind,src={app},dst={app}\n")),
        "{args}"
    );
    let calls = f.read("calls");
    assert!(
        calls.contains(&format!("DUNGEON_HOME={}", f.home.display())),
        "{calls}"
    );
    // The mount point is made as the guest user, before the container exists.
    let prepared = calls.find(&format!(
        "exit 9; }}\n  printf '%s\\n' \"$dir\" >> \"$made\"\ndone sh {app}"
    ));
    assert!(
        prepared.unwrap() < calls.find("\ncreate ").unwrap(),
        "{calls}"
    );
    assert!(
        calls.contains(&format!("{app} /workspace/my-app")),
        "{calls}"
    );
    f.run_in(&["exec", "pwd"], "home/src/my app/sub", &[]);
    assert!(f.read("calls").contains(&format!("--workdir {app}/sub")));

    // A guest file in the way leaves the running guest alone.
    fs::write(f.fake.join("home-blocked"), "").unwrap();
    let blocked = f.err(&["reload", "--quick"]);
    assert!(blocked.contains("has its own file or link"), "{blocked}");
    assert!(f.read("container").starts_with("running|"));
}

#[test]
fn a_custom_image_for_another_home_is_refused_before_anything_is_replaced() {
    let f = Fixture::new();
    f.ok(&["init", "--image", "localhost/mine:1", "--ssh-port", "42999"]);
    f.ok(&["up"]);
    fs::write(f.fake.join("image-home"), "").unwrap();
    let refused = f.err(&["reload", "--quick"]);
    assert!(refused.contains("--build-arg DUNGEON_HOME="), "{refused}");
    assert!(f.read("container").starts_with("running|"));
}

#[test]
fn sharing_opencode_settings_replaces_the_import_and_hides_the_service_file() {
    let f = Fixture::new();
    let config = f.home.join(".config/opencode");
    for dir in ["agents", "plugins"] {
        fs::create_dir_all(config.join(dir)).unwrap();
    }
    fs::write(config.join("agents/a.md"), "a").unwrap();
    let missing = f.home.join("gone/x.mjs").display().to_string();
    fs::write(
        config.join("plugins/broken.js"),
        format!("import \"{missing}\";"),
    )
    .unwrap();
    let config = config.display().to_string();
    f.ok(&["init", "--ssh-port", "42999"]);
    f.ok(&["import", "opencode", "--yes"]);
    let added = f.ok(&["project", "add", &config]);
    for expected in [
        "could change what they run",
        "API keys",
        &format!("plugins/broken.js imports {missing}"),
    ] {
        assert!(added.contains(expected), "{expected}: {added}");
    }
    f.ok(&["up"]);
    let args = f.read("create-args");
    assert!(
        args.contains(&format!("type=bind,src={config},dst={config}\n")),
        "{args}"
    );
    assert!(!args.contains("opencode/agents"), "{args}");
    // No host service file: mounting over it would create one.
    assert!(!args.contains("service.json"), "{args}");
    assert!(f.ok(&["status"]).contains("used by your own programs"));
    assert!(f.err(&["import", "opencode"]).contains("nothing to import"));

    fs::write(format!("{config}/service.json"), "{}").unwrap();
    f.ok(&["reload", "--quick"]);
    let private = f.env_dir().join("opencode-service.json");
    assert!(f.read("create-args").contains(&format!(
        "type=bind,src={},dst={config}/service.json\n",
        private.display()
    )));
    assert_eq!(
        fs::metadata(&private).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(fs::read(format!("{config}/service.json")).unwrap(), b"{}");
}

#[test]
fn linked_dotfiles_do_not_expose_logins_or_the_service_file() {
    let f = Fixture::new();
    f.ok(&["init"]);
    let dotfiles = f.home.join("dotfiles");
    fs::create_dir_all(dotfiles.join("opencode")).unwrap();
    fs::create_dir_all(dotfiles.join("ssh")).unwrap();
    fs::create_dir(f.home.join(".config")).unwrap_or_default();
    fs::write(dotfiles.join("opencode/service.json"), "{}").unwrap();
    let link = |to: &str, from: &str| {
        std::os::unix::fs::symlink(dotfiles.join(to), f.home.join(from)).unwrap();
    };
    link("opencode", ".config/opencode");
    let all = dotfiles.to_str().unwrap();
    f.ok(&["project", "add", all]);
    f.ok(&["up"]);
    let args = f.read("create-args");
    assert!(
        args.contains(&format!(",dst={all}/opencode/service.json\n")),
        "{args}"
    );
    f.ok(&["project", "remove", all]);
    link("ssh", ".ssh");
    assert!(f.err(&["project", "add", all]).contains("cannot be shared"));
    link("claude", ".claude");
    fs::create_dir(dotfiles.join("claude")).unwrap();
    let claude = format!("{all}/claude");
    assert!(
        f.err(&["project", "add", &claude])
            .contains("cannot be shared")
    );
}

#[test]
fn failures_leave_no_half_made_copy_stopped_work_or_silent_service() {
    let f = Fixture::new();
    f.ok(&["--agent", "opencode"]);
    fs::write(f.env_dir().join("baselines"), "in the way").unwrap();
    f.err(&["project", "add", &f.work("lib"), "--safe"]);
    assert_eq!(config(&f.env_dir())["projects"], serde_json::json!([]));
    assert!(!f.env_dir().join("copies/lib").exists());

    f.err(&["--safe", "--yes", &f.work("lib")]);
    assert!(!f.env_dir().join("copies/lib").exists());
    fs::remove_file(f.env_dir().join("baselines")).unwrap();

    // Work that starts during the install is not stopped unasked.
    fs::write(f.fake.join("work-starts"), "").unwrap();
    f.take_calls();
    assert!(f.err(&["update"]).contains("--yes never stops work"));
    assert!(!f.take_calls().contains("rm dungeon-default"));
    fs::remove_file(f.fake.join("work-starts")).unwrap();
    fs::remove_file(f.fake.join("sessions")).unwrap();

    fs::write(f.fake.join("service"), "").unwrap();
    assert!(!f.ok(&["reload"]).contains("did not start again"));
    fs::write(f.fake.join("service-failed"), "").unwrap();
    assert!(f.ok(&["reload"]).contains("did not start again"));
}

#[test]
fn directories_with_logins_or_program_data_are_refused() {
    let f = Fixture::new();
    f.ok(&["init", "--ssh-port", "42999"]);
    for dir in [
        ".config",
        ".config/gh",
        ".claude",
        ".local",
        ".local/share",
        ".local/share/opencode/log",
        ".ssh/x",
    ] {
        let path = f.home.join(dir);
        fs::create_dir_all(&path).unwrap();
        let refused = f.err(&["project", "add", path.to_str().unwrap()]);
        assert!(refused.contains("cannot be shared"), "{dir}: {refused}");
    }
    for dir in [".claude/skills", ".local/share/tool"] {
        let path = f.home.join(dir);
        fs::create_dir_all(&path).unwrap();
        f.ok(&["project", "add", path.to_str().unwrap()]);
    }
}

#[test]
fn share_and_unshare_apply_at_once_unless_work_is_running() {
    let f = Fixture::new();
    f.ok(&["--agent", "claude"]);
    let (app, lib) = (f.work("app"), f.work("lib"));
    assert!(f.err(&["share", &lib]).contains("--yes"));
    assert_eq!(config(&f.env_dir())["projects"], serde_json::json!([]));
    f.take_calls();

    let shared = f.ok(&["share", &lib, "--read-only", "--yes"]);
    assert!(shared.contains("(read-only)"), "{shared}");
    assert!(f.take_calls().contains("rm dungeon-default"));
    assert!(
        f.read("create-args")
            .contains("dst=/workspace/lib,readonly")
    );

    // Naming it again changes the access; nothing happens when it is the same.
    f.ok(&["share", &lib, "-y"]);
    assert!(!f.read("create-args").contains("readonly"));
    f.take_calls();
    assert!(f.ok(&["share", &lib]).contains("already shared"));
    assert!(!f.take_calls().contains("rm dungeon-default"));

    // Running work is never stopped without a terminal; the change is kept.
    fs::write(f.fake.join("sessions"), "143 0 pts/0 01:02 claude\n").unwrap();
    let later = f.ok(&["share", &app, "-y"]);
    assert!(
        later.contains("Restart it with `dungeon reload`"),
        "{later}"
    );
    assert!(!f.take_calls().contains("rm dungeon-default"));
    fs::remove_file(f.fake.join("sessions")).unwrap();
    assert!(later.contains("Not in effect yet") && !later.contains("Shared "));
    let again = f.ok(&["share", &app, "-y"]);
    assert!(again.contains("does not have all saved changes"), "{again}");

    fs::create_dir(f.root.join("work/lib/sub")).unwrap();
    let part = f.err(&["unshare", &format!("{lib}/sub")]);
    assert!(part.contains("shared as a whole"), "{part}");
    f.ok(&["unshare", &lib]);
    let args = f.read("create-args");
    assert!(args.contains("dst=/workspace/app") && !args.contains("dst=/workspace/lib"));
    assert!(Path::new(&lib).is_dir());
}

#[test]
fn help_is_short_and_lists_everything_only_on_request() {
    let f = Fixture::new();
    let short = f.ok(&["--help"]);
    assert_eq!(short, f.ok(&["help"]));
    assert!(short.contains("unshare PATH") && !short.contains("ssh-config"));
    assert!(short.lines().count() < 30, "{short}");
    let all = f.ok(&["help", "--all"]);
    assert!(
        all.contains("ssh-config") && all.contains("doctor"),
        "{all}"
    );
    assert!(!all.contains("recreate"), "{all}");
    assert!(
        f.ok(&["help", "update", "agent"])
            .contains("only the agents")
    );
    assert!(f.err(&["help", "nope"]).contains("no command"));
}

#[test]
fn config_shows_and_changes_the_default_agent_and_reads_older_files() {
    let f = Fixture::new();
    assert!(f.ok(&["config"]).contains("not chosen yet"));
    fs::create_dir_all(f.defaults().parent().unwrap()).unwrap();
    fs::write(
        f.defaults(),
        r#"{"harness":"opencode","start_at_boot":false}"#,
    )
    .unwrap();
    f.ok(&["config", "agent", "claude"]);
    assert!(f.ok(&["config"]).contains("Claude Code"));
    let saved = fs::read_to_string(f.defaults()).unwrap();
    assert!(!saved.contains("start_at_boot"), "{saved}");
}

#[test]
fn version_names_the_release_and_the_commit_it_was_built_from() {
    let version = Fixture::new().ok(&["--version"]);
    let rest = version
        .strip_prefix(concat!("dungeon ", env!("CARGO_PKG_VERSION")))
        .unwrap()
        .trim_end();
    // An archive without Git has no commit to name.
    assert!(
        rest.is_empty() || (rest.starts_with(" (") && rest.ends_with(')')),
        "{version}"
    );
}

#[test]
fn status_handles_a_missing_dungeon_and_names_those_needing_a_reload() {
    let f = Fixture::new();
    let missing = f.ok(&["status"]);
    assert!(
        missing.contains("does not exist yet") && !f.env_dir().exists(),
        "{missing}"
    );
    f.init();
    f.ok(&["up"]);
    assert_eq!(f.ok(&["status", "--outdated"]), "");
    f.ok(&["project", "add", &f.work("lib")]);
    assert_eq!(
        f.ok(&["status", "--outdated"]),
        "Dungeon \"default\" needs a restart to use this version: `dungeon -d default reload`\n"
    );
}

#[test]
fn completion_offers_commands_dungeons_and_shared_folders() {
    let f = Fixture::new();
    f.ok(&["-d", "work", "init", "--project", &f.work("lib")]);
    assert!(f.ok(&["completion", "bash"]).contains("dungeon"));
    let complete = |words: &[&str]| {
        let index = (words.len() - 1).to_string();
        let mut args = vec!["--"];
        args.extend(words);
        let vars = [
            ("_DUNGEON_COMPLETE", "bash"),
            ("_CLAP_COMPLETE_INDEX", &index),
        ];
        let out = f.run_in(&args, "work/app", &vars);
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    assert!(complete(&["dungeon", "unsh"]).contains("unshare"));
    assert!(complete(&["dungeon", "-d", "w"]).contains("work"));
    assert!(complete(&["dungeon", "unshare", ""]).contains(&f.work("lib")));
    f.ok(&["-d", "other", "init"]);
    assert!(!complete(&["dungeon", "unshare", ""]).contains(&f.work("lib")));
    let named = complete(&["dungeon", "-d", "work", "unshare", ""]);
    assert!(named.contains(&f.work("lib")), "{named}");
}

#[test]
fn incomplete_and_mistyped_commands_explain_themselves() {
    let f = Fixture::new();
    f.init();
    for args in [
        &["share"][..],
        &["-d", "default", "unshare"],
        &["login"],
        &["exec"],
        &["run"],
        &["tunnel"],
        &["import"],
        &["completion"],
        &["config", "agent"],
        &["config", "default"],
        &["project", "add"],
    ] {
        let out = f.run(args);
        let text = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{args:?}");
        assert!(
            text.contains("Usage: dungeon ") && text.contains("Arguments:"),
            "{args:?}: {text}"
        );
        assert!(!text.contains("error:"), "{args:?}: {text}");
    }
    // Commands that need nothing still act.
    assert!(f.ok(&["status"]).starts_with("default: "));
    for (typed, meant) in [
        ("shar", "share"),
        ("statsu", "status"),
        ("updaet", "update"),
    ] {
        let error = f.err(&[typed]);
        assert!(
            error.contains(&format!("Did you mean `dungeon {meant}`?")),
            "{error}"
        );
    }
    assert!(f.err(&["xyzzy"]).contains("See `dungeon help`"));
}

#[test]
fn output_nobody_reads_is_not_a_crash() {
    let f = Fixture::new();
    f.init();
    for args in [&["status"][..], &["help"], &["doctor"]] {
        let closed = || std::io::pipe().unwrap().1;
        let mut command = Command::new(env!("CARGO_BIN_EXE_dungeon"));
        command
            .args(args)
            .env("HOME", &f.home)
            .env("PATH", &f.tools)
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("DUNGEON_ENV")
            .stdin(std::process::Stdio::null());
        let status = command.stdout(closed()).stderr(closed()).status().unwrap();
        assert_eq!(status.code(), Some(0), "{args:?}");
    }
}

#[test]
fn completion_install_sets_up_each_shell_once_and_keeps_existing_files() {
    let f = Fixture::new();
    let run = |shell: &str, args: &[&str]| {
        let mut all = vec!["completion", "install"];
        all.extend(args);
        let out = f.run_in(&all, "work/app", &[("SHELL", shell)]);
        let text = String::from_utf8_lossy(&out.stderr).into_owned();
        (out.status.success(), text)
    };
    // The user's own startup file, here kept elsewhere, only grows.
    let real = f.home.join("dotfiles-zshrc");
    fs::write(&real, "alias x=y").unwrap();
    let rc = f.home.join(".zshrc");
    std::os::unix::fs::symlink(&real, &rc).unwrap();
    let (ok, text) = run("/usr/bin/zsh", &[]);
    assert!(!ok && text.contains("--yes"), "{text}");
    assert_eq!(fs::read_to_string(&real).unwrap(), "alias x=y");
    for expected in ["Set up tab completion for zsh", "already set up"] {
        let (ok, text) = run("/usr/bin/zsh", &["--yes"]);
        assert!(ok && text.contains(expected), "{text}");
    }
    let written = fs::read_to_string(&real).unwrap();
    assert!(written.starts_with("alias x=y\n\n# Tab"), "{written}");
    assert_eq!(written.matches("dungeon completion zsh").count(), 1);
    assert!(rc.is_symlink());

    for (shell, file) in [
        ("bash", ".local/share/bash-completion/completions/dungeon"),
        ("fish", ".config/fish/completions/dungeon.fish"),
    ] {
        let file = f.home.join(file);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, "mine").unwrap();
        let (ok, text) = run(shell, &["-y"]);
        assert!(!ok && text.contains("not from Dungeon"), "{text}");
        assert_eq!(fs::read_to_string(&file).unwrap(), "mine");
        fs::remove_file(&file).unwrap();
        assert!(run(shell, &["-y"]).0);
        assert!(
            fs::read_to_string(&file)
                .unwrap()
                .contains(&format!("dungeon completion {shell}"))
        );
    }
    assert!(!run("/bin/tcsh", &["-y"]).0);
}
