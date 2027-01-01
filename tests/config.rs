//! `dungeon config`: every setting read, written and taken back through the real
//! binary, against a synthetic engine.
#![cfg(target_os = "linux")]

mod support;

use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use support::*;

const TEMPLATE: &str = include_str!("../src/config.toml");

impl Fixture {
    fn file(&self) -> PathBuf {
        self.home.join(".config/dungeon/config.toml")
    }

    fn text(&self) -> String {
        fs::read_to_string(self.file()).unwrap()
    }

    fn set(&self, text: &str) {
        fs::create_dir_all(self.file().parent().unwrap()).unwrap();
        fs::write(self.file(), text).unwrap();
    }

    fn json(&self) -> Value {
        let out = self.run(&["config", "--json"]);
        assert!(out.status.success());
        serde_json::from_slice(&out.stdout).unwrap()
    }
}

fn by<'a>(list: &'a Value, name: &str, wanted: &str) -> &'a Value {
    let mut list = list.as_array().unwrap().iter();
    list.find(|entry| entry[name] == wanted).unwrap()
}

#[test]
fn json_shows_every_setting_and_what_dungeons_and_folders_have_of_their_own() {
    let f = Fixture::new();
    f.init();
    let empty = f.json();
    assert!(!f.file().exists(), "looking writes nothing");
    assert_eq!(empty["format"], 1);
    assert_eq!(empty["error"], Value::Null);
    assert_eq!(empty["file"], f.file().display().to_string());
    assert_eq!(empty["boot"], json!({"on": null, "commands": []}));
    let localhost = by(&empty["settings"], "key", "network.localhost");
    assert_eq!(localhost["type"], "bool");
    assert_eq!(localhost["scopes"], json!(["general", "dungeon"]));
    assert_eq!(localhost["default"], true);
    assert_eq!(localhost["value"], Value::Null);
    assert_eq!(localhost["effective"], true);
    assert_eq!(localhost["applies"], "restart");
    assert!(localhost["help"].as_str().unwrap().contains("127.0.0.1"));
    let agent = by(&empty["settings"], "key", "agent");
    assert_eq!(agent["choices"], json!(["opencode", "claude", "codex"]));
    // One with nothing of its own is there too.
    let own = by(&empty["dungeons"], "name", "default");
    assert_eq!(own["exists"], true);
    let own = by(&own["settings"], "key", "network.localhost");
    assert_eq!(
        *own,
        json!({"key": "network.localhost", "general": null, "own": null, "effective": true})
    );

    let app = f.work("app");
    f.set(&format!(
        "default_dungeon = \"default\"\n[network]\nlocalhost = false\nallow = [\"10.0.0.1/32\"]\n\
         [limits]\npids_limit = 4096\n\
         [dungeon.default]\nnetwork = {{ localhost = true, allow = [\"10.0.0.2\"] }}\n\
         limits.pids_limit = 0\n[dungeon.later.limits]\ngit_guard = true\n\
         [folder.\"{app}\"]\ndungeon = \"default\"\nagents = [\"codex\"]\n"
    ));
    let all = f.json();
    let of = |name: &str, key: &str| {
        by(&by(&all["dungeons"], "name", name)["settings"], "key", key).clone()
    };
    let localhost = of("default", "network.localhost");
    assert_eq!(localhost["general"], false);
    assert_eq!(
        (&localhost["own"], &localhost["effective"]),
        (&json!(true), &json!(true))
    );
    let allow = of("default", "network.allow");
    assert_eq!(allow["general"], json!(["10.0.0.1"]));
    assert_eq!(allow["own"], json!(["10.0.0.2"]));
    assert_eq!(allow["effective"], json!(["10.0.0.1", "10.0.0.2"]));
    let pids = of("default", "limits.pids_limit");
    assert_eq!(pids["general"], 4096);
    assert_eq!(
        (&pids["own"], &pids["effective"]),
        (&json!(0), &Value::Null)
    );
    assert_eq!(of("later", "limits.pids_limit")["effective"], 4096);
    assert_eq!(by(&all["dungeons"], "name", "later")["exists"], false);
    assert_eq!(
        all["folders"],
        json!([{"key": app, "path": app, "own":
            {"dungeon": "default", "agent": null, "agents": ["codex"], "image": null}}])
    );

    f.tool("systemctl", "#!/bin/sh\necho disabled\n");
    f.tool("loginctl", "#!/bin/sh\necho yes\n");
    let boot = f.json()["boot"].clone();
    assert_eq!(boot["on"], false);
    assert_eq!(
        boot["commands"],
        json!(["systemctl --user enable podman-restart.service"])
    );
    f.tool("systemctl", "#!/bin/sh\necho enabled\n");
    assert_eq!(f.json()["boot"], json!({"on": true, "commands": []}));
}

#[test]
fn a_mistake_in_the_file_is_shown_by_json_and_doctor_and_stops_changes() {
    let f = Fixture::new();
    f.init();
    f.set("[network]\ninternt = false\n");
    let broken = f.json();
    assert!(broken["error"].as_str().unwrap().contains("internt"));
    let internet = by(&broken["settings"], "key", "network.internet");
    assert_eq!(internet["default"], true);
    assert_eq!(internet["effective"], Value::Null, "nobody can tell");
    assert_eq!(broken["dungeons"][0]["exists"], true);

    let out = f.run(&["doctor"]);
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(
        said.contains("[failed]") && said.contains("internt") && said.contains("podman works"),
        "{said}"
    );
    assert!(said.contains("dungeons were not checked"), "{said}");

    let said = f.err(&["config", "set", "network.internet", "off"]);
    assert!(said.contains("dungeon config edit"), "{said}");
    assert!(f.text().contains("internt"));

    // A link is no file to trust, and not one to write through.
    let target = f.root.join("work/app/config.toml");
    fs::write(&target, "").unwrap();
    fs::remove_file(f.file()).unwrap();
    std::os::unix::fs::symlink(&target, f.file()).unwrap();
    assert!(f.json()["error"].as_str().unwrap().contains("links"));
    f.err(&["config", "set", "network.internet", "off"]);
    assert_eq!(fs::read_to_string(target).unwrap(), "");
}

#[test]
fn set_and_unset_give_back_the_file_for_every_setting_and_place() {
    let f = Fixture::new();
    f.init();
    f.ok(&["config", "edit"]);
    assert_eq!(f.text(), TEMPLATE);
    let app = f.work("app");
    for setting in f.json()["settings"].as_array().unwrap() {
        let key = setting["key"].as_str().unwrap();
        let (given, wanted) = match setting["type"].as_str().unwrap() {
            "bool" => {
                let other = !setting["default"].as_bool().unwrap();
                (if other { "on" } else { "off" }, json!(other))
            }
            "choice" => ("codex", json!("codex")),
            "choices" => ("codex", json!(["codex"])),
            "number" => ("128", json!(128)),
            "addresses" => ("10.9.0.0/16", json!(["10.9.0.0/16"])),
            _ => ("default", json!("default")),
        };
        for scope in setting["scopes"].as_array().unwrap() {
            let (before, after) = match scope.as_str().unwrap() {
                "general" => (vec![], vec![]),
                "dungeon" => (vec!["-d", "default"], vec![]),
                _ => (vec![], vec!["--folder", app.as_str()]),
            };
            let set = [&before, &["config", "set", key, given][..], &after].concat();
            f.ok(&set);
            let all = f.json();
            let found = match scope.as_str().unwrap() {
                "general" => &by(&all["settings"], "key", key)["value"],
                "dungeon" => &by(&all["dungeons"][0]["settings"], "key", key)["own"],
                _ => &all["folders"][0]["own"][key.replace("default_", "")],
            };
            assert_eq!(*found, wanted, "{set:?}");
            let on = f.text();
            assert!(f.ok(&set).contains("already"), "{set:?}");
            assert_eq!(f.text(), on);
            f.ok(&[&before, &["config", "unset", key][..], &after].concat());
            assert_eq!(f.text(), TEMPLATE, "{set:?}");
        }
    }
    // Taking back what was never set is fine too.
    assert!(f.ok(&["config", "unset", "agent"]).contains("not set"));
}

#[test]
fn a_change_goes_to_the_line_of_its_example_and_only_an_explicit_dungeon_counts() {
    let f = Fixture::new();
    f.init();
    f.ok(&["config", "set", "network.localhost", "off"]);
    f.ok(&["config", "set", "limits.git_guard", "ON"]);
    f.ok(&["config", "agent", "claude"]);
    f.ok(&["config", "default", "default"]);
    let expected = TEMPLATE
        .replace("#localhost = false", "localhost = false")
        .replace("#git_guard = true", "git_guard = true")
        .replace("#agent = \"opencode\"", "agent = \"claude\"")
        .replace(
            "#default_dungeon = \"work\"",
            "default_dungeon = \"default\"",
        );
    assert_eq!(f.text(), expected);

    // The dungeon in use is not one that was asked for.
    let vars = [("DUNGEON_ENV", "default")];
    let set = ["config", "set", "network.internet", "off"];
    assert!(f.run_in(&set, "work/app", &vars).status.success());
    assert!(f.text().contains("\ninternet = false"));
    let unset = ["config", "unset", "network.internet"];
    assert!(f.run_in(&unset, "work/app", &vars).status.success());
    assert_eq!(f.text(), expected);

    // Deleting the dungeon puts the example back too.
    f.ok(&["-d", "default", "config", "set", "limits.pids_limit", "128"]);
    f.ok(&["destroy", "--yes"]);
    assert_eq!(
        f.text(),
        expected.replace(
            "default_dungeon = \"default\"",
            "#default_dungeon = \"work\""
        )
    );
}

#[test]
fn list_entries_are_added_and_removed_without_losing_those_of_others() {
    let f = Fixture::new();
    f.init();
    fn allow<'a>(args: &[&'a str]) -> Vec<&'a str> {
        [&["config", "set", "network.allow"], args].concat()
    }
    std::thread::scope(|scope| {
        for n in 1..9 {
            let f = &f;
            scope.spawn(move || {
                let address = format!("10.0.0.{n}");
                f.ok(&["config", "set", "network.allow", "--add", &address])
            });
        }
    });
    let all = f.json();
    let value = &by(&all["settings"], "key", "network.allow")["value"];
    assert_eq!(value.as_array().unwrap().len(), 8);
    f.ok(&allow(&[
        "--remove",
        "10.0.0.1",
        "10.0.0.2",
        "--add",
        "10.1.2.3/8",
    ]));
    let all = f.json();
    let value = by(&all["settings"], "key", "network.allow")["value"].to_string();
    assert!(
        value.contains("10.0.0.0/8") && !value.contains("10.0.0.1\""),
        "{value}"
    );

    // A dungeon cannot take off what all of them have.
    let own = [
        "-d",
        "default",
        "config",
        "set",
        "network.allow",
        "--remove",
    ];
    let said = f.err(&[&own[..], &["10.0.0.3"]].concat());
    assert!(
        said.contains("`dungeon config set network.allow --remove 10.0.0.3`"),
        "{said}"
    );
    f.ok(&allow(&["192.168.1.1"]));
    assert!(
        f.text().contains("\nallow = [\"192.168.1.1\"]\n"),
        "{}",
        f.text()
    );
    // The last one leaves the file as it was.
    f.ok(&allow(&["--remove", "192.168.1.1"]));
    assert_eq!(f.text(), TEMPLATE);
}

#[test]
fn wrong_keys_values_and_places_are_explained_and_change_nothing() {
    let f = Fixture::new();
    f.init();
    f.set("# mine\n");
    for (args, said) in [
        (
            &["config", "set", "network.localhst", "off"][..],
            "network.localhost",
        ),
        (
            &["config", "set", "localhost", "off"],
            "mean network.localhost?",
        ),
        (
            &["config", "set", "pids_limt", "off"],
            "mean limits.pids_limit?",
        ),
        (&["config", "unset", "xyzzy"], "`dungeon config set --help`"),
        (
            &["config", "set", "network.localhost", "maybe"],
            "on or off",
        ),
        (
            &["config", "set", "network.localhost", "on", "off"],
            "one value",
        ),
        (
            &["config", "set", "agent", "vim"],
            "opencode, claude, codex",
        ),
        (
            &["config", "set", "agents", "codex", "vim"],
            "no agent \"vim\"",
        ),
        (&["config", "set", "limits.pids_limit", "10"], "at least 64"),
        (
            &["config", "set", "limits.pids_limit", "many"],
            "whole number",
        ),
        (
            &["config", "set", "network.allow", "example.com"],
            "Names such as",
        ),
        (
            &["config", "set", "default_dungeon", "No Name"],
            "invalid dungeon name",
        ),
        (&["config", "set", "image", "-x"], "invalid image"),
        (&["config", "set", "agent", "--add", "codex"], "not a list"),
        (
            &["-d", "default", "config", "set", "agent", "codex"],
            "Leave out -d",
        ),
        (
            &["config", "set", "keep_running", "on", "--folder", "."],
            "Leave out --folder",
        ),
        (
            &[
                "-d", "default", "config", "set", "agent", "codex", "--folder", ".",
            ],
            "either -d or --folder",
        ),
        (
            &["config", "set", "agent", "codex", "--folder", "gone"],
            "no folder",
        ),
        (&["config", "--json", "unset", "agent"], "leave it out"),
    ] {
        // `-x` is an option to the parser unless it comes after `--`.
        let mut args = args.to_vec();
        if let Some(at) = args.iter().position(|arg| *arg == "-x") {
            args.insert(at, "--");
        }
        let error = f.err(&args);
        assert!(error.contains(said), "{args:?}: {error}");
        assert!(!error.contains("has a mistake"), "{args:?}: {error}");
    }
    assert_eq!(f.text(), "# mine\n");
}

#[test]
fn a_folder_keeps_its_key_and_can_be_forgotten_after_it_is_gone() {
    let f = Fixture::new();
    let (app, lib) = (f.work("app"), f.work("lib"));
    f.set(&format!("[folder.\"{app}/\"]\nagent = \"claude\" # mine\n"));
    f.ok(&["config", "set", "dungeon", "work", "--folder", "."]);
    let text = f.text();
    assert!(text.contains("dungeon = \"work\"") && !text.contains(&format!("\"{app}\"")));
    let said = f.ok(&["config", "set", "image", "localhost/a:1", "--folder", &lib]);
    assert!(said.contains("only new dungeons"), "{said}");
    fs::remove_dir(&lib).unwrap();
    f.ok(&["config", "unset", "image", "--folder", &lib]);
    assert_eq!(f.text(), text);
    for args in [
        ["agents", "codex"].as_slice(),
        &["agents", "--add", "codex"],
    ] {
        let args = [&["config", "set"], args, &["--folder", &lib]].concat();
        assert!(!f.run(&args).status.success(), "{args:?}");
        assert_eq!(f.text(), text);
    }
}

#[test]
fn a_heading_with_a_comment_stays() {
    let f = Fixture::new();
    let text = "# work things\n[dungeon.work]\n";
    f.set(text);
    f.ok(&["-d", "work", "config", "set", "limits.pids_limit", "128"]);
    f.ok(&["-d", "work", "config", "unset", "limits.pids_limit"]);
    assert_eq!(f.text(), text);
}

#[test]
fn a_change_restarts_nothing_and_names_the_running_dungeons_that_wait_for_it() {
    let f = Fixture::new();
    f.init();
    let set = ["config", "set", "limits.pids_limit", "4096"];
    assert!(!f.ok(&set).contains("reload"), "never started");
    f.ok(&["up"]);
    let created = f.read("create-args");
    assert!(!f.ok(&set).contains("reload"), "it has this one");
    let set = ["config", "set", "limits.pids_limit", "128"];
    for _ in 0..2 {
        let said = f.ok(&set);
        assert!(
            said.contains("Not in effect yet in dungeon \"default\"") && said.contains("reload`"),
            "{said}"
        );
    }
    assert_eq!(f.read("create-args"), created);
    f.ok(&["-d", "default", "reload", "-y"]);

    // One that differs is not touched by the general setting, and is named.
    f.ok(&["-d", "default", "config", "set", "limits.pids_limit", "0"]);
    f.ok(&["-d", "default", "reload", "-y"]);
    let said = f.ok(&["config", "set", "limits.pids_limit", "256"]);
    assert!(
        said.contains("\"default\" has its own setting") && !said.contains("reload`"),
        "{said}"
    );

    f.ok(&["-d", "default", "down"]);
    let said = f.ok(&["-d", "default", "config", "unset", "limits.pids_limit"]);
    assert!(
        said.contains("is stopped") && !said.contains("reload`"),
        "{said}"
    );
    let said = f.ok(&["-d", "nobody", "config", "set", "limits.git_guard", "on"]);
    assert!(said.contains("no dungeon \"nobody\" yet"), "{said}");
}

#[test]
fn help_and_completion_name_the_settings() {
    let f = Fixture::new();
    let help = f.ok(&["config", "set", "--help"]);
    for setting in f.json()["settings"].as_array().unwrap() {
        assert!(help.contains(setting["key"].as_str().unwrap()), "{help}");
    }
    let words = ["--", "dungeon", "config", "set", "network.l"];
    let vars = [("_DUNGEON_COMPLETE", "bash"), ("_CLAP_COMPLETE_INDEX", "3")];
    let out = f.run_in(&words, "work/app", &vars);
    let offered = String::from_utf8_lossy(&out.stdout);
    assert!(
        offered.contains("network.localhost") && offered.contains("network.local_network"),
        "{offered}"
    );
}
