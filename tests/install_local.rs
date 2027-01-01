//! `scripts/install-local.sh` and `dungeon update self`, against a throwaway checkout.
#![cfg(target_os = "linux")]

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

#[path = "support/script.rs"]
mod script;

struct Fixture {
    root: tempfile::TempDir,
    checkout: PathBuf,
    home: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let checkout = root.path().join("source checkout");
        let home = root.path().join("home");
        let tools = root.path().join("tools");
        fs::create_dir(&checkout).unwrap();
        fs::create_dir(&home).unwrap();
        fs::create_dir(&tools).unwrap();
        fs::create_dir(checkout.join("scripts")).unwrap();
        fs::write(
            checkout.join("Cargo.toml"),
            "[package]\nname = 'agent-dungeon'\nversion = '0.0.2'\n",
        )
        .unwrap();
        fs::write(
            checkout.join("scripts/install-local.sh"),
            include_str!("../scripts/install-local.sh"),
        )
        .unwrap();
        let cargo = tools.join("cargo");
        script::write_script(
            &cargo,
            r#"#!/bin/sh
 printf '%s\n' "$*" >> "$HOME/cargo-calls"
 test ! -e "$HOME/fail-build" || exit 17
 mkdir -p target/release
 name=dungeon
 case "$PWD" in */gui) name=dungeon-gui; test ! -e "$HOME/fail-gui" || exit 17 ;; esac
 printf '#!/bin/sh\nprintf "%s 0.0.2\\n"\n%s\n' "$name" "$(cat "$HOME/extra" 2>/dev/null)" > "target/release/$name"
 chmod 755 "target/release/$name"
"#,
        );
        Self {
            root,
            checkout,
            home,
        }
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new("/bin/sh")
            .arg(self.checkout.join("scripts/install-local.sh"))
            .args(args)
            .env_clear()
            .env("HOME", &self.home)
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", self.root.path().join("tools").display()),
            )
            .current_dir(self.root.path())
            .output()
            .unwrap()
    }
}

#[test]
fn local_install_is_explicit_idempotent_and_dry_run_is_read_only() {
    let f = Fixture::new();
    let out = f.run(&["--dry-run"]);
    assert!(out.status.success(), "{out:?}");
    assert!(!f.home.join(".local").exists());
    assert!(!f.home.join("cargo-calls").exists());

    let out = f.run(&[]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        fs::read_to_string(f.home.join("cargo-calls")).unwrap(),
        "build --release --locked\n"
    );
    let installed = f.home.join(".local/bin/dungeon");
    assert_eq!(
        fs::read_to_string(installed.with_extension("source")).unwrap(),
        f.checkout.to_str().unwrap()
    );
    let first = fs::read(&installed).unwrap();
    assert!(String::from_utf8_lossy(&first).contains("dungeon 0.0.2"));
    let out = f.run(&[]);
    assert!(out.status.success(), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stdout).contains("Already installed"));
    assert_eq!(fs::read(&installed).unwrap(), first);
}

#[test]
fn update_uses_the_installed_source_not_the_current_project() {
    let f = Fixture::new();
    let bin = f.home.join("user bin");
    fs::create_dir(&bin).unwrap();
    let exe = bin.join("dungeon");
    // Not `fs::copy`: a test starting a program meanwhile would hold the file open.
    let copy = Command::new("cp")
        .args([env!("CARGO_BIN_EXE_dungeon").as_ref(), exe.as_os_str()])
        .status();
    assert!(copy.unwrap().success());
    fs::write(f.checkout.join("Cargo.lock"), "").unwrap();
    let update = || {
        Command::new(&exe)
            .args(["update", "self"])
            .env_clear()
            .env("HOME", &f.home)
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", f.root.path().join("tools").display()),
            )
            .current_dir(f.root.path())
            .output()
            .unwrap()
    };
    assert!(!update().status.success());
    assert!(!f.home.join("cargo-calls").exists());
    fs::write(exe.with_extension("source"), f.checkout.to_str().unwrap()).unwrap();
    fs::write(f.home.join("fail-build"), "").unwrap();
    assert!(!update().status.success());
    fs::remove_file(f.home.join("fail-build")).unwrap();
    let out = update();
    assert!(out.status.success(), "{out:?}");
    assert!(fs::read_to_string(exe).unwrap().contains("dungeon 0.0.2"));
    assert!(!f.root.path().join("target").exists());
}

#[test]
fn replacement_and_symlink_targets_require_operator_action() {
    let f = Fixture::new();
    let bin = f.root.path().join("user bin");
    fs::create_dir(&bin).unwrap();
    let target = bin.join("dungeon");
    fs::write(&target, "older user binary").unwrap();
    let bin_arg = bin.to_str().unwrap();
    let out = f.run(&["--bin-dir", bin_arg]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("--replace"));
    assert_eq!(fs::read(&target).unwrap(), b"older user binary");

    fs::write(f.home.join("fail-build"), "").unwrap();
    assert!(!f.run(&["--bin-dir", bin_arg, "--replace"]).status.success());
    assert_eq!(fs::read(&target).unwrap(), b"older user binary");
    fs::remove_file(f.home.join("fail-build")).unwrap();

    let out = f.run(&["--bin-dir", bin_arg, "--replace"]);
    assert!(out.status.success(), "{out:?}");
    assert!(String::from_utf8_lossy(&fs::read(&target).unwrap()).contains("dungeon 0.0.2"));

    fs::remove_file(&target).unwrap();
    let sentinel = f.root.path().join("sentinel");
    fs::write(&sentinel, "unchanged").unwrap();
    std::os::unix::fs::symlink(&sentinel, &target).unwrap();
    assert!(!f.run(&["--bin-dir", bin_arg, "--replace"]).status.success());
    assert_eq!(fs::read(&sentinel).unwrap(), b"unchanged");
}

#[test]
fn the_app_is_built_when_asked_for_and_from_then_on() {
    let f = Fixture::new();
    let out = f.run(&["--gui"]);
    assert!(String::from_utf8_lossy(&out.stderr).contains("has no desktop app"));
    assert!(!f.home.join("cargo-calls").exists());

    let assets = f.checkout.join("gui/assets");
    fs::create_dir_all(&assets).unwrap();
    fs::write(f.checkout.join("gui/Cargo.toml"), "").unwrap();
    fs::write(assets.join("icon.svg"), "<svg/>").unwrap();
    let entry = "io.darkroastcyber.dungeon.desktop";
    fs::write(assets.join(entry), "[Desktop Entry]\nExec=dungeon-gui\n").unwrap();
    let app = f.home.join(".local/bin/dungeon-gui");
    assert!(f.run(&[]).status.success());
    assert!(!app.exists());

    let out = f.run(&["--gui"]);
    assert!(out.status.success(), "{out:?}");
    let menu = f.home.join(".local/share/applications").join(entry);
    let text = format!("[Desktop Entry]\nExec=\"{}\"\n", app.display());
    assert_eq!(fs::read_to_string(menu).unwrap(), text);

    // Both are replaced, or neither.
    fs::write(f.home.join("extra"), "# newer").unwrap();
    let newer = |name: &str| {
        let installed = fs::read_to_string(app.with_file_name(name)).unwrap();
        installed.contains("# newer")
    };
    let out = f.run(&[]);
    assert!(String::from_utf8_lossy(&out.stderr).contains("--replace"));
    fs::write(f.home.join("fail-gui"), "").unwrap();
    assert!(!f.run(&["--replace"]).status.success());
    assert!(!newer("dungeon") && !newer("dungeon-gui"));
    fs::remove_file(f.home.join("fail-gui")).unwrap();
    let out = f.run(&["--replace"]);
    assert!(out.status.success(), "{out:?}");
    assert!(newer("dungeon") && newer("dungeon-gui"));
    for file in fs::read_dir(f.home.join(".local/bin")).unwrap() {
        let name = file.unwrap().file_name().into_string().unwrap();
        assert!(!name.starts_with('.'), "{name} was left behind");
    }

    // One from a release stays until `--gui` says otherwise.
    fs::write(app.with_extension("install"), "release\n").unwrap();
    fs::write(&app, "from a release").unwrap();
    let out = f.run(&["--replace"]);
    assert!(String::from_utf8_lossy(&out.stdout).contains("from a release"));
    assert_eq!(fs::read_to_string(&app).unwrap(), "from a release");
    assert!(f.run(&["--gui", "--replace"]).status.success());
    assert!(newer("dungeon-gui"));
}
