//! CLI behavior against a synthetic engine. These tests establish argument and
//! state handling only; they do not establish live container behavior.
#![cfg(target_os = "linux")]

mod support;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use support::*;

fn config(path: &Path) -> serde_json::Value {
    serde_json::from_slice(&fs::read(path.join("config.json")).unwrap()).unwrap()
}

impl Fixture {
    fn defaults(&self) -> PathBuf {
        self.home.join(".config/dungeon/defaults.json")
    }

    fn settings(&self) -> PathBuf {
        self.home.join(".config/dungeon/config.toml")
    }

    /// Replace the user's settings file.
    fn set(&self, text: &str) {
        fs::create_dir_all(self.settings().parent().unwrap()).unwrap();
        fs::write(self.settings(), text).unwrap();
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
    assert!(!f.env_dir().exists() && !f.settings().exists());

    f.ok(&["--agent", "claude"]);
    let settings = fs::read_to_string(f.settings()).unwrap();
    assert!(settings.contains("\nagent = \"claude\"\n"), "{settings}");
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

    // Two others have the folder, so Dungeon names them and does not choose.
    f.ok(&["-d", "work", "init", "--project", &f.work("app")]);
    f.ok(&["-d", "more", "init", "--project", &f.work("app")]);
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
    // The desktop app runs what was typed like this.
    f.ok(&["exec", "--", "bash", "-lc", "--", "-x | y"]);
    let calls = f.take_calls();
    assert!(calls.contains("sh -c shell=$(getent passwd"), "{calls}");
    assert!(calls.contains("dungeon-default ls -d x"), "{calls}");
    assert!(
        calls.contains("dungeon-default bash -lc -- -x | y"),
        "{calls}"
    );
    assert!(
        f.err(&["--agent", "codex", "status"])
            .contains("leave them out")
    );

    // Naming the path once records the directory's dungeon in config.toml.
    let f = Fixture::new();
    let app = f.work("app");
    let named = f.ok(&["-d", "work", "--agent", "claude", "--yes", &app]);
    assert!(named.contains("now opens dungeon \"work\""), "{named}");
    let settings = fs::read_to_string(f.settings()).unwrap();
    let line = format!("\n[folder]\n\"{app}\".dungeon = \"work\"\n");
    assert!(settings.contains(&line), "{settings}");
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
    let settings = fs::read_to_string(f.settings()).unwrap();
    assert!(!settings.contains("work/lib"), "{settings}");
    // DUNGEON_ENV still wins. Elsewhere the only dungeon is used; with a second
    // one, plain commands mean `default` until another is chosen.
    let status = |cwd: &str, vars: &[(&str, &str)]| {
        let out = f.run_in(&["status"], cwd, vars);
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    assert!(!status("work/app", &[("DUNGEON_ENV", "default")]).starts_with("work: "));
    assert!(status("work/lib", &[]).starts_with("work: "));
    f.ok(&["-d", "other", "init"]);
    assert!(status("work/lib", &[]).starts_with("work: "));
    assert!(!status("work", &[]).starts_with("work: "));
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
    let settings = fs::read_to_string(f.settings()).unwrap();
    assert!(
        !settings
            .lines()
            .any(|l| !l.starts_with('#') && l.contains("work\"")),
        "{settings}"
    );
    assert!(status("work/app", &[]).starts_with("other: "));
}

#[test]
fn commands_use_the_only_dungeon_that_shares_the_folder() {
    let f = Fixture::new();
    fs::create_dir_all(f.work("app/src")).unwrap();
    f.ok(&["-d", "usual", "init", "--project", &f.work("lib")]);
    f.ok(&["config", "default", "usual"]);
    f.ok(&["-d", "work", "init", "--project", &f.work("app")]);
    let used = |cwd: &str, vars: &[(&str, &str)]| {
        let out = f.run_in(&["status"], cwd, vars);
        let out = String::from_utf8_lossy(&out.stdout).into_owned();
        out.split(':').next().unwrap().to_owned()
    };
    assert_eq!(used("work/app", &[]), "work");
    assert_eq!(used("work/app/src", &[]), "work");
    assert_eq!(used("work/lib", &[]), "usual");
    assert_eq!(used("work", &[]), "usual");
    assert_eq!(used("work/app", &[("DUNGEON_ENV", "usual")]), "usual");
    assert!(f.ok(&["-d", "usual", "status"]).starts_with("usual: "));

    // What config.toml says about the folder wins over who shares it.
    let before = fs::read_to_string(f.settings()).unwrap();
    let app = f.work("app");
    fs::write(
        f.settings(),
        before.replace(
            "\n[folder]\n",
            &format!("\n[folder]\n\"{app}\".dungeon = \"usual\"\n"),
        ),
    )
    .unwrap();
    assert_eq!(used("work/app", &[]), "usual");
    fs::write(f.settings(), before).unwrap();

    // With several that have it, the default stays.
    f.ok(&["-d", "other", "init", "--project", &app]);
    assert_eq!(used("work/app", &[]), "usual");
    f.ok(&["config", "default", "other"]);
    assert_eq!(used("work/app", &[]), "other");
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
    g.ok(&["-e", "work", "share", &g.work("app"), "--read-only", "-y"]);
    g.take_calls();
    g.ok(&["-d", "work", &g.work("app"), "--agent", "claude"]);
    let calls = g.take_calls();
    assert!(
        opened(&calls, "/workspace/app", "dungeon-work", "claude"),
        "{calls}"
    );
    let settings = fs::read_to_string(g.settings()).unwrap();
    assert!(settings.contains("\nagent = \"codex\"\n"), "{settings}");
}

#[test]
fn defaults_pick_image_and_harnesses_and_named_update_refreshes_them() {
    let f = Fixture::new();
    let lib = f.work("lib");
    let write = |image: &str| {
        f.set(&format!(
            "image = {image:?}\nagents = [\"codex\"]\n[folder.{lib:?}]\nagent = \"claude\"\n"
        ));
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
fn opencode_config_modes_are_persisted_and_applied_with_one_recreate() {
    let f = Fixture::new();
    f.init();
    let source = f.home.join(".config/opencode");
    fs::create_dir_all(&source).unwrap();
    fs::write(source.join("AGENTS.md"), "synthetic").unwrap();
    f.ok(&["import", "opencode", "--yes"]);
    assert_eq!(config(&f.env_dir())["opencode_config"], "follow");
    f.ok(&["up"]);
    f.take_calls();

    // Declined (non-interactive) copy changes nothing.
    assert!(
        !f.run(&["--agent", "claude", "--config", "copy"])
            .status
            .success()
    );
    assert_eq!(config(&f.env_dir())["opencode_config"], "follow");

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

    // A restart is only needed for a copy that the dungeon has.
    f.ok(&["import", "opencode", "--yes"]);
    let waits = f.ok(&["import", "opencode", "--remove"]);
    assert!(!waits.contains("Not in effect yet"), "{waits}");
    f.ok(&["import", "opencode", "--yes"]);
    f.ok(&["reload", "--yes"]);
    let mounted = f.ok(&["import", "opencode", "--remove"]);
    assert!(mounted.contains("Not in effect yet"), "{mounted}");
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
        lines.contains(
            &format!(
                "type=bind,src={},dst=/workspace/app,nosuid,nodev",
                f.work("app")
            )
            .as_str()
        )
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
    assert!(
        fs::read_to_string(f.settings())
            .unwrap()
            .contains("\ndefault.limits.pids_limit = 8192")
    );
    f.ok(&["up"]);
    assert!(
        f.read("create-args")
            .lines()
            .any(|l| l == "--pids-limit=8192")
    );
}

#[test]
fn nested_containers_are_refused_only_when_asked_and_only_if_it_works() {
    let profile = r#"{"defaultAction":"SCMP_ACT_ERRNO","syscalls":[
        {"names":["clone","read"],"action":"SCMP_ACT_ALLOW"}]}"#;
    let plain = Fixture::new();
    plain.init();
    plain.ok(&["up"]);
    assert!(!plain.read("create-args").contains("seccomp="));
    assert!(!plain.ok(&["status"]).contains("Limits"));

    let f = Fixture::new();
    f.ok(&["init", "--ssh-port", "42999", "--no-nested-containers"]);
    // Without a usable profile there is no container, rather than a wider one.
    assert!(f.err(&["up"]).contains("seccomp profile"));
    assert!(f.read("create-args").is_empty());

    fs::write(f.fake.join("seccomp"), profile).unwrap();
    f.ok(&["up"]);
    let file = f.env_dir().join("seccomp.json");
    let wanted = format!("seccomp={}", file.display());
    assert!(f.read("create-args").lines().any(|l| l == wanted));
    assert!(fs::read_to_string(&file).unwrap().contains("clone3"));
    let status = f.ok(&["status"]);
    assert!(
        status.contains("Limits") && !status.contains("not in effect"),
        "{status}"
    );

    // An engine that ignores the profile: say so, and do not leave it running.
    f.ok(&["stop"]);
    fs::write(f.fake.join("nesting-works"), "").unwrap();
    assert!(f.err(&["up"]).contains("could not confirm"));
    assert!(f.read("container").starts_with("exited|"));
    fs::remove_file(f.fake.join("nesting-works")).unwrap();
    f.ok(&["up"]);

    // A profile that became unusable must not cost the running dungeon.
    fs::write(f.fake.join("seccomp"), "{}").unwrap();
    assert!(f.err(&["reload", "-y"]).contains("seccomp profile"));
    assert!(f.read("container").starts_with("running|"));

    let docker = Fixture::new();
    docker.ok(&[
        "init",
        "--engine",
        "docker",
        "--ssh-port",
        "42999",
        "--no-nested-containers",
    ]);
    docker.ok(&["up"]);
    assert!(
        docker
            .read("create-args")
            .lines()
            .any(|l| l == "seccomp=builtin")
    );
}

#[test]
fn network_limits_become_the_routes_of_the_dungeons_own_network() {
    let f = Fixture::new();
    f.init();
    f.ok(&["up"]);
    assert!(!f.read("create-args").contains("--network"));
    assert!(!f.read("calls").contains("network create"));
    let shown = f.ok(&["network"]);
    assert!(
        shown.contains("localhost      on")
            && shown.contains("the internet, your local network and this computer"),
        "{shown}"
    );

    let said = f.ok(&["network", "--localhost", "off", "--local-network", "false"]);
    let reach = "can reach the internet, but not your local network or this computer";
    assert!(said.contains(reach) && said.contains("Restarted"), "{said}");
    let args = f.read("network-args");
    let lines: Vec<&str> = args.lines().collect();
    for expected in [
        "--label",
        "dev.dungeon.env=default",
        "--opt=no_default_route=1",
        "--opt=isolate=strict",
        "--route=8.0.0.0/7,10.89.9.1",
    ] {
        assert!(lines.contains(&expected), "{expected}: {args}");
    }
    assert!(!args.contains("--route=192.168.") && !args.contains("--disable-dns"));
    let first = f.networks();
    let wanted = format!("--network={}", first[0]);
    assert!(f.read("create-args").lines().any(|l| l == wanted));
    assert!(f.ok(&["status"]).contains("Network  the internet, but not"));

    // The same again changes nothing; other rules get another network.
    fs::write(f.fake.join("calls"), "").unwrap();
    assert!(
        f.ok(&["network", "--localhost", "off"])
            .contains("already reach")
    );
    assert!(!f.read("calls").contains("network create"));
    // Without the internet, names are not looked up through this computer either.
    f.while_busy(&["network", "--internet", "off", "--allow", "192.168.7.7"]);
    let status = f.ok(&["status"]);
    assert!(
        status.contains("After a restart:\n  It can reach nothing; always 192.168.7.7"),
        "{status}"
    );
    f.ok(&["reload", "-y"]);
    let now = f.networks();
    assert!(
        now.len() == 1 && now != first,
        "the old one is removed: {now:?}"
    );
}

#[test]
fn network_limits_that_do_not_hold_stop_the_dungeon() {
    let f = Fixture::new();
    f.ok(&["init", "--ssh-port", "42999"]);
    f.ok(&["network", "--internet", "off", "--local-network", "off"]);
    f.ok(&["up"]);
    assert!(f.read("network-args").contains("--disable-dns"));
    assert!(f.read("network-args").contains("--route=169.254.1.2/32,"));

    f.ok(&["stop"]);
    fs::write(f.fake.join("network-ignored"), "").unwrap();
    assert!(f.err(&["up"]).contains("could not confirm its network"));
    assert!(f.read("container").starts_with("exited|"));
    fs::remove_file(f.fake.join("network-ignored")).unwrap();

    // Neither is it left running when its routes cannot be compared.
    fs::write(f.fake.join("network-unknown"), "").unwrap();
    assert!(f.err(&["up"]).contains("could not confirm its network"));
    assert!(f.read("container").starts_with("exited|"));
    fs::remove_file(f.fake.join("network-unknown")).unwrap();

    // A network that no longer fits is made again with a stopped dungeon.
    let file = format!("net.{}", f.networks()[0]);
    let network = f.read(&file);
    fs::write(f.fake.join(&file), "default|8.0.0.0/7\n").unwrap();
    f.ok(&["up"]);
    assert_eq!(f.read(&file), network);
    // While it runs, status says so.
    fs::write(f.fake.join(&file), "default|8.0.0.0/7\n").unwrap();
    assert!(f.ok(&["status"]).contains("not in effect"));
    assert!(f.ok(&["status", "-v"]).contains("not in effect"));

    // Nothing left to install from: say so before npm tries for minutes.
    f.ok(&["stop"]);
    f.ok(&["network", "--localhost", "off"]);
    assert!(
        f.err(&["update", "agent", "claude"])
            .contains("network --internet on")
    );

    f.ok(&["network", "--reset"]);
    assert!(!f.read("create-args").contains("--network"));
    assert!(f.networks().is_empty());
    let settings = fs::read_to_string(f.settings()).unwrap();
    assert!(!settings.contains("\ndefault."), "{settings}");
}

#[test]
fn network_limits_are_refused_where_they_cannot_be_kept() {
    let f = Fixture::new();
    f.ok(&["init", "--engine", "docker", "--ssh-port", "42999"]);
    assert!(
        f.err(&["network", "--internet", "off"])
            .contains("need Podman")
    );
    assert!(!f.settings().exists(), "nothing is saved");
    assert!(
        f.err(&["network", "--allow", "example.com"])
            .contains("Names such as")
    );
    assert!(f.err(&["network", "--block", "::1"]).contains("IPv4"));

    // Limits for every dungeon stop one that cannot have them from being made.
    let g = Fixture::new();
    g.set("[network]\nblock = [\"1.0.0.0/8\"]\n");
    let said = g.err(&["init", "--engine", "docker", "--ssh-port", "42999"]);
    assert!(
        said.contains("need Podman") && said.contains("config edit"),
        "{said}"
    );
    assert!(!g.env_dir().exists());

    // An interrupted attempt leaves a network without limits, which is never used.
    let g = Fixture::new();
    g.init();
    g.ok(&["network", "--internet", "off", "--local-network", "off"]);
    g.ok(&["network", "--localhost", "off"]);
    let trial = g.fake.join("net.dungeon-default-net-0-trial");
    fs::write(&trial, "default|\n").unwrap();
    g.ok(&["up"]);
    assert!(!trial.exists());
    let args = g.read("network-args");
    assert!(
        args.contains("--opt=no_default_route=1") && !args.contains("trial"),
        "{args}"
    );

    // Someone else's network of that name is left alone.
    let f = Fixture::new();
    f.init();
    f.ok(&["network", "--internet", "off"]);
    f.ok(&["up"]);
    let file = format!("net.{}", f.networks()[0]);
    let network = f.read(&file);
    fs::write(f.fake.join(&file), network.replace("default|", "other|")).unwrap();
    assert!(f.err(&["reload", "-y"]).contains("does not belong"));
    assert!(f.read(&file).starts_with("other|"));
}

#[test]
fn a_dungeon_made_before_mount_options_says_once_what_they_change() {
    let f = Fixture::new();
    f.init();
    f.while_busy(&["share", &f.work("lib"), "--read-only", "-y"]);
    f.ok(&["up"]);
    let file = f.env_dir().join("created.json");
    let older = fs::read_to_string(&file)
        .unwrap()
        .replace(",nosuid,nodev", "")
        .replace("\"spec\":\"", "\"spec\":\"0");
    fs::write(&file, older).unwrap();
    let container = f
        .read("container")
        .replace("running|default|", "running|default|0");
    fs::write(f.fake.join("container"), container).unwrap();
    let change = f.ok(&["status"]);
    assert_eq!(change.matches("Set-user-ID").count(), 1, "{change}");
    assert!(
        !change.contains("appears at") && !change.contains("becomes"),
        "{change}"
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
    f.ok(&["up"]);
    let args = f.read("create-args");
    let lines: Vec<&str> = args.lines().collect();
    let config = format!(
        "type=bind,src={app}/.git/config,dst=/workspace/app/.git/config,nosuid,nodev,readonly"
    );
    assert!(lines.contains(&config.as_str()), "{args}");
    // Changes are told per repository, not per mount.
    f.set("");
    let change = f.ok(&["status"]);
    assert_eq!(change.matches("no longer read-only").count(), 1, "{change}");
    f.while_busy(&["unshare", "app"]);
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
    f.while_busy(&["share", &f.work("lib"), "-y"]);
    assert!(f.err(&["up"]).contains("dungeon reload"));
    f.ok(&["recreate"]);
    let calls = f.read("calls");
    assert!(calls.lines().any(|l| l == "rm dungeon-default"));
    assert!(!calls.contains("volume rm"));
    assert!(f.read("create-args").contains("dst=/workspace/lib"));
    f.while_busy(&["unshare", "lib"]);
    assert!(
        f.ok(&["status"])
            .contains("work/lib is no longer shared\nApply this with `dungeon reload`")
    );

    // Changes are described; raw container options only appear with --verbose.
    f.while_busy(&["share", &f.work("lib"), "--read-only", "-y"]);
    let change = f.ok(&["reload"]);
    assert!(
        change.contains("lib becomes read-only (was read/write)")
            && change.contains("Agents can edit /tmp")
            && change.contains("Agents can read /tmp")
            && !change.contains("SSH"),
        "{change}"
    );
    assert!(!change.contains("type=bind"), "{change}");
    f.while_busy(&["unshare", "lib"]);
    let change = f.ok(&["--verbose", "reload"]);
    assert!(change.contains("- type=bind,src="), "{change}");
}

#[test]
fn list_json_has_what_other_programs_need_and_says_what_it_could_not_find_out() {
    let f = Fixture::new();
    let list = || -> serde_json::Value {
        let out = f.run(&["list", "--json"]);
        assert!(out.status.success());
        serde_json::from_slice(&out.stdout).unwrap()
    };
    assert_eq!(list(), serde_json::json!([]));

    f.init();
    let mut expected = serde_json::json!([{
        "name": "default",
        "default": true,
        "engine": "podman",
        "state": "not started yet",
        "restart_needed": false,
        "folders": [{ "path": f.work("app"), "name": "app", "mode": "live" }],
        "agents": [],
        "ssh_port": 42999,
        "error": null
    }]);
    assert_eq!(list(), expected);

    f.ok(&["up"]);
    f.while_busy(&["share", &f.work("lib"), "--read-only", "--yes"]);
    let seen = list();
    assert_eq!(seen[0]["state"], "running");
    assert_eq!(seen[0]["restart_needed"], true);
    assert_eq!(seen[0]["folders"][1]["mode"], "readonly");

    fs::write(f.fake.join("podman-down"), "").unwrap();
    let seen = list();
    let error = seen[0]["error"].as_str().unwrap();
    assert!(error.contains("podman does not work here"), "{error}");
    assert!(seen[0]["state"].is_null() && seen[0]["restart_needed"].is_null());
    assert_eq!(seen[0]["folders"][1]["name"], "lib");

    fs::write(f.env_dir().join("config.json"), "{").unwrap();
    let seen = list();
    assert!(seen[0]["error"].is_string());
    for unknown in ["engine", "state", "restart_needed", "ssh_port"] {
        expected[0][unknown] = serde_json::Value::Null;
    }
    expected[0]["folders"] = serde_json::json!([]);
    expected[0]["error"] = seen[0]["error"].clone();
    assert_eq!(seen, expected);
}

#[test]
fn paths_and_errors_cannot_control_the_terminal() {
    let f = Fixture::new();
    let dir = f.home.join("cfg\x1b[31m");
    let vars = [("XDG_CONFIG_HOME", dir.to_str().unwrap())];
    let run = |args: &[&str]| {
        let out = f.run_in(args, "work/app", &vars);
        String::from_utf8([out.stdout, out.stderr].concat()).unwrap()
    };
    run(&["init", "--ssh-port", "42999"]);
    let check = |args: &[&str], shown: &str| {
        let text = run(args);
        assert!(!text.contains('\x1b'), "{args:?}: {text:?}");
        assert!(text.contains("cfg?[31m") && text.contains(shown), "{text}");
    };
    check(&["status", "-v"], "Dungeon      default (");
    check(&["config"], "File     ");
    let file = dir.join("dungeon/envs/default/config.json");
    let text = fs::read_to_string(&file).unwrap();
    let mut config: serde_json::Value = serde_json::from_str(&text).unwrap();
    config["schema"] = 1.into();
    fs::write(&file, config.to_string()).unwrap();
    check(&["list"], "default  not usable: ");
    check(&["status"], "dungeon: ");
    // An error with several lines keeps them.
    fs::write(dir.join("dungeon/config.toml"), "agnet = 1\n").unwrap();
    let text = run(&["list"]);
    assert!(
        !text.contains('\x1b') && text.contains("\n1 | agnet = 1\n"),
        "{text}"
    );
}

#[test]
fn an_engine_that_does_not_work_is_an_error_and_nothing_is_forgotten() {
    let f = Fixture::new();
    f.init();
    f.ok(&["up"]);
    let before = config(&f.env_dir());
    let problem = "podman does not work here. See what `podman info` says";
    let lib = f.work("lib");
    fs::write(f.fake.join("podman-down"), "").unwrap();
    for command in [
        &["status"][..],
        &["up"],
        &["stop"],
        &["share", &lib, "--yes"],
        &["update", "agent", "codex"],
        &["key", "--rotate"],
        &["destroy", "--yes"],
    ] {
        let error = f.err(command);
        assert!(error.contains(problem), "{command:?}: {error}");
    }
    assert_eq!(config(&f.env_dir()), before);
    // These need no engine, or say what they are about.
    assert!(f.ok(&["network"]).contains("network --help"));
    assert!(f.err(&["unshare", "typo"]).contains("is not shared"));
    let revoked = f.err(&["key", "--clear-extra"]);
    assert!(revoked.contains("the change is saved"), "{revoked}");

    // One whose engine works is still shown.
    f.ok(&["-d", "other", "init", "--engine", "docker"]);
    fs::remove_file(f.fake.join("container")).unwrap();
    for command in [&["list"][..], &["-d", "other", "status"]] {
        let text = f.ok(command);
        assert!(text.contains(problem), "{text}");
        assert!(text.contains("not started yet"), "{text}");
    }

    // The engine lists the home, or answers again but fails to inspect it.
    fs::remove_file(f.fake.join("podman-down")).unwrap();
    fs::write(f.fake.join("inspect-fails"), "").unwrap();
    assert!(f.err(&["destroy", "--yes"]).contains(problem));
    assert_eq!(config(&f.env_dir()), before);
    fs::remove_file(f.fake.join("inspect-fails")).unwrap();
    f.ok(&["destroy", "--yes"]);
    assert!(!f.env_dir().exists() && f.read("volume").is_empty());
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
    let opened = f.ok(&[
        "-v",
        "-e",
        "work",
        "--agent",
        "codex",
        "--safe",
        &f.work("lib"),
        "--yes",
    ]);
    assert!(
        opened.contains("Left out 2:") && opened.contains("left out link (symlink)"),
        "{opened}"
    );
    // The same folder can also be shared as it is, under another name.
    let source = f.work("lib");
    let share = ["-e", "work", "share", &source, "--name", "docs"];
    f.ok(&[&share[..], &["--read-only", "-y"]].concat());
    let env_dir = f.home.join(".config/dungeon/envs/work");
    let copy = env_dir.join("copies/lib");
    assert_eq!(
        fs::read_to_string(copy.join("main.rs")).unwrap(),
        "original"
    );
    assert!(!copy.join(".env.local").exists() && fs::symlink_metadata(copy.join("link")).is_err());

    let args = f.read("create-args");
    let lines: Vec<&str> = args.lines().collect();
    let copy_mount = format!(
        "type=bind,src={},dst=/workspace/lib,nosuid,nodev",
        copy.display()
    );
    let ro_mount = format!(
        "type=bind,src={},dst=/workspace/docs,nosuid,nodev,readonly",
        f.work("lib")
    );
    assert!(lines.contains(&copy_mount.as_str()), "{args}");
    assert!(lines.contains(&ro_mount.as_str()), "{args}");
    assert!(!args.contains("dst=/workspace/lib,nosuid,nodev,readonly"));

    let listed = f.ok(&["list"]);
    let shares = format!(
        "work  running, shares {} (read/write), {source} (safe copy), {source} as docs (read-only)\n",
        f.work("app")
    );
    assert_eq!(listed, shares);
    // The folder is shared and copied; each command means the one it can act on.
    assert!(f.ok(&["-e", "work", "diff", &source]).contains("lib"));
    let unknown = f.err(&["-e", "work", "unshare", "nothing"]);
    assert!(unknown.contains("It has: app, lib, docs"), "{unknown}");
    let status = f.ok(&["-e", "work", "status", "-v"]);
    assert!(status.contains("at /workspace/lib (safe copy)"), "{status}");
    assert!(
        status.contains("at /workspace/docs (read-only)"),
        "{status}"
    );

    // Guest writes land in the copy only; the copy survives losing its source.
    fs::write(copy.join("main.rs"), "guest edit").unwrap();
    assert_eq!(fs::read_to_string(lib.join("main.rs")).unwrap(), "original");

    // Reviewed write-back: diff changes nothing and apply needs approval.
    fs::write(copy.join("new.rs"), "guest file").unwrap();
    fs::write(copy.join(".npmrc"), "guest").unwrap();
    let diff = f.run(&["-e", "work", "diff", "lib"]);
    assert_eq!(
        String::from_utf8_lossy(&diff.stdout),
        "M\tmain.rs\nA\tnew.rs\n"
    );
    assert!(String::from_utf8_lossy(&diff.stderr).contains(".npmrc (may hold credentials)"));
    assert_eq!(fs::read_to_string(lib.join("main.rs")).unwrap(), "original");
    assert!(f.err(&["-e", "work", "apply", "lib"]).contains("--yes"));
    assert!(!lib.join("new.rs").exists());
    let applied = f.ok(&["-e", "work", "apply", "lib", "--yes"]);
    assert!(
        applied.contains("2 files written and 0 deleted"),
        "{applied}"
    );
    assert_eq!(
        fs::read_to_string(lib.join("main.rs")).unwrap(),
        "guest edit"
    );
    assert!(lib.join("new.rs").is_file() && !lib.join(".npmrc").exists());
    let diff = f.run(&["-e", "work", "diff", "lib"]);
    assert!(diff.status.success() && diff.stdout.is_empty());
    fs::write(lib.join("main.rs"), "host edit").unwrap();
    fs::write(copy.join("main.rs"), "second guest edit").unwrap();
    let conflict = f.run(&["-e", "work", "apply", "lib", "--yes"]);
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
    assert!(env_dir.join("baselines/lib.json").is_file());

    f.ok(&["-e", "work", "unshare", &source]);
    fs::remove_dir_all(&lib).unwrap();
    f.ok(&["-e", "work", "recreate"]);
    assert!(f.read("create-args").lines().any(|l| l == copy_mount));
    assert_eq!(
        fs::read_to_string(copy.join("main.rs")).unwrap(),
        "guest edit"
    );

    let refused = f.err(&["-e", "work", "unshare", "lib"]);
    assert!(refused.contains("`dungeon discard lib`"), "{refused}");
    assert!(f.err(&["-e", "work", "discard"]).contains("--yes"));
    assert!(copy.join("main.rs").is_file());
    let shared = f.err(&["-e", "work", "discard", "app", "--yes"]);
    assert!(
        shared.contains("no copy to delete") && shared.contains("unshare "),
        "{shared}"
    );
    f.ok(&["-e", "work", "discard", "lib", "--yes"]);
    assert!(!copy.exists() && !env_dir.join("baselines/lib.json").exists());
    let status = f.ok(&["-e", "work", "status"]);
    assert!(!status.contains("After a restart:"), "{status}");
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
    // Without Git there are only the names.
    assert_eq!(String::from_utf8_lossy(&diff.stdout), "M\tmain.rs\n");
    std::os::unix::fs::symlink("/usr/bin/git", f.tools.join("git")).unwrap();
    fs::write(copy.join("main.rs"), "guest\tedit\x1b[2J").unwrap();
    fs::write(copy.join("new.bin"), b"\0\x01").unwrap();
    let diff = f.run_in(&["diff"], "work/lib", &[]);
    assert_eq!(
        String::from_utf8_lossy(&diff.stdout),
        "== modified: main.rs\n@@ -1 +1 @@\n-original\n\\ No newline at end of file\n\
         +guest\tedit?[2J\n\\ No newline at end of file\n\n\
         == added: new.bin\nnot text\n\nM\tmain.rs\nA\tnew.bin\n"
    );
    fs::write(copy.join("main.rs"), "guest edit").unwrap();
    fs::remove_file(copy.join("new.bin")).unwrap();
    assert!(f.ok(&["status"]).contains("1 change to review"));
    f.ok(&["apply", "--yes"]);
    assert_eq!(
        fs::read_to_string(host.join("main.rs")).unwrap(),
        "guest edit"
    );
    assert!(f.ok(&["status"]).contains("no changes to apply"));

    fs::write(copy.join("main.rs"), "unsaved").unwrap();
    assert!(f.err(&["discard"]).contains("--yes"));
    let discarded = f.while_busy(&["discard", "--yes"]);
    assert!(discarded.contains("- claude (running"), "{discarded}");
    assert!(discarded.contains("loses 1 change"), "{discarded}");
    // The restart that takes it out of the dungeon waits for that work.
    assert!(discarded.contains("Not in effect yet"), "{discarded}");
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
    assert!(f.err(&["share", &home]).contains("your whole home"));
    assert!(
        f.err(&["share", &f.root.display().to_string()])
            .contains("your whole home")
    );
    fs::create_dir_all(f.home.join(".ssh")).unwrap();
    let ssh_dir = format!("{home}/.ssh");
    for how in [
        &["share"][..],
        &["share", "--read-only"],
        &["--agent", "codex", "--safe"],
    ] {
        let refused = f.err(&[how, &[ssh_dir.as_str()]].concat());
        assert!(refused.contains("holds logins"), "{how:?}: {refused}");
    }
    assert!(
        f.err(&["--agent", "codex", "--safe", &home])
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

/// The specifiers given to `opencode plugin add`, from the engine's calls.
fn added_plugins(f: &Fixture) -> Vec<String> {
    let calls = f.take_calls();
    let add = |line: &str| Some(line.split_once(" opencode plugin add ")?.1.to_string());
    calls.lines().filter_map(add).collect()
}

#[test]
fn plugins_from_npm_are_installed_in_the_dungeon_after_the_review() {
    let f = Fixture::new();
    f.init();
    f.ok(&["up"]);
    let source = f.home.join(".config/opencode");
    fs::create_dir_all(&source).unwrap();
    fs::write(
        source.join("opencode.json"),
        r#"{"provider": {"x": {"apiKey": "SECRET"}}, "plugins": [
            "@scope/quota@latest", "/home/me/dev/plugin",
            "git+https://me:SECRET@example.invalid/x.git", "--global; touch x",
            "//me:SECRET@example.invalid/p", "./https://me:SECRET@example.invalid/x"]}"#,
    )
    .unwrap();
    fs::write(
        source.join("opencode.jsonc"),
        r#"{ // comment
            "plugins": [{"package": "other", "options": {"key": "SECRET"}},], }"#,
    )
    .unwrap();

    // The default says that there are more. Without a yes nothing is installed.
    let hint = f.err(&["import", "opencode", "--yes"]);
    assert!(hint.contains("plugins and tools: 2 npm packages"), "{hint}");
    assert!(hint.contains("`dungeon import opencode --add plugins`"));
    f.err(&["import", "opencode", "--add", "plugins"]);
    assert_eq!(added_plugins(&f), [""; 0]);

    // There is no plugins/ directory and nothing to copy, so nothing restarts.
    let before = config(&f.env_dir());
    let out = f.ok(&["import", "opencode", "--add", "plugins", "--yes"]);
    for text in [
        "  @scope/quota@latest\n",
        "  other  without its options, which can hold keys\n",
        "  /home/me/dev/plugin (a folder or file on this computer)\n",
        "  entry 3 in opencode.json (a Git or web address)\n",
        "Switched off on this computer:\n  entry 4 in opencode.json\n",
        "  entry 5 in opencode.json (not an npm package name)\n",
        "  entry 6 in opencode.json (a Git or web address)\n",
        "This also adds OpenCode to the dungeon's agents",
        "[ok] Installed other",
    ] {
        assert!(out.contains(text), "{text}: {out}");
    }
    assert!(!out.contains("SECRET") && !out.contains("reload") && !out.contains("starts the"));
    assert_eq!(added_plugins(&f), ["@scope/quota@latest", "other"]);
    let after = config(&f.env_dir());
    assert_eq!(after["harnesses"], serde_json::json!(["opencode"]));
    assert_eq!(after["opencode_import"], before["opencode_import"]);
    assert_eq!(after["opencode_config"], before["opencode_config"]);
    assert!(!after.to_string().contains("quota"));

    // One that fails is named with the way to retry; the others are installed.
    fs::write(f.fake.join("no-such-package"), "@scope/quota@latest\n").unwrap();
    let out = f.run(&["import", "opencode", "plugins", "--yes"]);
    let text = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(!text.contains("adds OpenCode"), "{text}");
    assert!(
        text.contains("Could not install @scope/quota@latest")
            && text.contains("`dungeon exec -- opencode plugin add @scope/quota@latest`"),
        "{text}"
    );
    assert_eq!(added_plugins(&f), ["@scope/quota@latest", "other"]);

    // Those in the dungeon stay as they are, also in another version.
    fs::write(
        f.fake.join("guest-opencode.json"),
        r#"{"plugins":["@scope/quota@>=1.0.0"]}"#,
    )
    .unwrap();
    let out = f.ok(&["import", "opencode", "plugins", "--yes"]);
    assert!(out.contains("Already in the dungeon:\n  @scope/quota\n"));
    assert!(!out.contains(">=1.0.0"), "{out}");
    assert_eq!(added_plugins(&f), ["other"]);

    // Nothing is replaced when what it has cannot be told.
    fs::write(f.fake.join("guest-opencode.json"), "{ GUEST").unwrap();
    let out = f.err(&["import", "opencode", "plugins", "--yes"]);
    assert!(
        out.contains("no plugins were installed") && !out.contains("GUEST"),
        "{out}"
    );
    assert_eq!(added_plugins(&f), [""; 0]);
    let removed = f.ok(&["import", "opencode", "--remove"]);
    assert!(removed.contains("stay in the dungeon"), "{removed}");

    // With nothing to install, it still says what was left out.
    fs::remove_file(source.join("opencode.jsonc")).unwrap();
    fs::write(source.join("opencode.json"), r#"{"plugins":["./mine"]}"#).unwrap();
    let out = f.err(&["import", "opencode", "--add", "plugins", "--yes"]);
    assert!(
        out.contains("./mine (a folder") && out.contains("nothing to import"),
        "{out}"
    );
}

/// A dungeon that follows a copy with AGENTS.md and plugins/, and the settings here.
fn following_plugins() -> (Fixture, PathBuf) {
    let f = Fixture::new();
    f.init();
    let source = f.home.join(".config/opencode");
    fs::create_dir_all(source.join("plugins")).unwrap();
    fs::write(source.join("AGENTS.md"), "synthetic").unwrap();
    fs::write(source.join("plugins/local.js"), "synthetic").unwrap();
    f.ok(&["import", "opencode", "--add", "plugins", "--yes"]);
    // Past the questions of a first start.
    f.answer(&["--agent", "opencode", "--auth", "skip"], "");
    (f, source)
}

const COPY: &str = "Type y to copy these settings";
const OPEN: &[&str] = &["--agent", "opencode"];

#[test]
fn an_import_with_plugins_is_followed_and_keeps_them() {
    let (f, source) = following_plugins();
    let snapshot = f.env_dir().join("import/opencode");
    let state = || {
        let cfg = config(&f.env_dir());
        (
            cfg["opencode_import"].clone(),
            cfg["opencode_config"].clone(),
        )
    };
    let is = |entries: &[&str], mode: &str| {
        assert_eq!(state(), (serde_json::json!(entries), mode.into()));
    };
    is(&["AGENTS.md", "plugins"], "follow");
    // Broken JSON shows that opening does not read it, or it would be named.
    fs::write(source.join("opencode.json"), "{ SECRET").unwrap();
    let out = f.answer(OPEN, "");
    assert!(
        !out.contains(COPY) && !out.contains("opencode.json"),
        "{out}"
    );

    // A plugin that changed is offered, in full, and any other answer keeps the copy.
    fs::write(source.join("plugins/local.js"), "changed!!").unwrap();
    fs::write(source.join("plugins/new.js"), "synthetic").unwrap();
    let out = f.answer(OPEN, "n\n");
    assert!(out.contains(COPY) && out.contains("new.js"), "{out}");
    assert!(!snapshot.join("plugins/new.js").exists());
    f.answer(OPEN, "y\n");
    assert!(snapshot.join("plugins/new.js").exists());
    assert_eq!(
        fs::read(snapshot.join("plugins/local.js")).unwrap(),
        b"changed!!"
    );
    f.take_calls();
    assert!(!f.answer(OPEN, "").contains(COPY));
    assert!(added_plugins(&f).is_empty());

    // A plugin that cannot load in the dungeon stays out without being asked about.
    let missing = f.home.join(".local/x.mjs").display().to_string();
    fs::write(
        source.join("plugins/broken.js"),
        format!("import \"{missing}\";"),
    )
    .unwrap();
    assert!(!f.answer(OPEN, "").contains(COPY));

    // New default entries join; one that is gone here leaves.
    fs::create_dir_all(source.join("agents")).unwrap();
    fs::write(source.join("agents/a.md"), "synthetic").unwrap();
    f.answer(OPEN, "y\n");
    is(&["AGENTS.md", "plugins", "agents"], "follow");
    fs::remove_dir_all(source.join("plugins")).unwrap();
    assert!(f.answer(OPEN, "y\n").contains(COPY));
    is(&["AGENTS.md", "agents"], "follow");
    assert!(!snapshot.join("plugins").exists());
    assert!(!f.answer(OPEN, "").contains(COPY));
}

#[test]
fn a_copy_that_is_not_followed_stays_so_until_asked() {
    let (f, source) = following_plugins();
    let snapshot = f.env_dir().join("import/opencode");
    let mode = || config(&f.env_dir())["opencode_config"].clone();
    f.answer(&["--agent", "opencode", "--config", "copy"], "y\n");
    assert_eq!(mode(), "copy");
    fs::write(source.join("plugins/local.js"), "changed").unwrap();
    assert!(!f.answer(OPEN, "").contains(COPY));
    assert!(!f.ok(&["status"]).contains("out of date"));
    // Importing again keeps the choice, and says how to change it.
    let out = f.ok(&["import", "opencode", "--add", "plugins", "--yes"]);
    assert!(out.contains("--agent opencode --config follow`"), "{out}");
    assert_eq!(mode(), "copy");
    f.answer(&["--agent", "opencode", "--config", "follow"], "");
    assert_eq!(mode(), "follow");
    assert!(snapshot.join("plugins/local.js").exists());

    // Following would ask for AGENTS.md at once, or read opencode.json.
    fs::write(source.join("opencode.json"), "{}").unwrap();
    for entries in [&["plugins"][..], &["AGENTS.md", "opencode.json"]] {
        f.ok(&["import", "opencode", "--remove"]);
        let import = [&["import", "opencode"], entries, &["--yes"]].concat();
        f.ok(&import);
        assert_eq!(mode(), "copy", "{entries:?}");
        assert!(!f.answer(OPEN, "").contains(COPY), "{entries:?}");
    }

    f.answer(&["--agent", "opencode", "--config", "none"], "");
    assert_eq!(mode(), "none");
    assert!(!snapshot.exists());
    assert!(!f.answer(OPEN, "").contains(COPY));
}

#[test]
fn an_import_does_not_need_settings_that_were_not_chosen() {
    let f = Fixture::new();
    f.init();
    let source = f.home.join(".config/opencode");
    for dir in ["plugins", "agents"] {
        fs::create_dir_all(source.join(dir)).unwrap();
    }
    fs::write(source.join("plugins/local.js"), "synthetic").unwrap();
    fs::set_permissions(source.join("agents"), fs::Permissions::from_mode(0o000)).unwrap();
    f.ok(&["import", "opencode", "plugins", "--yes"]);
    fs::set_permissions(source.join("agents"), fs::Permissions::from_mode(0o700)).unwrap();
    let cfg = config(&f.env_dir());
    assert_eq!(cfg["opencode_import"], serde_json::json!(["plugins"]));
    assert_eq!(cfg["opencode_config"], "copy");
}

#[test]
fn plugins_switched_off_here_are_not_installed_and_their_files_are_named() {
    let (f, source) = following_plugins();
    f.take_calls();
    fs::write(
        source.join("opencode.json"),
        r#"{"plugins":["quota","off@1.2.0","-off","-local","-SECRET x"]}"#,
    )
    .unwrap();
    let out = f.ok(&["import", "opencode", "--add", "plugins", "--yes"]);
    assert_eq!(added_plugins(&f), ["quota"]);
    assert!(
        out.contains(
            "Switched off on this computer:\n  off\n  local\n  entry 5 in opencode.json\n"
        ),
        "{out}"
    );
    assert!(out.contains("will run in the dungeon"), "{out}");
    assert!(
        !out.contains("SECRET") && !out.contains("not an npm"),
        "{out}"
    );
    // The file stays, so following has nothing to ask.
    assert!(
        f.env_dir()
            .join("import/opencode/plugins/local.js")
            .exists()
    );
    assert!(!f.answer(OPEN, "").contains(COPY));

    // Without files there is nothing to warn about.
    fs::remove_dir_all(source.join("plugins")).unwrap();
    let out = f.ok(&["import", "opencode", "--add", "plugins", "--yes"]);
    assert!(out.contains("Switched off") && !out.contains("will run in the dungeon"));
}

#[test]
fn status_says_when_the_copy_of_the_settings_is_out_of_date() {
    let (f, source) = following_plugins();
    let line = "out of date; update it with `dungeon --agent opencode`";
    let shown = || {
        let brief = f.ok(&["status"]).contains(line);
        assert_eq!(f.ok(&["--verbose", "status"]).contains(line), brief);
        brief
    };
    assert!(!shown());
    let before = config(&f.env_dir());
    fs::write(source.join("plugins/local.js"), "changed").unwrap();
    assert!(shown());
    assert_eq!(config(&f.env_dir()), before);
    let list = f.ok(&["list", "--json"]);
    assert!(!list.contains("out of date"), "{list}");
    assert!(!f.ok(&["status"]).contains("After a restart"));

    // Not when it cannot be told.
    fs::set_permissions(source.join("plugins"), fs::Permissions::from_mode(0o000)).unwrap();
    assert!(!shown());
    fs::set_permissions(source.join("plugins"), fs::Permissions::from_mode(0o700)).unwrap();
    f.answer(OPEN, "y\n");
    assert!(!shown());

    // Nor when the copy cannot be read. Opening offers a new one, and importing makes one.
    let copy = f.env_dir().join("import/opencode/plugins");
    let lock = || fs::set_permissions(&copy, fs::Permissions::from_mode(0o000)).unwrap();
    lock();
    assert!(!shown());
    assert!(f.answer(OPEN, "y\n").contains(COPY));
    assert!(copy.join("local.js").exists());
    lock();
    f.ok(&["import", "opencode", "--add", "plugins", "--yes"]);
    assert!(copy.join("local.js").exists());
    assert!(!shown());

    // Not without a copy, and not when the settings themselves are shared.
    fs::write(source.join("AGENTS.md"), "changed").unwrap();
    assert!(shown());
    f.ok(&["share", source.to_str().unwrap(), "--yes"]);
    assert!(!shown());
    f.ok(&["unshare", source.to_str().unwrap()]);
    f.ok(&["import", "opencode", "--remove"]);
    assert!(!shown());
}

#[test]
fn plugins_from_npm_come_with_copied_settings_and_need_a_running_dungeon() {
    let f = Fixture::new();
    f.init();
    let source = f.home.join(".config/opencode");
    fs::create_dir_all(source.join("plugins")).unwrap();
    fs::write(source.join("AGENTS.md"), "synthetic").unwrap();
    fs::write(source.join("plugins/local.js"), "synthetic").unwrap();
    fs::write(source.join("opencode.json"), r#"{"plugins":["quota"]}"#).unwrap();
    let add = ["import", "opencode", "--add", "plugins", "--yes"];

    // Not started yet: the review says that this starts it.
    let out = f.ok(&add);
    assert!(out.contains("This starts the dungeon"), "{out}");
    assert_eq!(added_plugins(&f), ["quota"]);
    assert_eq!(
        config(&f.env_dir())["opencode_import"],
        serde_json::json!(["AGENTS.md", "plugins"])
    );
    // Nothing else changed, so the settings are not copied again.
    let out = f.ok(&add);
    assert!(
        !out.contains("AGENTS.md") && !out.contains("reload"),
        "{out}"
    );
    assert_eq!(added_plugins(&f), ["quota"]);

    // Naming only plugins the dungeon has keeps the settings it has, too.
    fs::rename(source.join("plugins"), source.join("moved")).unwrap();
    let own = f.fake.join("guest-opencode.json");
    fs::write(&own, r#"{"plugins":["quota"]}"#).unwrap();
    let out = f.ok(&["import", "opencode", "plugins", "--yes"]);
    assert!(out.contains("already has these plugins"), "{out}");
    assert!(f.env_dir().join("import/opencode/AGENTS.md").exists());
    fs::rename(source.join("moved"), source.join("plugins")).unwrap();
    fs::remove_file(own).unwrap();
    assert_eq!(added_plugins(&f), [""; 0]);

    // Adding something else installs nothing, also not what is new in the list.
    fs::write(
        source.join("opencode.json"),
        r#"{"plugins":["quota","new"]}"#,
    )
    .unwrap();
    fs::create_dir_all(source.join("skills")).unwrap();
    let out = f.ok(&["import", "opencode", "--add", "skills", "--yes"]);
    assert!(!out.contains("npm"), "{out}");
    assert_eq!(added_plugins(&f), [""; 0]);
    assert_eq!(
        config(&f.env_dir())["opencode_import"],
        serde_json::json!(["AGENTS.md", "plugins", "skills"])
    );
    fs::write(source.join("opencode.json"), r#"{"plugins":["quota"]}"#).unwrap();
    f.ok(&["reload"]);
    f.take_calls();

    // Stopped with nothing waiting: it starts.
    f.ok(&["down"]);
    f.ok(&add);
    assert_eq!(added_plugins(&f), ["quota"]);

    // Stopped with changes waiting: applying them takes a reload.
    f.ok(&["down"]);
    fs::create_dir_all(source.join("agents")).unwrap();
    fs::write(source.join("agents/a.md"), "synthetic").unwrap();
    let out = f.err(&["import", "opencode", "agents", "plugins", "--yes"]);
    assert!(
        out.contains("not installed yet") && out.contains("`dungeon reload`"),
        "{out}"
    );
    assert_eq!(added_plugins(&f), [""; 0]);

    // A copied opencode.json brings its list along, read-only.
    f.ok(&["reload"]);
    let out = f.ok(&[
        "import",
        "opencode",
        "--add",
        "opencode.json",
        "plugins",
        "--yes",
    ]);
    assert!(out.contains("reads the plugin list"), "{out}");
    assert_eq!(added_plugins(&f), [""; 0]);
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
        "type=bind,src={}/agents,dst={}/agents,nosuid,nodev,readonly",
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
    f.while_busy(&["share", &f.work("lib"), "-y"]);
    let sick = f.run(&["doctor"]);
    assert_eq!(sick.status.code(), Some(1));
    let sick = String::from_utf8_lossy(&sick.stderr);
    assert!(
        sick.contains("could not load the plugin host.js and keeps trying (25")
            && sick.contains("[failed] some changes are waiting for a restart")
            && sick.contains("2 problems found."),
        "{sick}"
    );
    fs::remove_file(f.fake.join("plugin-failed")).unwrap();
    f.while_busy(&["unshare", "lib"]);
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
    f.while_busy(&["share", &lib, "-y"]);
    f.ok(&["-y"]);
    assert!(f.take_calls().contains("rm dungeon-default"));
    assert!(f.read("create-args").contains("dst=/workspace/lib"));

    // `update` means this dungeon; the CLI is updated with `update self`.
    f.ok(&["update"]);
    assert!(f.take_calls().contains("npm install"));
    assert!(
        f.err(&["update", "self"])
            .contains("only an install in ~/.local/bin can update itself")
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
    // The unit of Podman before 5.8 leaves dungeons out.
    f.tool("loginctl", "#!/bin/sh\necho yes\n");
    let old = "#!/bin/sh\ncase \"$*\" in *cat*) echo start --filter restart-policy=always ;; *) echo enabled ;; esac\n";
    f.tool("systemctl", old);
    let offer = f.err(&["config", "boot"]);
    assert!(offer.contains("restart-policy=unless-stopped"), "{offer}");
}

#[test]
fn ssh_commands_use_only_the_private_config() {
    let f = Fixture::new();
    f.init();
    assert!(f.err(&["tunnel", "3000"]).contains("dungeon up"));
    f.ok(&["up"]);
    f.ok(&["ssh", "--", "uname", "-a"]);
    // Dungeon's own -v/--verbose must not swallow pass-through arguments.
    f.ok(&["ssh", "-vvv", "true"]);
    f.ok(&["run", "claude", "--verbose"]);
    assert!(f.read("calls").contains("sh claude --verbose\n"));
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
    assert!(
        printed.contains(&format!("Host {} dungeon-default\n", ssh_name("default")))
            && printed.contains("Include")
    );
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
    let gone = f.err(&["key", "--add", "/gone/me.pub"]);
    assert!(gone.contains("/gone/me.pub: No such file"), "{gone}");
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
fn connecting_starts_only_dungeons_that_exist_and_prints_what_to_paste() {
    let f = Fixture::new();
    f.init();
    let bare = f.err(&["connect"]);
    assert!(
        bare.contains("`dungeon connect remote` or `dungeon connect local`"),
        "{bare}"
    );
    assert!(
        f.read("container").is_empty(),
        "no destination, no lifecycle change"
    );
    for args in [
        &["-d", "ghost", "connect"][..],
        &["-d", "ghost", "connect", "remote"],
    ] {
        let missing = f.err(args);
        assert!(
            missing.contains("does not exist; run `dungeon -d ghost connect` on a terminal"),
            "{missing}"
        );
    }
    assert!(!f.home.join(".config/dungeon/envs/ghost").exists());

    f.ok(&["connect", "local"]);
    assert!(
        f.read("container").starts_with("running|"),
        "initialized guest started"
    );
    let create = f.read("create-args");
    assert_eq!(create.lines().filter(|l| l.starts_with("type=")).count(), 2);
    assert!(!f.read("calls").contains("login"), "no implicit sign-in");
    let config = f.env_dir().join("ssh_config").display().to_string();
    let details = f.ok(&["status", "-v"]);
    for expected in [
        "42999",
        &format!("{}/id_ed25519", f.env_dir().display()),
        "SHA256:synthetic",
        &format!("ssh -F {config} {}", ssh_name("default")),
    ] {
        assert!(details.contains(expected), "{expected}: {details}");
    }

    f.ok(&["down"]);
    f.ok(&["ssh", "uname", "-a"]);
    assert!(
        f.read("container").starts_with("running|"),
        "stopped guest restarted"
    );
    assert!(
        f.read("ssh-calls")
            .contains(&format!("-F {config} dungeon-default uname -a"))
    );

    let missing = f.run(&["code"]);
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
    f.ok(&["code", "/workspace/app"]);
    assert_eq!(
        f.read("code-calls"),
        format!(
            "--remote ssh-remote+{} /workspace/app\n",
            ssh_name("default")
        )
    );

    let key = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGQ9bVbVf3H8a0gq1n1k2P3d9jvX0bJkYw9fX7bH5S2c";
    let laptop = f.root.join("laptop.pub");
    fs::write(&laptop, format!("{key} me\n")).unwrap();
    let own = f.ok(&["key", "--add", &laptop.display().to_string()]);
    assert!(own.contains("inferred from the .pub name"), "{own}");
    let extra = fs::read_to_string(f.env_dir().join("extra_keys")).unwrap();
    assert_eq!(extra, format!("{key}\n"));
    assert!(f.err(&["key", "--add"]).contains("needs a terminal"));

    let g = Fixture::new();
    let setup = g.ok(&["-d", "work", "init", "--ssh-port", "42996"]);
    assert!(setup.contains("`dungeon -d work up`"), "{setup}");
    let over_ssh = [
        ("USER", "synthetic"),
        ("SSH_CONNECTION", "192.0.2.1 50000 192.0.2.2 22"),
    ];
    let connect = ["-d", "work", "connect", "remote", "--script"];
    let targets = || {
        let out = g.run_in(&connect, "work/app", &over_ssh);
        assert!(out.status.success());
        let script = String::from_utf8(out.stdout).unwrap();
        // Only the pasteable command is on stdout.
        assert!(script.starts_with("sh -c '\n") && script.ends_with("\n'\n"));
        assert!(script.contains("  Port 42996\n"), "{script}");
        assert!(script.contains(&format!(
            "{} ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGQ9",
            ssh_name("work")
        )));
        assert!(
            script.contains(" -d work key --add - --via-host\""),
            "{script}"
        );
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
    // What people paste is one line that fetches that script.
    let out = g.run_in(&connect[..4], "work/app", &over_ssh);
    let line = |target: &str| {
        let exe = env!("CARGO_BIN_EXE_dungeon");
        format!("eval \"$(ssh {target} '{exe} -d work connect remote --script')\"\n")
    };
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        line("synthetic@host.example.test")
    );
    let notes = String::from_utf8(out.stderr).unwrap();
    assert!(notes.contains(&line("synthetic@192.0.2.2")), "{notes}");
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
    assert!(
        local.contains(&format!(
            "$(ssh -n -o BatchMode=yes {} whoami)",
            ssh_name("work")
        )),
        "{local}"
    );
}

#[test]
fn a_connected_computer_passes_through_to_one_dungeon_until_revoked() {
    let f = Fixture::new();
    f.init();
    let logins = f.home.join(".ssh/authorized_keys");
    fs::create_dir_all(f.home.join(".ssh")).unwrap();
    fs::write(&logins, "ssh-rsa AAAAmine me").unwrap();
    let key = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8g";
    let file = f.home.join("laptop.pub");
    fs::write(&file, format!("{key} laptop\n")).unwrap();
    let file = file.to_str().unwrap();
    let extra = || fs::read_to_string(f.env_dir().join("extra_keys")).unwrap();
    let read = || fs::read_to_string(&logins).unwrap();

    assert!(f.err(&["key", "--via-host"]).contains("--add"));
    f.ok(&["key", "--add", file]);
    assert_eq!(read(), "ssh-rsa AAAAmine me", "only with --via-host");
    let ways: [&[&str]; 3] = [
        &["key", "--remove", file],
        &["key", "--clear-extra"],
        &["destroy", "--yes"],
    ];
    for way in ways {
        f.ok(&["key", "--add", file, "--via-host"]);
        f.ok(&["key", "--add", file, "--via-host"]);
        let text = read();
        assert_eq!(text.lines().count(), 2, "{text}");
        assert!(text.contains("permitopen=\"127.0.0.1:42999\""), "{text}");
        assert!(extra().contains(key));
        f.ok(way);
        assert_eq!(read(), "ssh-rsa AAAAmine me\n", "{way:?}");
        assert!(way[0] == "destroy" || !extra().contains(key));
    }
    // The other computer can still be cleaned up, without asking this one for anything.
    let script = f.ok(&["connect", "remote", "--undo"]);
    assert!(script.contains("claude remove") && !script.contains("--remove -"));
}

#[test]
fn projects_under_the_home_keep_their_path_in_a_home_with_the_same_path() {
    let f = Fixture::new();
    let app = f.home.join("src/my app");
    fs::create_dir_all(app.join("sub")).unwrap();
    let app = app.display().to_string();
    let settings = f.home.join(".config/opencode");
    fs::create_dir_all(settings.join("agents")).unwrap();
    fs::write(settings.join("agents/a.md"), "a").unwrap();
    fs::write(settings.join("AGENTS.md"), "synthetic").unwrap();
    let settings = settings.display();
    f.ok(&["init", "--project", &app, "--ssh-port", "42999"]);
    f.ok(&["import", "opencode", "--yes"]);
    f.ok(&["up"]);
    let args = f.read("create-args");
    assert!(
        args.contains(&format!("type=bind,src={app},dst={app},nosuid,nodev\n")),
        "{args}"
    );
    let calls = f.read("calls");
    assert!(
        calls.contains(&format!("DUNGEON_HOME={}", f.home.display())),
        "{calls}"
    );
    // The mount points are made as the guest user, before the container exists.
    let prepared = calls.find(&format!(
        "exit 9; }}\n  printf '%s\\n' \"$dir\" >> \"$made\"\ndone sh \
         2 {settings}/AGENTS.md {settings}/agents/ {app}"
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
    let added = f.ok(&["share", &config, "-y"]);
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
        args.contains(&format!(
            "type=bind,src={config},dst={config},nosuid,nodev\n"
        )),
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
        "type=bind,src={},dst={config}/service.json,nosuid,nodev\n",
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
    f.ok(&["share", all, "-y"]);
    f.ok(&["up"]);
    let args = f.read("create-args");
    assert!(
        args.contains(&format!(",dst={all}/opencode/service.json,nosuid,nodev\n")),
        "{args}"
    );
    f.ok(&["unshare", all]);
    link("ssh", ".ssh");
    assert!(f.err(&["share", all]).contains("cannot be shared"));
    link("claude", ".claude");
    fs::create_dir(dotfiles.join("claude")).unwrap();
    let claude = format!("{all}/claude");
    assert!(f.err(&["share", &claude]).contains("cannot be shared"));
}

#[test]
fn failures_leave_no_half_made_copy_stopped_work_or_silent_service() {
    let f = Fixture::new();
    f.ok(&["--agent", "opencode"]);
    fs::write(f.env_dir().join("baselines"), "in the way").unwrap();
    f.err(&["--safe", "--yes", &f.work("lib")]);
    assert_eq!(config(&f.env_dir())["projects"], serde_json::json!([]));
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
        let refused = f.err(&["share", path.to_str().unwrap()]);
        assert!(refused.contains("cannot be shared"), "{dir}: {refused}");
    }
    for dir in [".claude/skills", ".local/share/tool"] {
        let path = f.home.join(dir);
        fs::create_dir_all(&path).unwrap();
        f.ok(&["share", path.to_str().unwrap(), "-y"]);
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
            .contains("dst=/workspace/lib,nosuid,nodev,readonly")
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
    // A restart would apply the waiting change too, so without a terminal it waits.
    let waits = f.ok(&["unshare", &lib]);
    assert!(
        waits.contains("Other changes are waiting") && waits.contains("Not in effect yet"),
        "{waits}"
    );
    assert!(f.read("create-args").contains("dst=/workspace/lib"));
    f.ok(&["reload", "-y"]);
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
    for start in ["login", "list", "config", "doctor"] {
        assert!(short.contains(&format!("\n  {start} ")), "{start}: {short}");
    }
    assert!(short.lines().count() < 32, "{short}");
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
fn keep_running_opens_agents_so_that_they_outlive_the_terminal() {
    let f = Fixture::new();
    f.init();
    let app = f.work("app");
    let kept = |calls: &str| calls.contains(" dungeon-session claude /workspace/app\n");
    let direct = |calls: &str, agent| opened(calls, "/workspace/app", "dungeon-default", agent);
    f.ok(&["--agent", "claude", &app]);
    let calls = f.take_calls();
    assert!(direct(&calls, "claude") && !kept(&calls), "{calls}");
    assert!(f.ok(&["config"]).contains("only OpenCode keeps working"));

    let text = fs::read_to_string(f.settings()).unwrap();
    fs::write(f.settings(), format!("keep_running = true\n{text}")).unwrap();
    assert!(f.ok(&["config"]).contains("agents keep working"));
    f.take_calls();
    f.ok(&[]);
    let calls = f.take_calls();
    assert!(kept(&calls) && !direct(&calls, "claude"), "{calls}");
    assert!(!calls.lines().any(|l| l.starts_with("rm ")), "{calls}");
    f.ok(&["--agent", "opencode"]);
    assert!(direct(&f.take_calls(), "opencode"));
    f.ok(&["run", "claude"]);
    assert!(!kept(&f.take_calls()));
    // It opens in the only shared folder, but not in that folder's session.
    f.run_in(&[], "work/lib", &[]);
    assert!(direct(&f.take_calls(), "claude"));

    fs::write(f.fake.join("sessions"), "tmux claude-0f:/src/a:b\n").unwrap();
    let refused = f.err(&["stop"]);
    assert!(
        refused.contains("- Claude Code in /src/a:b (keeps"),
        "{refused}"
    );
    assert!(!f.take_calls().contains("stop --time"));
    let deleted = f.ok(&["destroy", "--yes"]);
    assert!(deleted.contains("- Claude Code in /src/a:b"), "{deleted}");
}

/// Run a shell command on a terminal, with `"$D"` as this program.
fn on_terminal(f: &Fixture, cwd: &str, shell: &str, answer: &str) -> String {
    use std::io::Write;
    let mut child = std::process::Command::new("/usr/bin/script")
        .args(["-qec", shell, "/dev/null"])
        .env_clear()
        .envs([("HOME", &f.home), ("FAKE", &f.fake), ("PATH", &f.tools)])
        .envs([("D", env!("CARGO_BIN_EXE_dungeon")), ("SHELL", "/bin/sh")])
        .current_dir(f.root.join(cwd))
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(answer.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
#[cfg_attr(target_os = "macos", ignore = "macOS is not a supported host")]
fn a_declined_restart_never_opens_the_files_of_another_folder() {
    let f = Fixture::new();
    for dir in ["work/a/app/sub", "work/b/app"] {
        fs::create_dir_all(f.root.join(dir)).unwrap();
    }
    let (a, b) = (f.work("a/app"), f.work("b/app"));
    let decline = |cwd: &str| {
        f.take_calls();
        let said = on_terminal(&f, cwd, "\"$D\" --agent claude --auth skip", "n\n");
        assert!(said.contains("Type y"), "{said}");
        (said, f.take_calls())
    };
    let at = |calls: &str, dir: &str| opened(calls, dir, "dungeon-default", "claude");
    f.ok(&["--agent", "claude", "--auth", "skip", "--yes", &a]);
    let config = f.env_dir().join("config.json");
    let edit = |from: &str, to: &str| {
        let text = fs::read_to_string(&config).unwrap();
        assert!(text.contains(from), "{text}");
        fs::write(&config, text.replace(from, to)).unwrap();
    };
    edit(
        "\"schema\": 3,",
        "\"schema\": 3, \"connect_offered\": true,",
    );

    // Only the access changed, or a folder inside the shared one is shared instead.
    edit("\"live\"", "\"readonly\"");
    assert!(at(&decline("work/a/app").1, "/workspace/app"));
    assert!(at(&decline("work/a/app/sub").1, "/workspace/app/sub"));
    edit("a/app\"", "a/app/sub\"");
    assert!(at(&decline("work/a/app/sub").1, "/workspace/app/sub"));

    // `/workspace/app` is to be another folder.
    edit(&format!("{a}/sub"), &b);
    let (said, calls) = decline("work/b/app");
    assert!(
        said.contains("b/app is not in the running dungeon yet"),
        "{said}"
    );
    assert!(!calls.contains("--workdir /workspace/app"), "{calls}");
    fs::remove_file(f.env_dir().join("created.json")).unwrap();
    assert!(at(&decline("work/b/app").1, "/workspace/app"));
}

#[test]
#[cfg_attr(target_os = "macos", ignore = "macOS is not a supported host")]
fn a_folder_that_is_gone_has_no_session_to_return_to() {
    let f = Fixture::new();
    f.init();
    f.ok(&["--agent", "claude"]);
    let text = fs::read_to_string(f.settings()).unwrap();
    fs::write(f.settings(), format!("keep_running = true\n{text}")).unwrap();
    f.take_calls();
    fs::create_dir(f.root.join("gone")).unwrap();
    let gone = "rm -r ../gone; \"$D\" --yes --auth skip";
    let said = on_terminal(&f, "gone", gone, "");
    let calls = f.take_calls();
    assert!(calls.contains("dungeon-default claude"), "{said}{calls}");
    assert!(!calls.contains("dungeon-session"), "{calls}");
}

#[test]
fn config_shows_and_changes_the_default_agent_and_moves_older_files() {
    let f = Fixture::new();
    assert!(f.ok(&["config"]).contains("not chosen yet"));
    assert!(!f.settings().exists(), "looking writes nothing");
    fs::create_dir_all(f.defaults().parent().unwrap()).unwrap();
    let (app, lib) = (f.work("app"), f.work("lib"));
    let old = serde_json::json!({
        "harness": "opencode", "start_at_boot": false, "connect": "attach",
        "dungeon": "main", "harnesses": ["codex"], "image": "localhost/a:1",
        "projects": { app.as_str(): {"dungeon": "work"}, lib.as_str(): {"harness": "claude"} }
    });
    fs::write(f.defaults(), old.to_string()).unwrap();
    assert!(f.ok(&["config"]).contains("moved from defaults.json"));
    assert!(!f.defaults().exists());
    assert!(f.defaults().with_extension("json.old").exists());
    let saved = fs::read_to_string(f.settings()).unwrap();
    for line in [
        "agent = \"opencode\"",
        "agents = [\"codex\"]",
        "default_dungeon = \"main\"",
        "image = \"localhost/a:1\"",
        "\"~/app\".dungeon = \"work\"",
        "\"~/lib\".agent = \"claude\"",
    ] {
        let line = line.replace("~/app", &app).replace("~/lib", &lib);
        assert!(saved.lines().any(|l| l == line), "{line}: {saved}");
    }
    let mode = fs::metadata(f.settings()).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);

    f.ok(&["config", "agent", "claude"]);
    let now = f.ok(&["config"]);
    assert!(
        now.contains("dungeons can reach the internet, your local network and this computer")
            && now.contains("Limits   none"),
        "{now}"
    );
    assert!(
        now.contains("Claude Code") && !now.contains("moved"),
        "{now}"
    );
}

#[test]
fn settings_for_every_dungeon_apply_after_a_reload_and_one_dungeon_can_differ() {
    let f = Fixture::new();
    f.init();
    f.ok(&["up"]);
    let agents = "agent = \"claude\"\n";
    let all = "[network]\nlocal_network = false\nblock = [\"203.0.113.0/24\"]\n\
               [limits]\npids_limit = 4096\n";
    f.set(&format!("{agents}{all}"));
    let status = f.ok(&["status"]);
    assert!(status.contains("After a restart"), "{status}");
    assert!(!f.read("create-args").contains("--pids-limit"));
    f.ok(&["reload", "-y"]);
    assert!(f.read("create-args").contains("--pids-limit=4096"));
    let shown = f.ok(&["network"]);
    assert!(
        shown.contains("local-network  off (every dungeon)")
            && shown.contains("block          203.0.113.0/24 (every dungeon)"),
        "{shown}"
    );

    // One dungeon opts out; the file keeps the rest as it was.
    f.ok(&["network", "--local-network", "on"]);
    let shown = f.ok(&["network"]);
    assert!(
        shown.contains("local-network  on (this dungeon)"),
        "{shown}"
    );
    let text = fs::read_to_string(f.settings()).unwrap();
    assert!(text.starts_with(&format!("{agents}{all}")), "{text}");
    // A command for one dungeon does not pretend to change what all of them have.
    for change in ["--allow", "--remove"] {
        let said = f.err(&["network", change, "203.0.113.0/24"]);
        assert!(said.contains("for every dungeon"), "{said}");
    }

    f.ok(&["destroy", "--yes"]);
    let text = fs::read_to_string(f.settings()).unwrap();
    assert!(!text.contains("[dungeon"), "{text}");
}

#[test]
fn a_settings_file_that_cannot_be_trusted_stops_commands_but_not_its_editor() {
    let f = Fixture::new();
    f.init();
    f.set("[network]\ninternt = false\n");
    let said = f.err(&["up"]);
    assert!(
        said.contains("internt") && said.contains("dungeon config edit"),
        "{said}"
    );
    assert!(f.read("create-args").is_empty());
    // No terminal here, so it says where the file is.
    let shown = f.ok(&["config", "edit"]);
    assert_eq!(shown.trim_end(), f.settings().display().to_string());

    // A shared folder's file would let an agent choose its own limits.
    let target = Path::new(&f.work("app")).join("config.toml");
    fs::write(&target, "").unwrap();
    fs::remove_file(f.settings()).unwrap();
    std::os::unix::fs::symlink(&target, f.settings()).unwrap();
    assert!(f.err(&["up"]).contains("does not follow links"));
}

#[test]
fn no_other_command_applies_looser_limits_unseen() {
    let f = Fixture::new();
    f.set("agent = \"claude\"\n[limits]\npids_limit = 4096\n");
    f.ok(&["-d", "default", "--yes"]);
    let (app, lib) = (f.work("app"), f.work("lib"));
    f.set("agent = \"claude\"\n");
    let limited = || f.read("create-args").contains("--pids-limit=4096");
    for change in [
        vec!["share", app.as_str(), "-y"],
        vec!["unshare", app.as_str()],
        vec!["network", "--localhost", "off"],
    ] {
        let said = f.ok(&change);
        assert!(limited(), "{change:?}: {said}");
    }
    // Opening an agent shows them first; --yes accepts what it shows.
    let said = f.ok(&["--yes", &lib]);
    assert!(
        said.contains("Other changes are waiting") && said.contains("pids-limit"),
        "{said}"
    );
    assert!(!limited() && f.read("create-args").contains("dst=/workspace/lib"));
}

#[test]
fn a_restart_does_not_undo_limits_set_while_it_was_prepared() {
    let f = Fixture::new();
    f.init();
    f.ok(&["up"]);
    let (lib, file) = (f.work("lib"), f.settings());
    let tighten = format!(
        "printf '[limits]\\npids_limit = 4096\\n' > '{}'",
        file.display()
    );
    for change in [vec!["share", lib.as_str(), "-y"], vec!["reload", "-y"]] {
        f.set("");
        fs::write(f.fake.join("meanwhile"), &tighten).unwrap();
        f.take_calls();
        let said = f.err(&change);
        assert!(said.contains("changed while this command ran"), "{said}");
        assert!(!f.take_calls().contains("rm dungeon-default"));
        fs::remove_file(f.fake.join("meanwhile")).unwrap();
    }
    f.ok(&["reload", "-y"]);
    let args = f.read("create-args");
    assert!(args.contains("--pids-limit=4096") && args.contains("dst=/workspace/lib"));

    // More detail does not replace the plain words.
    f.set("[network]\ninternet = false\n");
    let said = f.ok(&["--verbose", "reload", "-y"]);
    assert!(
        said.contains("It can reach your local network") && said.contains("+ --network="),
        "{said}"
    );
}

#[test]
fn a_prompt_left_open_does_not_undo_what_another_terminal_changed() {
    let f = Fixture::new();
    f.init();
    f.ok(&["up"]);
    let (app, lib) = (f.work("app"), f.work("lib"));
    // While this one asks about `lib`, another stops sharing `app`.
    let file = f.env_dir().join("config.json");
    let mut other = config(&f.env_dir());
    other["projects"] = serde_json::json!([]);
    let (new, done) = (f.fake.join("other.json"), f.fake.join("other.done"));
    fs::write(&new, other.to_string()).unwrap();
    let change = format!(
        "[ -e '{done}' ] || {{ cat '{new}' > '{file}'; : > '{done}'; }}",
        done = done.display(),
        new = new.display(),
        file = file.display()
    );
    fs::write(f.fake.join("meanwhile"), change).unwrap();
    let said = f.ok(&["--agent", "claude", "--yes", &lib]);
    assert!(done.exists());
    let projects = config(&f.env_dir())["projects"].to_string();
    assert!(
        projects.contains(&lib) && !projects.contains(&app),
        "{projects}"
    );
    // The restart applies both, so it shows both.
    assert!(said.contains("app is no longer shared"), "{said}");
    let args = f.read("create-args");
    assert!(args.contains("dst=/workspace/lib") && !args.contains("dst=/workspace/app"));
}

#[test]
fn work_that_starts_after_the_answer_is_not_stopped() {
    let f = Fixture::new();
    f.init();
    f.ok(&["up"]);
    // Nothing runs when it asks; something does when it is about to restart.
    let (asked, sessions) = (f.fake.join("asked"), f.fake.join("sessions"));
    let change = format!(
        "if [ -e '{asked}' ]; then echo '143 0 pts/0 01:02 claude' > '{sessions}'; fi; : > '{asked}'",
        asked = asked.display(),
        sessions = sessions.display()
    );
    fs::write(f.fake.join("meanwhile"), change).unwrap();
    f.take_calls();
    let said = f.err(&["--agent", "claude", "--yes", &f.work("lib")]);
    assert!(said.contains("work is still running"), "{said}");
    assert!(!f.take_calls().contains("rm dungeon-default"));
}

#[test]
fn a_command_does_not_change_a_new_dungeon_of_the_same_name() {
    let f = Fixture::new();
    f.init();
    f.ok(&["up"]);
    let (dir, old) = (f.env_dir(), f.fake.join("old"));
    let config = dir.join("config.json");
    let before = fs::read_to_string(&config).unwrap();
    let change = format!(
        "[ -e '{old}' ] || {{ /usr/bin/mv '{dir}' '{old}'; /usr/bin/mkdir '{dir}'; cat '{old}/config.json' > '{config}'; }}",
        old = old.display(),
        dir = dir.display(),
        config = config.display()
    );
    fs::write(f.fake.join("meanwhile"), change).unwrap();
    let said = f.err(&["--agent", "claude", "--yes", &f.work("lib")]);
    assert!(said.contains("saved nothing"), "{said}");
    assert_eq!(fs::read_to_string(&config).unwrap(), before);
}

#[test]
fn settings_are_checked_and_kept_whatever_way_a_dungeon_is_chosen() {
    let f = Fixture::new();
    f.set("[limit]\n");
    let out = f.run_in(&["list"], "work/app", &[("DUNGEON_ENV", "x")]);
    assert!(!out.status.success());

    // Not text at all: the editor still has to open it.
    fs::write(f.settings(), b"agent = \"\xff\"\n").unwrap();
    assert!(f.err(&["list"]).contains("config.toml"));
    f.ok(&["config", "edit"]);

    // Commands at the same time do not undo each other's changes.
    f.set("");
    let ranges: Vec<String> = (1..9).map(|n| format!("10.0.0.{n}")).collect();
    std::thread::scope(|scope| {
        for (n, range) in ranges.iter().enumerate() {
            let (f, name) = (&f, format!("d{n}"));
            scope.spawn(move || f.ok(&["-d", &name, "network", "--block", range]));
        }
    });
    let text = fs::read_to_string(f.settings()).unwrap();
    for range in &ranges {
        assert!(text.contains(&format!("block = [\"{range}\"]")), "{text}");
    }

    // An unrelated change leaves an empty list and its explanation alone.
    let kept = "[dungeon.d0.network]\n# until the printer is approved\nallow = [] # reviewed\n";
    f.set(kept);
    f.ok(&["-d", "d0", "network", "--localhost", "off"]);
    let text = fs::read_to_string(f.settings()).unwrap();
    assert!(text.starts_with(kept), "{text}");
    f.ok(&["-d", "d0", "network", "--reset"]);
    let text = fs::read_to_string(f.settings()).unwrap();
    assert!(!text.contains("d0"), "{text}");
}

#[test]
fn config_edit_makes_a_file_that_explains_itself_and_changes_nothing() {
    let f = Fixture::new();
    f.init();
    f.ok(&["up"]);
    f.ok(&["config", "edit"]);
    let text = fs::read_to_string(f.settings()).unwrap();
    assert!(text.contains("[network]") && text.contains("[limits]"));
    assert_eq!(f.ok(&["status", "--outdated"]), "");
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
    f.while_busy(&["share", &f.work("lib"), "-y"]);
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
    assert!(f.ok(&["list"]).contains("no dungeons yet"));
    assert!(f.err(&["network"]).contains("Create it with `dungeon`,"));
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
        ("sahre", "share"),
        ("statsu", "status"),
        ("updaet", "update"),
    ] {
        let error = f.err(&[typed]);
        assert!(
            error.contains(&format!("Did you mean `dungeon {meant}`?")),
            "{error}"
        );
    }
    // A command that no longer exists, followed by one that does.
    let gone = f.err(&["project", "list"]);
    assert!(gone.contains("no command or folder \"project\""), "{gone}");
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

#[test]
fn the_computer_is_in_the_ssh_name_without_asking_for_a_restart() {
    let f = Fixture::new();
    f.init();
    f.ok(&["up"]);
    let hostname = ssh_name("default").replace('.', "-");
    assert!(f.read("create-args").lines().any(|line| line == hostname));
    // A dungeon started by an older version, or before the computer was renamed.
    let config = f.env_dir().join("ssh_config");
    let current = fs::read_to_string(&config).unwrap();
    let old = current.replacen(&ssh_name("default"), "dungeon-default.old", 1);
    fs::write(&config, old).unwrap();
    f.take_calls();
    let status = f.ok(&["status"]);
    assert!(status.contains(&ssh_name("default")), "{status}");
    assert!(!status.contains("reload"), "{status}");
    assert_eq!(fs::read_to_string(&config).unwrap(), current);
    f.ok(&["up"]);
    assert!(!f.take_calls().contains("rm dungeon-default"));
}

#[test]
fn mistakes_are_explained_in_plain_words() {
    let f = Fixture::new();
    f.init();
    let error = f.err(&["share", "nowhere"]);
    assert!(error.contains("there is no folder nowhere") && !error.contains("os error"));
    let rsa = f.root.join("mine.pub");
    fs::write(&rsa, "ssh-rsa AAAAB3NzaC1yc2E me\n").unwrap();
    let error = f.err(&["key", "--add", &rsa.display().to_string()]);
    assert!(error.contains("is an RSA key"), "{error}");
}

#[test]
fn an_upgrade_removes_the_image_it_replaced() {
    let f = Fixture::new();
    f.init();
    f.ok(&["up"]);
    f.take_calls();
    f.ok(&["reload"]);
    assert!(!f.take_calls().contains("image prune"));
    let made = f.env_dir().join("created.json");
    let mut record: serde_json::Value = serde_json::from_slice(&fs::read(&made).unwrap()).unwrap();
    *record["args"].as_array_mut().unwrap().last_mut().unwrap() =
        "localhost/dungeon-guest:0.0.1-u1-g1-old".into();
    fs::write(&made, record.to_string()).unwrap();
    f.ok(&["reload"]);
    let calls = f.take_calls();
    let at = |verb: &str| calls.lines().position(|l| l.starts_with(verb)).unwrap();
    assert!(at("rm ") < at("image prune"), "{calls}");
    // Dungeon 0.4.0 kept no record.
    fs::remove_file(&made).unwrap();
    f.ok(&["reload"]);
    assert!(f.take_calls().contains("image prune"));
}

/// A shared repository with a link, and Git where Dungeon and the fake guest find it.
fn repository(f: &Fixture) -> std::path::PathBuf {
    for tool in ["git", "sh", "wc", "xargs"] {
        std::os::unix::fs::symlink(Path::new("/usr/bin").join(tool), f.tools.join(tool)).unwrap();
    }
    let host = f.root.join("work/lib");
    fs::write(host.join("main.rs"), "one\n").unwrap();
    std::os::unix::fs::symlink("main.rs", host.join("link")).unwrap();
    git(&host, &["init", "-q", "-b", "main"]);
    git(&host, &["add", "-A"]);
    git(&host, &["commit", "-qm", "base"]);
    host
}

fn git(dir: &Path, args: &[&str]) -> String {
    let who = ["GIT_AUTHOR_NAME", "GIT_COMMITTER_NAME"].map(|k| (k, "t"));
    let mail = ["GIT_AUTHOR_EMAIL", "GIT_COMMITTER_EMAIL"].map(|k| (k, "t@example.invalid"));
    let out = std::process::Command::new("/usr/bin/git")
        .args(args)
        .current_dir(dir)
        .env_clear()
        .envs(who)
        .envs(mail)
        .envs([("GIT_CONFIG_GLOBAL", "/dev/null"), ("PATH", "/usr/bin")])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().into()
}

#[test]
#[cfg_attr(target_os = "macos", ignore = "macOS is not a supported host")]
fn commits_in_a_safe_copy_become_a_branch_and_do_not_delete_what_was_left_out() {
    let f = Fixture::new();
    let host = repository(&f);
    f.ok(&["--agent", "codex", "--safe", &f.work("lib"), "--yes"]);
    let copy = f.env_dir().join("copies/lib");
    assert!(!copy.join("link").exists());
    assert_eq!(git(&copy, &["status", "--porcelain"]), "");

    let commit = |text: &str, subject: &str| {
        fs::write(copy.join("main.rs"), text).unwrap();
        git(&copy, &["add", "-A"]);
        git(&copy, &["commit", "-qm", subject]);
    };
    commit("two\n", "Agent \u{1b}[31mchange");
    fs::write(copy.join("later.txt"), "x").unwrap();
    let shown = f.ok(&["diff"]);
    assert!(
        shown.contains("1 commit:") && shown.contains("Agent ") && !shown.contains('\u{1b}'),
        "{shown}"
    );

    let said = on_terminal(&f, "work/lib", "\"$D\" apply", "y\n");
    assert!(
        said.contains("has 1 commit from the safe copy")
            && said.contains("1 file in the copy also changed"),
        "{said}"
    );
    let changed = ["show", "--format=", "--name-only", "dungeon/lib"];
    assert_eq!(git(&host, &changed), "main.rs");
    assert_eq!(git(&host, &["status", "--porcelain"]), "");
    assert_eq!(git(&host, &["branch", "--show-current"]), "main");
    assert_eq!(fs::read_to_string(host.join("main.rs")).unwrap(), "one\n");

    // Only the next commit is offered, and it goes on the same branch.
    commit("three\n", "Second");
    let said = on_terminal(&f, "work/lib", "\"$D\" apply", "y\n");
    assert!(
        said.contains("1 commit:") && said.contains("Second"),
        "{said}"
    );
    assert_eq!(
        git(&host, &["rev-list", "--count", "main..dungeon/lib"]),
        "2"
    );

    // Deleting the branch without merging it does not stop later offers.
    git(&host, &["branch", "-qD", "dungeon/lib"]);
    commit("four\n", "Third");
    let said = on_terminal(&f, "work/lib", "\"$D\" apply", "y\n");
    assert!(said.contains("has 3 commits"), "{said}");

    assert!(!f.env_dir().join("commits.pack").exists());

    git(&host, &["merge", "-q", "dungeon/lib"]);
    git(&host, &["branch", "-qd", "dungeon/lib"]);
    assert!(host.join("link").is_symlink());
    assert!(!f.ok(&["diff"]).contains("commit"));
    f.ok(&["discard", "lib", "--yes"]);
    assert!(!f.env_dir().join("baselines/lib.start").exists());
}

/// Git takes a file that is not a bundle for the path of a repository.
#[test]
#[cfg_attr(target_os = "macos", ignore = "macOS is not a supported host")]
fn a_dungeon_cannot_point_the_users_git_at_another_repository() {
    let f = Fixture::new();
    let host = repository(&f);
    f.ok(&["--agent", "codex", "--safe", &f.work("lib"), "--yes"]);
    let copy = f.env_dir().join("copies/lib");
    fs::write(copy.join("main.rs"), "two\n").unwrap();
    git(&copy, &["commit", "-qam", "Agent"]);
    let gitfile = format!("gitdir: {}\n", copy.join(".git").display());
    fs::write(f.fake.join("pack"), gitfile).unwrap();
    let said = on_terminal(&f, "work/lib", "\"$D\" apply", "y\n");
    assert!(
        said.contains("could not pack") && !said.contains("guest noise"),
        "{said}"
    );
    assert_eq!(git(&host, &["branch", "--list", "dungeon/*"]), "");
}

/// What the agent or the user deleted is not something Dungeon left out.
#[test]
#[cfg_attr(target_os = "macos", ignore = "macOS is not a supported host")]
fn git_in_a_safe_copy_still_shows_real_deletions() {
    let f = Fixture::new();
    let host = repository(&f);
    fs::write(host.join("old.rs"), "x").unwrap();
    git(&host, &["add", "-A"]);
    git(&host, &["commit", "-qm", "more"]);
    fs::remove_file(host.join("old.rs")).unwrap();
    let open = ["--agent", "codex", "--safe", &f.work("lib"), "--yes"];
    f.ok(&open);
    let copy = f.env_dir().join("copies/lib");
    fs::remove_file(copy.join("main.rs")).unwrap();
    f.ok(&open);
    assert_eq!(
        git(&copy, &["status", "--porcelain"]),
        "D main.rs\n D old.rs"
    );

    f.ok(&["stop"]);
    assert!(f.ok(&["diff"]).contains("did not look for commits"));
}

#[test]
#[cfg_attr(target_os = "macos", ignore = "macOS is not a supported host")]
fn a_branch_with_other_commits_is_kept_and_declining_offers_the_files() {
    let f = Fixture::new();
    let host = repository(&f);
    f.ok(&["--agent", "codex", "--safe", &f.work("lib"), "--yes"]);
    let copy = f.env_dir().join("copies/lib");
    fs::write(copy.join("main.rs"), "two\n").unwrap();
    git(&copy, &["commit", "-qam", "Agent"]);
    git(&host, &["switch", "-qc", "dungeon/lib"]);
    git(&host, &["commit", "-q", "--allow-empty", "-m", "Mine"]);
    let mine = git(&host, &["rev-parse", "HEAD"]);
    git(&host, &["switch", "-q", "main"]);

    let said = on_terminal(&f, "work/lib", "\"$D\" apply", "y\n");
    assert!(said.contains("rename it"), "{said}");
    assert_eq!(git(&host, &["rev-parse", "dungeon/lib"]), mine);

    let said = on_terminal(&f, "work/lib", "\"$D\" apply", "n\ny\n");
    assert!(said.contains("Done: 1 file written"), "{said}");
    assert_eq!(fs::read_to_string(host.join("main.rs")).unwrap(), "two\n");
}

#[test]
#[cfg_attr(target_os = "macos", ignore = "macOS is not a supported host")]
fn git_in_a_dungeon_has_the_users_name_unless_turned_off() {
    let f = Fixture::new();
    std::os::unix::fs::symlink("/usr/bin/git", f.tools.join("git")).unwrap();
    let mine = "[user]\n\tname = Ada\n\temail = ada@example.invalid\n[core]\n\tpager = secret\n";
    fs::write(f.home.join(".gitconfig"), mine).unwrap();
    let open = [
        "--agent",
        "claude",
        "--auth",
        "skip",
        "--yes",
        &f.work("app"),
    ];
    f.ok(&open);
    let given = f.read("identity");
    assert!(
        given.contains("name = \"Ada\"") && given.contains("email = \"ada@example.invalid\""),
        "{given}"
    );
    assert!(!given.contains("secret"), "{given}");

    // Without a restart, also when it was there before.
    let text = fs::read_to_string(f.settings()).unwrap();
    fs::write(f.settings(), format!("git_identity = false\n{text}")).unwrap();
    f.take_calls();
    f.ok(&open);
    assert_eq!(f.read("identity"), "");
    assert!(!f.take_calls().lines().any(|l| l.starts_with("rm ")));
}

#[test]
fn commands_in_a_safe_mode_folder_run_in_its_copy() {
    let f = Fixture::new();
    f.init();
    fs::create_dir(f.root.join("work/lib/sub")).unwrap();
    fs::write(f.root.join("work/lib/sub/a"), "").unwrap();
    f.ok(&["--agent", "codex", "--safe", &f.work("lib"), "--yes"]);
    f.take_calls();
    for command in [&["run", "codex"][..], &["exec", "pwd"], &["shell"]] {
        let out = f.run_in(command, "work/lib/sub", &[]);
        assert!(out.status.success(), "{out:?}");
        let calls = f.take_calls();
        assert!(calls.contains("--workdir /workspace/lib/sub "), "{calls}");
    }
}

#[test]
fn another_program_gets_the_same_questions_and_only_yes_agrees() {
    let f = Fixture::new();
    let lib = f.work("lib");
    f.ok(&["init", "--project", &f.work("app")]);
    let question = |text: &str| -> Vec<serde_json::Value> {
        text.lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .filter(|said: &serde_json::Value| {
                said["ask"] == support::ASK_TOKEN && said["error"].is_null()
            })
            .collect()
    };
    for refusal in ["", "\n", "1 y\n", "yes\nyes\n", "2 yes\n"] {
        let (ok, text) = f.ask_json(&["share", &lib], refusal);
        assert!(!ok, "{refusal:?}: {text}");
        let asked = question(&text);
        assert_eq!(asked.len(), 1, "{text}");
        assert_eq!(asked[0]["kind"], "confirm");
        assert_eq!(asked[0]["action"], "share it");
        assert!(text.contains("Agents edit your real files there"), "{text}");
    }
    assert!(!f.ok(&["list"]).contains("work/lib"));
    let (ok, text) = f.ask_json(&["share", &lib], "1 yes\n");
    assert!(ok && f.ok(&["list"]).contains("work/lib"), "{text}");

    // `--yes` leaves the question about running work, as on a terminal.
    f.ok(&["up"]);
    fs::write(f.fake.join("sessions"), "143 0 pts/0 01:02 claude\n").unwrap();
    let (ok, text) = f.ask_json(&["reload", "--yes"], "\n");
    assert!(!ok && text.contains("cancelled"), "{text}");
    assert_eq!(question(&text)[0]["kind"], "loss");
    let (ok, text) = f.ask_json(&["reload", "--yes"], "1 yes\n");
    assert!(ok, "{text}");

    let (ok, text) = f.ask_json(&["destroy"], "1 y\n");
    assert!(!ok && question(&text)[0]["kind"] == "loss", "{text}");
    assert!(f.ask_json(&["destroy"], "1 yes\n").0);
    let out = f.run(&["--ask", support::ASK_TOKEN]);
    let said: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(said["ask"], support::ASK_TOKEN);
    assert_eq!(said["error"], "opening an agent needs a terminal");
}
