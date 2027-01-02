//! `usage` against a synthetic engine. What the kernel counts for a real container is
//! checked by `scripts/live-check.sh`.
#![cfg(target_os = "linux")]

mod support;

use serde_json::{Value, json};
use std::fs;
use support::*;

fn usage(f: &Fixture, args: &[&str]) -> Value {
    let out = f.run(&[args, &["--json"]].concat());
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let seen: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(seen["format"], 1);
    assert!(seen["time"].as_f64().unwrap() > 1.7e9);
    assert!(seen["computer"]["processors"].as_u64().unwrap() > 0);
    assert!(seen["computer"]["memory"].as_u64().unwrap() > 1 << 20);
    seen["dungeons"].clone()
}

/// A dungeon with these numbers unknown.
fn unknown(name: &str, state: &str, disk: Value) -> Value {
    json!({ "name": name, "state": state, "cpu_seconds": null, "memory": null,
        "processes": null, "disk": disk, "error": null })
}

#[test]
fn usage_changes_nothing_and_one_broken_dungeon_leaves_the_rest() {
    let f = Fixture::new();
    assert_eq!(usage(&f, &["usage"]), json!([]));
    assert!(f.ok(&["usage"]).contains("no dungeons yet"));
    f.init();
    let absent = unknown("default", "not started yet", Value::Null);
    assert_eq!(usage(&f, &["usage"]), json!([absent]));
    f.ok(&["up"]);
    f.ok(&["-d", "broken", "init", "--ssh-port", "42998"]);
    let config = f.home.join(".config/dungeon/envs/broken/config.json");
    fs::write(config, "{").unwrap();
    fs::remove_file(f.fake.join("calls")).unwrap();

    let seen = usage(&f, &["usage"]);
    assert_eq!(seen[0]["name"], "broken");
    assert!(seen[0]["state"].is_null() && seen[0]["error"].is_string());
    assert_eq!(seen[1], unknown("default", "running", Value::Null));
    let text = f.ok(&["usage"]);
    assert!(text.contains("broken   not usable: "), "{text}");
    assert!(text.contains("default  running          -"), "{text}");
    assert!(text.contains("cannot be read here"), "{text}");
    for call in f.read("calls").lines() {
        assert!(call.starts_with("container inspect "), "{call}");
    }

    assert_eq!(
        usage(&f, &["-d", "default", "usage"]),
        json!([unknown("default", "running", Value::Null)])
    );
    let gone = usage(&f, &["-d", "gone", "usage"]);
    assert!(
        gone[0]["error"]
            .as_str()
            .unwrap()
            .contains("does not exist")
    );
}

#[test]
fn only_the_cgroup_of_the_container_is_counted() {
    let f = Fixture::new();
    f.init();
    f.ok(&["up"]);
    // This test's own process, which is in no container with that ID.
    let id = "ab".repeat(32);
    for process in [
        format!("{}|{id}", std::process::id()),
        format!("0|{id}"),
        "1|".into(),
        "../1|..".into(),
    ] {
        fs::write(f.fake.join("process"), process).unwrap();
        let seen = usage(&f, &["usage"]);
        assert_eq!(seen, json!([unknown("default", "running", Value::Null)]));
    }
}

#[test]
fn disk_space_is_measured_here_or_asked_from_docker() {
    let f = Fixture::new();
    f.init();
    let nothing = json!({ "home": 0, "copies": 0, "image": null });
    let seen = usage(&f, &["usage", "--disk"]);
    assert_eq!(seen[0]["disk"], nothing);

    f.ok(&[
        "--safe",
        "--agent",
        "claude",
        "--auth",
        "skip",
        "--yes",
        &f.work("lib"),
    ]);
    f.ok(&["down"]);
    fs::write(f.env_dir().join("copies/lib/new"), vec![1; 300_000]).unwrap();
    // Where the engine keeps the home, but not for this user.
    let disk = || usage(&f, &["usage", "--disk"])[0]["disk"].clone();
    assert!(disk()["home"].is_null());
    fs::create_dir(f.fake.join("mountpoint")).unwrap();
    fs::write(f.fake.join("mountpoint/file"), vec![1; 2_000_000]).unwrap();
    let seen = disk();
    let within = |part: &str, low, high| {
        let bytes = seen[part].as_u64().unwrap();
        assert!((low..high).contains(&bytes), "{part}: {bytes}");
    };
    within("home", 2_000_000, 2_100_000);
    within("copies", 300_000, 400_000);

    let text = f.ok(&["usage", "--disk"]);
    assert!(text.contains("Home  Safe copies  System image"), "{text}");
    assert!(text.contains("default  stopped          -"), "{text}");
    assert!(text.contains("2.0 MB") && text.contains("1.9 GB"), "{text}");
    assert!(!text.contains("cannot be read here"), "{text}");
}

#[test]
fn docker_is_asked_once_for_homes_that_only_root_can_read() {
    let f = Fixture::new();
    f.ok(&["init", "--engine", "docker", "--ssh-port", "42999"]);
    f.ok(&["up"]);
    let home = |sizes: &str| {
        fs::write(f.fake.join("volume-sizes"), sizes).unwrap();
        usage(&f, &["usage", "--disk"])[0]["disk"]["home"].clone()
    };
    let other = r#"{"Name":"x","Size":"N/A","Links":"0"}"#;
    let own = r#"{"Name":"dungeon-default-home","Size":"3.457MB"}"#;
    assert_eq!(home(&format!("[{other},{own}]")), 3_457_000);
    assert!(home(&format!("[{other}]")).is_null());
    assert!(home("unknown flag").is_null());
    let calls = f.read("calls");
    let asked = calls.lines().filter(|c| c.contains("system df")).count();
    assert_eq!(asked, 3, "{calls}");
}
