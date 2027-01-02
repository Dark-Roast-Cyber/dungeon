//! What `status --json` and `update --check` tell other programs, against a synthetic
//! engine and `curl`. Nothing here uses the network.
#![cfg(target_os = "linux")]

mod support;

use serde_json::{Value, json};
use std::fs;
use std::process::{Command, Output};
use support::*;

/// Answers as GitHub and npm do, unless a file says otherwise.
const CURL: &str = r#"#!/bin/sh
printf '%s\n' "$*" >> "$FAKE/curl-calls"
[ ! -e "$FAKE/offline" ] || exit 6
case "$*" in
  *api.github.com*) [ ! -e "$FAKE/refused" ] || exit 22
    cat "$FAKE/releases" 2>/dev/null || echo '[{"tag_name":"tui-v9.0.0"},{"tag_name":"v99.1.0"},{"tag_name":"v0.1.0"}]' ;;
  *claude-code*) cat "$FAKE/claude" 2>/dev/null || echo '{"latest":"2.1.10","next":"3.0.0"}' ;;
  *openai*) echo '{"latest":"0.180.0"}' ;;
  *opencode*) echo '{"latest":"2.5.1"}' ;;
esac
"#;

fn parsed(out: &Output) -> Value {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(out.stdout.iter().filter(|b| **b == b'\n').count(), 1);
    serde_json::from_slice(&out.stdout).unwrap()
}

fn status(f: &Fixture) -> Value {
    parsed(&f.run(&["status", "--json"]))
}

fn check(f: &Fixture) -> Value {
    parsed(&f.run(&["update", "--check", "--json"]))
}

#[test]
fn status_json_of_a_running_dungeon() {
    let f = Fixture::new();
    f.init();
    f.ok(&["up"]);
    fs::write(f.fake.join("sessions"), "143 0 pts/0 01:02 claude\n").unwrap();
    let app = f.work("app");
    let seen = status(&f);
    let image = seen["image"]["name"].as_str().unwrap();
    assert!(image.starts_with("localhost/dungeon-guest:"), "{image}");
    let agent = |agent, name, installed, version: Value, signed_in: Value| {
        json!({ "agent": agent, "name": name, "selected": false, "installed": installed,
            "version": version, "signed_in": signed_in })
    };
    assert_eq!(
        seen,
        json!({
            "format": 1, "name": "default", "engine": "podman", "state": "running", "error": null,
            "image": { "name": image, "custom": false, "present": true },
            "restart": { "needed": false, "changes": [], "exact": true },
            "folders": [{ "path": app, "local_path": app, "name": "app", "mode": "live",
                "inside": seen["folders"][0]["inside"], "exists": true,
                "settings_folder": false, "pending": null }],
            "network": { "localhost": true, "local_network": true, "internet": true,
                "allow": [], "block": [], "in_effect": true },
            "limits": { "git_guard": false, "no_nested_containers": false,
                "pids_limit": null, "nesting_blocked": null },
            "agents": [
                agent("opencode", "OpenCode", true, json!("2.5.1"), Value::Null),
                agent("claude", "Claude Code", true, json!("2.1.0"), json!(false)),
                agent("codex", "Codex", false, Value::Null, Value::Null),
            ],
            "running": ["claude (running 01:02)"],
            "opencode": { "mode": "follow", "imported": [], "shared": false, "outdated": false,
                "available": [] },
            "ssh": { "name": ssh_name("default"), "port": 42999, "user": "dungeon",
                "key_file": f.env_dir().join("id_ed25519"), "host_key": "SHA256:synthetic",
                "extra_keys": 0, "reachable": true },
            "problems": [],
        })
    );
    assert!(seen["folders"][0]["inside"].is_string());
}

#[test]
fn status_json_says_which_opencode_settings_there_are_to_copy() {
    let f = Fixture::new();
    f.init();
    f.ok(&["up"]);
    let source = f.home.join(".config/opencode");
    for folder in ["agents", "plugin", "sessions"] {
        fs::create_dir_all(source.join(folder)).unwrap();
    }
    fs::write(source.join("auth.json"), "{}").unwrap();
    std::os::unix::fs::symlink("agents", source.join("skills")).unwrap();
    assert_eq!(
        status(&f)["opencode"]["available"],
        json!(["agents", "plugin"])
    );
    // Those from npm are only named in this file, and nothing else of it is told.
    let text = r#"{"key": "SECRET", "plugins": ["other"]}"#;
    fs::write(source.join("opencode.json"), text).unwrap();
    assert_eq!(
        status(&f)["opencode"]["available"],
        json!(["opencode.json", "agents", "plugin", "plugins"])
    );
    // All that are copied unasked are followed from then on, also if they are named.
    f.ok(&["import", "opencode", "--yes", "--", "agents"]);
    let seen = status(&f);
    assert_eq!(seen["opencode"]["imported"], json!(["agents"]));
    assert_eq!(seen["opencode"]["mode"], "follow");
}

#[test]
fn status_json_lists_running_work_before_it_runs_anything_itself() {
    let f = Fixture::new();
    f.init();
    f.ok(&["up"]);
    fs::remove_file(f.fake.join("calls")).unwrap();
    status(&f);
    let calls = f.read("calls");
    let first = calls
        .lines()
        .find(|call| call.starts_with("exec "))
        .unwrap();
    assert!(first.contains(r#"echo "self $$""#), "{calls}");
}

#[test]
fn status_json_names_waiting_changes_and_limits_that_are_not_in_effect() {
    let f = Fixture::new();
    f.init();
    f.ok(&["up"]);
    f.ok(&[
        "--safe",
        "--agent",
        "claude",
        "--auth",
        "skip",
        "--yes",
        &f.work("lib"),
    ]);
    fs::write(f.env_dir().join("copies/lib/new"), "x").unwrap();
    fs::write(
        f.home.join(".config/dungeon/config.toml"),
        "[network]\nlocalhost = false\n[limits]\nno_nested_containers = true\n",
    )
    .unwrap();
    fs::write(f.fake.join("nesting-works"), "").unwrap();
    let seen = status(&f);
    assert_eq!(seen["folders"][1]["mode"], "copy");
    assert_eq!(seen["folders"][1]["pending"], 1);
    assert_eq!(seen["restart"]["needed"], true);
    assert_eq!(seen["restart"]["exact"], true);
    let changes = seen["restart"]["changes"].to_string();
    assert!(changes.contains("but not this computer"), "{changes}");
    assert_eq!(seen["network"]["in_effect"], false);
    assert_eq!(seen["limits"]["nesting_blocked"], false);

    // Made before Dungeon kept a record.
    fs::remove_file(f.env_dir().join("created.json")).unwrap();
    let restart = json!({ "needed": true, "changes": [], "exact": false });
    assert_eq!(status(&f)["restart"], restart);

    // One thing that cannot be told leaves the rest.
    fs::remove_dir_all(f.env_dir().join("copies/lib")).unwrap();
    let seen = status(&f);
    assert_eq!(seen["state"], "running");
    assert_eq!(seen["restart"]["needed"], Value::Null);
    assert_eq!(seen["folders"][1]["exists"], false);
    assert_eq!(seen["agents"][1]["version"], "2.1.0");
    let problems = seen["problems"].to_string();
    assert!(problems.contains("safe copy lib is missing"), "{problems}");
}

#[test]
fn status_json_without_a_dungeon_or_an_engine_says_why() {
    let f = Fixture::new();
    let seen = parsed(&f.run(&["-d", "gone", "status", "--json"]));
    assert_eq!(seen["name"], "gone");
    assert!(seen["state"].is_null());
    assert!(seen["error"].as_str().unwrap().contains("does not exist"));
    assert_eq!(seen["agents"].as_array().unwrap().len(), 3);

    f.init();
    let seen = status(&f);
    assert_eq!(seen["state"], "not started yet");
    assert_eq!(seen["restart"]["needed"], false);
    assert_eq!(seen["running"], json!([]));
    for (part, unknown) in [("network", "in_effect"), ("ssh", "reachable")] {
        assert!(seen[part][unknown].is_null(), "{unknown}");
    }

    fs::write(f.fake.join("podman-down"), "").unwrap();
    let seen = status(&f);
    assert!(seen["state"].is_null() && seen["running"].is_null());
    let error = seen["error"].as_str().unwrap();
    assert!(error.contains("podman does not work here"), "{error}");
    assert_eq!(seen["folders"][0]["name"], "app");

    for more in ["-v", "--outdated"] {
        let error = f.err(&["status", "--json", more]);
        assert!(error.contains("cannot be used with"), "{error}");
    }
}

#[test]
fn list_json_names_the_dungeon_used_outside_shared_folders() {
    let f = Fixture::new();
    let usual = |vars: &[(&str, &str)]| {
        let list = parsed(&f.run_in(&["list", "--json"], "work/app", vars));
        let list = list.as_array().unwrap().iter();
        list.filter(|d| d["default"] == true)
            .map(|d| d["name"].as_str().unwrap().to_string())
            .collect::<Vec<_>>()
    };
    // The only one there is.
    f.ok(&[
        "-d",
        "one",
        "init",
        "--project",
        &f.work("app"),
        "--ssh-port",
        "42998",
    ]);
    assert_eq!(usual(&[]), ["one"]);
    f.ok(&["-d", "two", "init", "--ssh-port", "42999"]);
    assert!(usual(&[]).is_empty());
    f.ok(&["config", "default", "two"]);
    assert_eq!(usual(&[]), ["two"], "not the one that shares this folder");
    assert_eq!(usual(&[("DUNGEON_ENV", "one")]), ["one"]);
}

#[test]
fn an_engine_that_hangs_is_waited_for_once() {
    let f = Fixture::new();
    for (name, port) in [
        ("a", "42996"),
        ("b", "42997"),
        ("c", "42998"),
        ("d", "42999"),
    ] {
        f.ok(&["-d", name, "init", "--ssh-port", port]);
    }
    std::os::unix::fs::symlink("/usr/bin/sleep", f.tools.join("sleep")).unwrap();
    f.tool("podman", "#!/bin/sh\nsleep 2\nexit 125\n");
    for args in [
        &["list", "--json"][..],
        &["list"],
        &["update", "--check", "--json"],
    ] {
        let start = std::time::Instant::now();
        assert!(f.run(args).status.success());
        // Two calls each: `inspect`, and the list that confirms it.
        let took = start.elapsed().as_secs();
        assert!((4..8).contains(&took), "{args:?}: {took}");
    }
}

#[test]
fn update_check_compares_everything_and_changes_nothing() {
    let f = Fixture::new();
    f.tool("curl", CURL);
    f.init();
    f.ok(&["up"]);
    fs::remove_file(f.fake.join("calls")).unwrap();
    let before = fs::read(f.env_dir().join("config.json")).unwrap();
    let seen = check(&f);
    assert_eq!(
        seen,
        json!({
            "format": 1,
            "self": { "installed": env!("CARGO_PKG_VERSION"), "newest": "99.1.0",
                "available": true, "install": "other", "can_update": false,
                "notes": "https://github.com/Dark-Roast-Cyber/dungeon/releases/tag/v99.1.0",
                "error": null },
            "agents": {
                "claude": { "newest": "2.1.10", "error": null },
                "codex": { "newest": "0.180.0", "error": null },
                "opencode": { "newest": "2.5.1", "error": null },
            },
            "dungeons": [{ "name": "default", "state": "running",
                "agents": [
                    { "agent": "opencode", "installed": "2.5.1", "available": false },
                    { "agent": "claude", "installed": "2.1.0", "available": true },
                ],
                "image_built": "2026-12-30T15:54:45.5Z", "restart_needed": false, "error": null }],
        })
    );
    let text = f.ok(&["update", "--check"]);
    for part in [
        "99.1.0 is available",
        "Claude Code 2.1.0 (2.1.10 is available)",
        "`dungeon update agent claude`",
        "image built on 2026-12-30",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
    assert_eq!(fs::read(f.env_dir().join("config.json")).unwrap(), before);
    for call in f.read("calls").lines() {
        let changes = [
            "create ", "start ", "stop ", "rm ", "build ", "pull ", "run ", "volume ", "network ",
        ];
        assert!(!changes.iter().any(|c| call.starts_with(c)), "{call}");
    }
    for call in f.read("curl-calls").lines() {
        assert!(call.starts_with("-fsSL --proto =https --tlsv1.2 --max-time 15 https://"));
        assert!(!call.contains("default") && !call.contains("app"), "{call}");
    }

    // A stopped dungeon has the agents chosen for it, in versions nobody can tell.
    f.ok(&["--agent", "claude", "--auth", "skip", "--yes"]);
    f.ok(&["stop"]);
    let seen = check(&f);
    let chosen = json!([{ "agent": "claude", "installed": null, "available": null }]);
    assert_eq!(seen["dungeons"][0]["agents"], chosen);
}

#[test]
fn update_check_trusts_no_answer_and_loses_only_what_failed() {
    let f = Fixture::new();
    f.tool("curl", CURL);
    f.init();
    fs::write(f.fake.join("refused"), "").unwrap();
    fs::write(f.fake.join("claude"), r#"{"latest":"9.9.9$(id)"}"#).unwrap();
    let seen = check(&f);
    let error = seen["self"]["error"].as_str().unwrap();
    assert!(error.contains("GitHub refused"), "{error}");
    for unknown in ["newest", "available", "notes"] {
        assert!(seen["self"][unknown].is_null(), "{unknown}");
    }
    assert!(seen["agents"]["claude"]["newest"].is_null());
    assert!(seen["agents"]["claude"]["error"].is_string());
    assert_eq!(seen["agents"]["codex"]["newest"], "0.180.0");

    fs::remove_file(f.fake.join("refused")).unwrap();
    for releases in [
        "{}",
        "[]",
        "nonsense",
        r#"[{"tag_name":"v1.2.3-rc1"},{"tag_name":7}]"#,
    ] {
        fs::write(f.fake.join("releases"), releases).unwrap();
        let seen = check(&f);
        assert!(seen["self"]["newest"].is_null(), "{releases}");
        assert!(seen["self"]["error"].is_string(), "{releases}");
    }

    fs::write(f.fake.join("offline"), "").unwrap();
    let text = f.ok(&["update", "--check"]);
    assert!(text.contains("npm could not be reached"), "{text}");
    assert_eq!(text.matches("npm could not").count(), 1, "{text}");
    fs::remove_file(f.tools.join("curl")).unwrap();
    assert!(f.ok(&["update", "--check"]).contains("curl is needed"));

    for args in [&["--check", "-y"][..], &["--check", "self"], &["--json"]] {
        f.err(&[&["update"], args].concat());
    }
}

#[test]
fn update_check_says_how_this_dungeon_was_installed() {
    let f = Fixture::new();
    f.tool("curl", CURL);
    let bin = f.home.join(".local/bin");
    fs::create_dir_all(&bin).unwrap();
    let program = bin.join("dungeon");
    // Another process writes it: see `write_script`.
    let copied = Command::new("/bin/cp")
        .args([env!("CARGO_BIN_EXE_dungeon").as_ref(), program.as_os_str()])
        .status();
    assert!(copied.unwrap().success());
    let run = |json: bool| {
        let args = ["update", "--check", "--json"];
        Command::new(&program)
            .args(&args[..if json { 3 } else { 2 }])
            .env_clear()
            .envs([("HOME", &f.home), ("FAKE", &f.fake), ("PATH", &f.tools)])
            .output()
            .unwrap()
    };
    let text = || String::from_utf8(run(false).stdout).unwrap();
    if cfg!(target_arch = "x86_64") {
        let own = parsed(&run(true))["self"].clone();
        assert_eq!(
            (&own["install"], &own["can_update"]),
            (&json!("release"), &json!(true))
        );
        assert!(text().contains("Update it with `dungeon update self`"));
    }
    fs::write(bin.join("dungeon.source"), "/src/dungeon").unwrap();
    let own = parsed(&run(true))["self"].clone();
    assert_eq!(
        (&own["install"], &own["can_update"]),
        (&json!("source"), &json!(true))
    );
    assert_eq!(own["newest"], "99.1.0");
    assert!(own["available"].is_null());
    assert!(text().contains("`dungeon update self`"));
}
