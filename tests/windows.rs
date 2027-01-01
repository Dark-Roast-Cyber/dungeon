//! Commands as `dungeon.exe` passes them to the Linux program, with a folder standing in
//! for the Windows drives. `src/windows/front.rs` tests the other half; neither
//! establishes behavior on Windows itself.
#![cfg(target_os = "linux")]

mod support;

use std::fs;
use std::path::PathBuf;
use std::process::Output;
use support::{Fixture, ssh_name};

struct Windows {
    linux: Fixture,
    home: PathBuf,
}

impl Windows {
    fn new() -> Self {
        let linux = Fixture::new();
        let home = linux.root.join("drives/c/Users/Me");
        for dir in ["src/app", ".ssh", "AppData/Local"] {
            fs::create_dir_all(home.join(dir)).unwrap();
        }
        Self { linux, home }
    }

    fn run(&self, cwd: &str, args: &[&str]) -> Output {
        let request = serde_json::json!({
            "args": args, "cwd": cwd, "home": r"C:\Users\me", "vars": {
                "DUNGEON_WINDOWS_EXE": r"C:\apps\dungeon.exe",
                "DUNGEON_WINDOWS_USER": "me",
                "DUNGEON_WINDOWS_ADDRESS": "192.0.2.7",
            },
            "drives": self.linux.root.join("drives"),
        });
        let word = data_encoding::BASE64URL_NOPAD.encode(request.to_string().as_bytes());
        self.linux.run(&["--from-windows", &word])
    }

    fn ok(&self, cwd: &str, args: &[&str]) -> String {
        let out = self.run(cwd, args);
        let text = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{args:?}: {text}");
        text.into_owned()
    }

    fn err(&self, args: &[&str]) -> String {
        let out = self.run(r"C:\", args);
        assert!(!out.status.success(), "{args:?}");
        String::from_utf8_lossy(&out.stderr).into_owned()
    }

    fn ssh(&self, name: &str) -> String {
        fs::read_to_string(self.home.join(".ssh").join(name)).unwrap()
    }
}

#[test]
fn folders_are_named_the_windows_way() {
    let w = Windows::new();
    // Relative to the folder it was typed in, in whatever letter case.
    let text = w.ok(r"c:\users\ME\src", &["share", r".\app", "--yes"]);
    assert!(text.contains("Shared ~/src/app"), "{text}");
    assert!(text.contains("more slowly"), "{text}");
    let text = w.ok(r"C:\", &["share", r"~\SRC\APP", "--yes"]);
    assert!(text.contains("already shared"), "{text}");
    w.ok(r"C:\", &["unshare", r"C:\Users\Me\src\app"]);
    // An unreachable current folder does not stop other commands.
    assert!(w.ok(r"\\server\x", &["status"]).contains("cannot reach"));
}

#[test]
fn private_windows_folders_are_refused() {
    let w = Windows::new();
    for path in [
        "~",
        r"C:\",
        r"c:\USERS",
        r"C:\users\me\.SSH",
        r"~\appdata\Local",
    ] {
        let error = w.err(&["share", path, "--yes"]);
        assert!(error.contains("cannot be shared"), "{path}: {error}");
    }
    let error = w.err(&["share", r"c:\", "--yes"]);
    assert!(error.contains(r"C:\ cannot be shared"), "{error}");
    assert!(w.err(&["share", r"\\server\x"]).contains("on the network"));
}

#[test]
fn connect_sets_up_ssh_for_windows_programs_and_keeps_it_current() {
    let w = Windows::new();
    fs::write(w.home.join(".ssh/config"), "Host *\n  User other\n").unwrap();
    w.ok(r"C:\", &["share", r"~\src\app", "--yes"]);
    w.ok(r"C:\", &["up"]);
    assert!(
        !w.home.join(".ssh/dungeon").exists(),
        "set up only when asked"
    );
    for _ in 0..2 {
        let text = w.ok(r"C:\", &["connect", "local"]);
        assert!(
            text.contains("VS Code") && text.contains(&ssh_name("default")),
            "{text}"
        );
    }
    assert_eq!(
        w.ssh("config"),
        "Include dungeon/config\n\nHost *\n  User other\n"
    );
    let config = w.ssh("dungeon/config");
    assert!(
        config.contains(&format!("Host {} dungeon-default\n", ssh_name("default"))),
        "{config}"
    );
    assert!(
        config.contains(r#"IdentityFile "~/.ssh/dungeon/default""#),
        "{config}"
    );
    assert_eq!(w.ssh("dungeon/default"), "synthetic-private\n");
    assert!(
        w.ssh("dungeon/default.known_hosts")
            .starts_with("[127.0.0.1]:")
    );

    let line = w.ok(r"C:\", &["connect", "remote"]);
    for part in [
        r#"eval "$(ssh me@192.0.2.7 'C:\apps\dungeon.exe -d default connect remote --script')""#,
        "OpenSSH Server",
    ] {
        assert!(line.contains(part), "{part}: {line}");
    }
    let script = w.ok(r"C:\", &["connect", "remote", "--script"]);
    for part in [
        "for target in me@192.0.2.7; do",
        r#""C:\apps\dungeon.exe -d default key --add -""#,
        r#"ssh "$jump" "C:\apps\dungeon.exe --allow-login default "#,
    ] {
        assert!(script.contains(part), "{part}: {script}");
    }
    w.ok(r"C:\", &["destroy", "--yes"]);
    assert!(!w.home.join(".ssh/dungeon/default").exists());
    assert!(!w.ssh("dungeon/config").contains("Host "));
}

#[test]
fn opencode_settings_shared_live_are_the_ones_the_dungeon_reads() {
    let w = Windows::new();
    let settings = w.home.join(".config/opencode");
    fs::create_dir_all(&settings).unwrap();
    fs::write(settings.join("service.json"), "{}").unwrap();
    w.ok(r"C:\", &["share", r"~\.config\opencode", "--yes"]);
    w.ok(r"C:\", &["up"]);
    let args = w.linux.read("create-args");
    let place = format!("{}/.config/opencode", w.linux.home.display());
    for part in [
        format!("src={},dst={place},nosuid,nodev\n", settings.display()),
        // Windows' own service password stays out.
        format!("dst={place}/service.json,nosuid,nodev\n"),
    ] {
        assert!(args.contains(&part), "{part}: {args}");
    }
}

#[test]
fn commands_to_paste_never_hold_a_folder_the_shell_would_read_differently() {
    let w = Windows::new();
    fs::create_dir_all(w.home.join("src/my app/a b;$(id)")).unwrap();
    w.ok(r"C:\", &["share", r"~\src\my app", "--yes"]);
    w.ok(r"C:\", &["update", "agent", "claude"]);
    let text = w.ok(r"C:\Users\Me\src\my app\a b;$(id)", &["connect", "local"]);
    let (_, folder) = text.split_once("  Folder\n    ").expect(&text);
    let folder = folder.lines().next().unwrap();
    assert_eq!(folder, "/workspace/my-app");
    let command = format!(
        "\n  ssh -t {} dungeon-session claude {folder}\n",
        ssh_name("default")
    );
    assert!(text.contains(&command), "{text}");
}

#[test]
fn other_programs_get_the_windows_spelling_of_paths() {
    let w = Windows::new();
    let inside = w.linux.work("app");
    for folder in [r"~\src\app", &inside] {
        w.ok(
            r"C:\",
            &[
                "share",
                folder,
                "--name",
                if folder == inside { "linux" } else { "app" },
                "--yes",
            ],
        );
    }
    w.ok(r"C:\", &["up"]);
    let json = |args: &[&str]| -> serde_json::Value {
        serde_json::from_slice(&w.run(r"C:\", args).stdout).unwrap()
    };
    let seen = json(&["status", "--json"]);
    let folders = &seen["folders"];
    assert_eq!(folders[0]["local_path"], r"C:\Users\Me\src\app");
    let linux = format!(r"\\wsl.localhost\dungeon{}", inside.replace('/', r"\"));
    assert_eq!(folders[1]["local_path"], linux);
    assert_eq!(folders[1]["path"], *inside);
    // Windows programs cannot use the key in Linux.
    assert!(seen["ssh"]["key_file"].is_null());
    w.ok(r"C:\", &["connect", "local"]);
    let key = &json(&["status", "--json"])["ssh"]["key_file"];
    assert_eq!(*key, r"C:\Users\Me\.ssh\dungeon\default");

    let own = &json(&["update", "--check", "--json"])["self"];
    assert_eq!(own["can_update"], false);
    assert!(own["error"].as_str().unwrap().contains("curl is needed"));
}
