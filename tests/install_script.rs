//! `scripts/install.sh`, against a made-up release that a fake `curl` hands out.
#![cfg(target_os = "linux")]

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

#[path = "support/script.rs"]
mod script;

const INSTALLER: &str = include_str!("../scripts/install.sh");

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

    fn installed(&self) -> PathBuf {
        self.path("home/.local/bin/dungeon")
    }

    /// Piped into `sh`, as the instructions say.
    fn run(&self, installer: &str, version: Option<&str>) -> Output {
        fs::write(self.path("install.sh"), installer).unwrap();
        let mut command = Command::new("/bin/sh");
        command
            .env_clear()
            .envs(version.map(|v| ("DUNGEON_VERSION", v)))
            .env("HOME", self.path("home"))
            .env("SERVED", self.path("served"))
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", self.path("tools").display()),
            )
            .current_dir(self.root.path())
            .stdin(Stdio::from(
                fs::File::open(self.path("install.sh")).unwrap(),
            ));
        command.output().unwrap()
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
        for entry in fs::read_dir(self.path("home/.local/bin")).unwrap() {
            let name = entry.unwrap().file_name().into_string().unwrap();
            assert!(name.starts_with("dungeon"), "{name} was left behind");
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
