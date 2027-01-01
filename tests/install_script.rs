//! `scripts/install.sh` and `dungeon update self` for releases, against made-up releases that a
//! fake `curl` hands out.
#![cfg(target_os = "linux")]

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

#[path = "support/script.rs"]
mod script;

const INSTALLER: &str = include_str!("../scripts/install.sh");
const ENTRY: &str = include_str!("../gui/assets/io.darkroastcyber.dungeon.desktop");

/// The address is the last argument; `-o FILE` comes before it.
const CURL: &str = r#"#!/bin/sh
for url; do [ "${last:-}" = -o ] && out=$url; last=$url; done
[ -e "$SERVED/${url##*/}" ] || exit 22
cat "$SERVED/${url##*/}" > "${out:-/dev/stdout}"
"#;

struct Fixture {
    root: tempfile::TempDir,
}

impl Fixture {
    /// Release 9.9.9 is the newest, and its program runs.
    fn new() -> Self {
        let f = Self {
            root: tempfile::tempdir().unwrap(),
        };
        for dir in ["home", "tools", "served"] {
            fs::create_dir(f.path(dir)).unwrap();
        }
        script::write_script(&f.path("tools/curl"), CURL);
        let uname = "#!/bin/sh\ncase \"$1\" in -s) echo Linux ;; *) echo x86_64 ;; esac\n";
        script::write_script(&f.path("tools/uname"), uname);
        f.libraries(&["libxkbcommon.so.0", "libwayland-client.so.0"]);
        let list = "[\n {\"tag_name\": \"v9.9.9\"},\n {\"tag_name\": \"v0.4.1\"}\n]\n";
        fs::write(f.path("served/releases?per_page=20"), list).unwrap();
        f.release("9.9.9", "echo dungeon 9.9.9");
        f
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    fn release(&self, version: &str, program: &str) {
        let archive = format!("dungeon-{version}-linux-x64.tar.gz");
        fs::write(self.path("dungeon"), format!("#!/bin/sh\n{program}\n")).unwrap();
        let line = format!(
            "tar -czf 'served/{archive}' dungeon && cd served && sha256sum '{archive}' > SHA256SUMS"
        );
        let made = Command::new("/bin/sh")
            .args(["-c", &line])
            .current_dir(self.root.path())
            .status();
        assert!(made.unwrap().success());
    }

    /// Adds the desktop app to a release made with `release`.
    fn app_release(&self, version: &str, program: &str) {
        let archive = format!("dungeon-gui-{version}-linux-x64.tar.gz");
        fs::write(self.path("dungeon-gui"), format!("#!/bin/sh\n{program}\n")).unwrap();
        fs::write(self.path("io.darkroastcyber.dungeon.desktop"), ENTRY).unwrap();
        fs::write(self.path("io.darkroastcyber.dungeon.svg"), "<svg/>").unwrap();
        let line = format!(
            "tar -czf 'served/{archive}' dungeon-gui io.darkroastcyber.dungeon.* && cd served && sha256sum '{archive}' >> SHA256SUMS"
        );
        let made = Command::new("/bin/sh")
            .args(["-c", &line])
            .current_dir(self.root.path())
            .status();
        assert!(made.unwrap().success());
    }

    fn libraries(&self, names: &[&str]) {
        let lines: String = names
            .iter()
            .map(|name| format!("echo '\t{name} (libc6,x86-64) => /lib64/{name}'\n"))
            .collect();
        script::write_script(&self.path("tools/ldconfig"), &format!("#!/bin/sh\n{lines}"));
    }

    /// The app, what says where it came from, its menu entry and its icon.
    fn app(&self) -> [PathBuf; 4] {
        [
            "bin/dungeon-gui",
            "bin/dungeon-gui.install",
            "share/applications/io.darkroastcyber.dungeon.desktop",
            "share/icons/hicolor/scalable/apps/io.darkroastcyber.dungeon.svg",
        ]
        .map(|name| self.path("home/.local").join(name))
    }

    fn installed(&self) -> PathBuf {
        self.path("home/.local/bin/dungeon")
    }

    /// Piped into `sh`, as the instructions say.
    fn run(&self, installer: &str, version: Option<&str>) -> Output {
        self.run_with(installer, version, &[])
    }

    fn run_with(&self, installer: &str, version: Option<&str>, options: &[&str]) -> Output {
        fs::write(self.path("install.sh"), installer).unwrap();
        let mut command = Command::new("/bin/sh");
        command.args(["-s", "--"]).args(options);
        self.environment(&mut command);
        command
            .envs(version.map(|v| ("DUNGEON_VERSION", v)))
            .stdin(Stdio::from(
                fs::File::open(self.path("install.sh")).unwrap(),
            ));
        command.output().unwrap()
    }

    fn environment(&self, command: &mut Command) {
        command
            .env_clear()
            .env("HOME", self.path("home"))
            .env("SERVED", self.path("served"))
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", self.path("tools").display()),
            )
            .current_dir(self.root.path());
    }

    /// It installs, and returns what it said.
    fn says(&self, version: Option<&str>, options: &[&str]) -> String {
        let out = self.run_with(INSTALLER, version, options);
        assert!(out.status.success(), "{out:?}");
        self.is_clean();
        String::from_utf8(out.stdout).unwrap()
    }

    /// It refuses with `reason` and leaves an earlier program and nothing else.
    fn refuses(&self, reason: &str) {
        fs::create_dir_all(self.path("home/.local/bin")).unwrap();
        fs::write(self.installed(), "earlier").unwrap();
        let out = self.run(INSTALLER, None);
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success() && said.contains(reason), "{out:?}");
        assert!(!said.contains('\x1b'), "not a terminal: {said}");
        assert_eq!(fs::read_to_string(self.installed()).unwrap(), "earlier");
        self.is_clean();
    }

    fn is_clean(&self) {
        for folder in self.app().map(|file| file.parent().unwrap().to_owned()) {
            for entry in fs::read_dir(folder).into_iter().flatten() {
                let name = entry.unwrap().file_name().into_string().unwrap();
                assert!(!name.starts_with('.'), "{name} was left behind");
            }
        }
    }
}

#[test]
fn it_installs_the_newest_release_and_upgrades_in_one_step() {
    let f = Fixture::new();
    let out = f.run(INSTALLER, None);
    assert!(out.status.success(), "{out:?}");
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(said.contains("Installed dungeon 9.9.9"), "{said}");
    assert!(said.contains("is not on your PATH"), "{said}");
    assert!(said.contains("After that, run `dungeon`"), "{said}");
    assert!(!said.contains('\x1b'), "not a terminal: {said}");

    f.release("9.9.8", "echo dungeon 9.9.8");
    let out = f.run(INSTALLER, Some("v9.9.8"));
    assert!(out.status.success(), "{out:?}");
    assert!(fs::read_to_string(f.installed()).unwrap().contains("9.9.8"));
    f.is_clean();
}

#[test]
fn a_problem_leaves_the_installed_program_alone() {
    let f = Fixture::new();
    f.release("9.9.9", "exit 1");
    f.refuses("does not run on this system");

    let f = Fixture::new();
    fs::write(
        f.path("served/dungeon-9.9.9-linux-x64.tar.gz"),
        "something else",
    )
    .unwrap();
    f.refuses("checksum is wrong");
    fs::write(f.path("served/SHA256SUMS"), "").unwrap();
    f.refuses("has no checksum");
    fs::remove_file(f.path("served/SHA256SUMS")).unwrap();
    f.refuses("could not download SHA256SUMS");
    fs::write(f.path("served/releases?per_page=20"), "<html>").unwrap();
    f.refuses("60 an hour");

    let f = Fixture::new();
    fs::create_dir_all(f.path("home/.local/bin")).unwrap();
    fs::write(f.path("home/.local/bin/dungeon.source"), "/src/dungeon").unwrap();
    f.refuses("built from source");

    for (kernel, machine, reason) in [
        ("Darwin", "x86_64", "on Linux only"),
        ("Linux", "aarch64", "no release for aarch64"),
    ] {
        let f = Fixture::new();
        let uname =
            format!("#!/bin/sh\ncase \"$1\" in -s) echo {kernel} ;; *) echo {machine} ;; esac\n");
        script::write_script(&f.path("tools/uname"), &uname);
        f.refuses(reason);
    }
}

#[test]
fn a_download_that_was_cut_off_does_nothing() {
    let f = Fixture::new();
    let last = INSTALLER.rfind("main \"$@\"").unwrap();
    for end in (0..=last).step_by(97).chain([last]) {
        f.run(&INSTALLER[..end], None);
        assert!(!f.path("home/.local").exists(), "cut off at {end}");
    }
}

#[test]
fn the_app_comes_only_when_asked_for_and_then_stays_matched() {
    let f = Fixture::new();
    f.app_release("9.9.9", "echo dungeon-gui 9.9.9");
    let said = f.says(None, &[]);
    assert!(!said.contains("dungeon-gui"), "{said}");
    assert!(f.app().iter().all(|file| !file.exists()));

    let said = f.says(None, &["--gui"]);
    assert!(said.contains("Installed dungeon-gui 9.9.9"), "{said}");
    assert!(said.contains("application menu"), "{said}");
    assert!(!said.contains("libwayland"), "{said}");
    let [app, _, entry, icon] = f.app();
    let menu = fs::read_to_string(&entry).unwrap();
    let start = format!("Exec=\"{}\"", app.display());
    let starts: Vec<_> = menu.lines().filter(|l| l.starts_with("Exec=")).collect();
    assert_eq!(starts, [start]);
    assert_eq!(fs::read_to_string(icon).unwrap(), "<svg/>");

    // Without the option it follows, also while it runs.
    f.release("9.9.8", "echo dungeon 9.9.8");
    f.app_release("9.9.8", "echo dungeon-gui 9.9.8");
    let mut running = fs::File::open(&app).unwrap();
    f.says(Some("9.9.8"), &[]);
    assert!(fs::read_to_string(&app).unwrap().contains("9.9.8"));
    let mut old = String::new();
    std::io::Read::read_to_string(&mut running, &mut old).unwrap();
    assert!(old.contains("9.9.9"), "replaced, not written into");

    // A release without it still updates `dungeon`.
    f.release("9.9.7", "echo dungeon 9.9.7");
    let said = f.says(Some("9.9.7"), &[]);
    assert!(
        said.contains("9.9.7 comes without the desktop app"),
        "{said}"
    );
    assert!(said.contains("left as it was"), "{said}");
    assert!(fs::read_to_string(f.installed()).unwrap().contains("9.9.7"));
    assert!(fs::read_to_string(&app).unwrap().contains("9.9.8"));
}

#[test]
fn a_problem_with_the_app_is_said_plainly() {
    let f = Fixture::new();
    let said = f.says(None, &["--gui"]);
    assert!(said.contains("comes without the desktop app"), "{said}");
    assert!(!said.contains("application menu"), "{said}");
    assert!(f.installed().exists() && !f.app()[0].exists());

    f.app_release("9.9.9", "exit 1");
    let said = f.says(None, &["--gui"]);
    assert!(said.contains("does not run on this system"), "{said}");
    assert!(f.app().iter().all(|file| !file.exists()));

    f.release("9.9.9", "echo dungeon 9.9.9");
    f.app_release("9.9.9", "echo dungeon-gui 9.9.9");
    f.libraries(&["libxkbcommon.so.0"]);
    let said = f.says(None, &["--gui"]);
    assert!(said.contains(" libwayland-client"), "{said}");
    assert!(!said.contains(" libxkbcommon"), "{said}");

    // A bad download changes neither of the two.
    f.release("9.9.8", "echo dungeon 9.9.8");
    f.app_release("9.9.8", "echo dungeon-gui 9.9.8");
    fs::write(f.path("served/dungeon-gui-9.9.8-linux-x64.tar.gz"), "other").unwrap();
    let out = f.run(INSTALLER, Some("9.9.8"));
    assert!(!out.status.success(), "{out:?}");
    for file in [f.installed(), f.app()[0].clone()] {
        assert!(fs::read_to_string(file).unwrap().contains("9.9.9"));
    }
    f.is_clean();

    for index in 0..4 {
        let f = Fixture::new();
        f.app_release("9.9.9", "echo dungeon-gui 9.9.9");
        let file = &f.app()[index];
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink("elsewhere", file).unwrap();
        let out = f.run_with(INSTALLER, None, &["--gui"]);
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(said.contains("not a regular file"), "{out:?}");
        assert!(!f.installed().exists());
    }
}

#[test]
fn removing_the_app_takes_only_what_was_installed() {
    let f = Fixture::new();
    f.app_release("9.9.9", "echo dungeon-gui 9.9.9");
    let said = f.says(None, &["--remove-gui"]);
    assert!(said.contains("not installed here"), "{said}");

    f.says(None, &["--gui"]);
    let other = f.path("home/.local/share/applications/other.desktop");
    fs::write(&other, "other").unwrap();
    let said = f.says(None, &["--remove-gui"]);
    assert!(said.contains("Removed the desktop app"), "{said}");
    assert!(f.app().iter().all(|file| !file.exists()));
    assert!(f.installed().exists() && other.exists());

    fs::write(&f.app()[0], "someone else's").unwrap();
    for option in ["--gui", "--remove-gui"] {
        let out = f.run_with(INSTALLER, None, &[option]);
        assert!(!out.status.success(), "{out:?}");
        assert_eq!(fs::read_to_string(&f.app()[0]).unwrap(), "someone else's");
    }
}

#[test]
fn an_app_built_for_a_system_without_releases_can_be_removed() {
    let f = Fixture::new();
    f.app_release("9.9.9", "echo dungeon-gui 9.9.9");
    f.says(None, &["--gui"]);
    let uname = "#!/bin/sh\ncase \"$1\" in -s) echo Linux ;; *) echo aarch64 ;; esac\n";
    script::write_script(&f.path("tools/uname"), uname);
    f.says(None, &["--remove-gui"]);
    assert!(f.app().iter().all(|file| !file.exists()));
}

#[test]
fn a_menu_that_cannot_be_written_changes_nothing() {
    let f = Fixture::new();
    f.app_release("9.9.9", "echo dungeon-gui 9.9.9");
    fs::create_dir_all(f.path("home/.local/share")).unwrap();
    fs::write(f.path("home/.local/share/icons"), "in the way").unwrap();
    let out = f.run_with(INSTALLER, None, &["--gui"]);
    assert!(!out.status.success(), "{out:?}");
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(said.contains("Nothing was changed"), "{said}");
    assert!(!f.installed().exists());
    assert!(f.app().iter().all(|file| !file.exists()));
}

#[test]
fn an_app_built_from_source_is_replaced_only_when_asked() {
    let f = Fixture::new();
    f.app_release("9.9.9", "echo dungeon-gui 9.9.9");
    let [app, receipt, ..] = f.app();
    fs::create_dir_all(app.parent().unwrap()).unwrap();
    fs::write(&app, "built here").unwrap();
    let data = f.path("home/.local/share");
    fs::write(&receipt, format!("source\n{}\n", data.display())).unwrap();
    let said = f.says(None, &[]);
    assert!(said.contains("built from source"), "{said}");
    assert_eq!(fs::read_to_string(&app).unwrap(), "built here");
    f.says(None, &["--gui"]);
    assert!(fs::read_to_string(&app).unwrap().contains("9.9.9"));
    assert!(fs::read_to_string(&receipt).unwrap().starts_with("release"));
}

#[test]
fn update_self_runs_the_installer_inside_the_program() {
    let f = Fixture::new();
    f.app_release("9.9.9", "echo dungeon-gui 9.9.9");
    let update = |program: &PathBuf, windows: Option<&str>| {
        // Not `fs::copy`: a test starting a program meanwhile would hold the file open.
        fs::create_dir_all(program.parent().unwrap()).unwrap();
        let copy = Command::new("cp")
            .arg(env!("CARGO_BIN_EXE_dungeon"))
            .arg(program)
            .status();
        assert!(copy.unwrap().success());
        let mut command = Command::new(program);
        command.args(["update", "self"]);
        f.environment(&mut command);
        command.envs(windows.map(|home| ("DUNGEON_WINDOWS_HOME", home)));
        command.output().unwrap()
    };
    let out = update(&f.path("opt/dungeon"), None);
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && said.contains("only an install in"));
    assert!(!f.installed().exists());

    let out = update(&f.installed(), Some("/mnt/c/Users/me"));
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && said.contains("Windows archive"));

    let [app, receipt, ..] = f.app();
    fs::write(&app, "older").unwrap();
    let data = f.path("home/.local/share");
    fs::write(receipt, format!("release\n{}\n", data.display())).unwrap();
    let out = update(&f.installed(), None);
    assert!(out.status.success(), "{out:?}");
    assert!(fs::read_to_string(f.installed()).unwrap().contains("9.9.9"));
    assert!(fs::read_to_string(app).unwrap().contains("9.9.9"));

    fs::remove_file(f.path("served/SHA256SUMS")).unwrap();
    assert!(!update(&f.installed(), None).status.success());
}
