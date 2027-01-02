//! One dungeon's whole life with the real `dungeon` and a real engine. It builds the system
//! image, so it takes minutes and runs only when asked: see README.md.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use rune::Runtime;

use crate::app::App;
use crate::app::testing::{launched, runtime, says, settle};
use crate::cli::Cli;
use crate::computers::{Computers, Host};
use crate::job;
use crate::screens::{Screen, create};

const NAME: &str = "app-live-test";

fn wait(app: &mut Runtime<App>, what: &str, done: impl Fn(&Runtime<App>) -> bool) {
    wait_long(app, 120, what, done);
}

fn wait_long(
    app: &mut Runtime<App>,
    seconds: u64,
    what: &str,
    done: impl Fn(&Runtime<App>) -> bool,
) {
    let end = Instant::now() + Duration::from_secs(seconds);
    while Instant::now() < end {
        app.frame(0.1);
        if done(app) {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("no {what}: {}", says(app));
}

fn press(app: &mut Runtime<App>, key: &str) {
    wait(app, key, |app| app.find(key).is_some());
    app.update(|_, tx| tx.scroll_into_view(key));
    settle(app);
    app.click(key);
    settle(app);
}

fn wait_for(app: &mut Runtime<App>, words: &str) {
    wait(app, words, |app| says(app).contains(words));
}

/// The command has ended, and says `words`.
fn wait_done(app: &mut Runtime<App>, words: &str) {
    wait(app, words, |app| {
        !job::is_working(&app.state, NAME) && says(app).contains(words)
    });
}

fn at(app: &Runtime<App>, folder: &str) -> Option<usize> {
    let folders = &app.state.list.first()?.folders;
    folders.iter().position(|shared| shared.name == folder)
}

fn mode(app: &Runtime<App>, folder: &str) -> Option<String> {
    Some(app.state.list[0].folders[at(app, folder)?].mode.clone())
}

/// Choose `item` from the menu of a folder.
fn pick(app: &mut Runtime<App>, folder: &str, item: &str) {
    wait(app, folder, |app| at(app, folder).is_some());
    let at = at(app, folder).unwrap();
    press(app, &format!("more-{at}"));
    press(app, item);
}

/// The same `dungeon` without the app, for what an agent or the user does in a terminal.
struct Terminal(PathBuf);

impl Terminal {
    fn command(&self, folder: &Path, args: &[&str]) -> Command {
        let mut command = Command::new(&self.0);
        command.arg(format!("--dungeon={NAME}")).args(args);
        command.current_dir(folder).stdin(Stdio::null());
        command
    }

    fn run(&self, folder: &Path, args: &[&str]) -> Output {
        self.command(folder, args).output().unwrap()
    }

    /// `status --json`, or another command that prints JSON.
    fn json(&self, args: &[&str]) -> serde_json::Value {
        let output = self.run(Path::new("/"), args).stdout;
        serde_json::from_slice(&output).unwrap()
    }

    /// Whether a shell command works in `folder` inside the dungeon.
    fn inside(&self, folder: &Path, script: &str) -> bool {
        let output = self.run(folder, &["exec", "--", "sh", "-c", script]);
        output.status.success()
    }
}

#[test]
#[ignore = "needs a container engine"]
fn a_dungeon_is_created_used_restarted_stopped_started_and_deleted() {
    let env = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("set {name}"));
    let (program, folder) = (env("DUNGEON_PROGRAM"), env("DUNGEON_FOLDER"));
    let mut app = App::new(Computers::new(rune::prefs::Prefs::memory(), None, true));
    let terminal = Terminal(program.clone().into());
    // With DUNGEON_SSH, an `ssh` that reaches the same dungeons on localhost.
    app.cli = Some(match std::env::var_os("DUNGEON_SSH") {
        Some(ssh) => Cli::Other {
            ssh: ssh.into(),
            host: Host::new("localhost").unwrap(),
        },
        None => Cli::Here(program.into()),
    });
    let app = &mut runtime(app);
    wait(app, "list", |app| app.state.ready);
    assert!(app.state.list.is_empty(), "use an empty XDG_CONFIG_HOME");
    app.update(|app, _| app.open(Screen::Create));
    wait(app, "settings", |app| says(app).contains("More options"));
    for _ in 0..20 {
        app.frame(0.1);
        std::thread::sleep(Duration::from_millis(100));
    }
    app.update(|app, tx| create::fill_and_create(app, NAME, &folder, tx));
    press(app, "question-agree");
    // The image is built, and the agent is installed.
    wait_long(app, 900, "new dungeon", |app| {
        says(app).contains("app-live-test is ready")
    });
    let beside = Path::new(&folder).parent().unwrap();
    fails(app);
    share(app, &terminal, &beside.join("more"));
    safe_copy(app, &terminal, &beside.join("copied"));
    command(app, Path::new(&folder));
    uses(app, &terminal);
    connects(app);
    key(app, &terminal, beside);
    opencode(app, &terminal);
    settings(app, &terminal, Path::new(&folder));
    for (key, asks, wanted) in [
        ("restart", false, "Restarted app-live-test."),
        ("stop", true, "Stopped app-live-test."),
        ("start", false, "Started app-live-test."),
    ] {
        press(app, key);
        if asks {
            press(app, "question-agree");
        }
        wait(app, wanted, |app| says(app).contains(wanted));
    }
    press(app, "details");
    press(app, "delete");
    press(app, "question-agree");
    wait(app, "empty list", |app| app.state.list.is_empty());
}

/// The reason of a failure is Dungeon's own line, also over SSH.
fn fails(app: &mut Runtime<App>) {
    let task = job::Task {
        about: NAME.into(),
        args: ["share", "/no/such/folder"].map(String::from).into(),
        asks: String::new(),
        doing: "Sharing nothing".into(),
        done: String::new(),
    };
    app.update(|app, tx| job::start(app, task, tx));
    wait_done(app, "This did not work: sharing nothing");
    let shown = says(app);
    assert!(shown.contains("/no/such/folder"), "{shown}");
    assert!(!shown.contains("did not say why"), "{shown}");
    app.update(|app, _| job::close(app, NAME));
}

/// Share a second folder, let agents only read it, and stop sharing it.
fn share(app: &mut Runtime<App>, terminal: &Terminal, folder: &Path) {
    std::fs::create_dir_all(folder).unwrap();
    let write = "echo inside > written";
    press(app, "share");
    app.click("share-folder");
    app.paste(folder.to_string_lossy());
    press(app, "share-go");
    press(app, "question-agree");
    wait_done(app, &format!("Shared {}.", folder.display()));
    wait(app, "folder", |app| {
        mode(app, "more").as_deref() == Some("live")
    });
    assert!(terminal.inside(folder, write));
    assert!(folder.join("written").exists());

    pick(app, "more", "access");
    press(app, "question-agree");
    wait_done(app, "Agents can only read ");
    wait(app, "access", |app| {
        mode(app, "more").as_deref() == Some("readonly")
    });
    assert!(terminal.inside(folder, "cat written"));
    assert!(!terminal.inside(folder, write));

    pick(app, "more", "unshare");
    press(app, "question-agree");
    wait_done(app, "Stopped sharing ");
    wait(app, "one folder", |app| at(app, "more").is_none());
    assert!(folder.join("written").exists());
}

/// Look at what was changed in a safe copy, apply it, and delete the copy with a later change.
fn safe_copy(app: &mut Runtime<App>, terminal: &Terminal, folder: &Path) {
    std::fs::create_dir_all(folder).unwrap();
    let note = folder.join("note.txt");
    let text = || std::fs::read_to_string(&note).unwrap();
    std::fs::write(&note, "first\n").unwrap();
    // The app opens this in a terminal window. Here the agent is ended once it runs.
    let path = folder.to_string_lossy();
    let args = ["--agent=opencode", "--safe", "--yes", "--auth=skip", &path];
    let mut agent = terminal.command(folder, &args).spawn().unwrap();
    let end = Instant::now() + Duration::from_secs(120);
    let is_made = || {
        let list = terminal.run(folder, &["list", "--json"]).stdout;
        let list = String::from_utf8_lossy(&list).into_owned();
        list.contains(r#""mode":"copy""#) && list.contains(r#""restart_needed":false"#)
    };
    while !is_made() || !terminal.inside(folder, "pkill -x opencode") {
        let ended = agent.try_wait().unwrap();
        if ended.is_some() || Instant::now() > end {
            agent.kill().unwrap();
            panic!("the agent does not open");
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    agent.wait().unwrap();
    app.update(|app, _| app.changed());
    wait(app, "copy", |app| {
        mode(app, "copied").as_deref() == Some("copy")
    });
    assert!(terminal.inside(folder, "echo second >> note.txt"));
    assert_eq!(text(), "first\n");
    app.update(|app, _| app.changed());
    wait_for(app, "Safe copy, 1 change is not in your folder yet");

    pick(app, "copied", "see");
    wait_for(app, "+second");
    for words in ["== modified: note.txt", "1 file changed", "+1 | \u{2212}0"] {
        assert!(says(app).contains(words), "{words}: {}", says(app));
    }
    press(app, "changes-apply");
    press(app, "question-agree");
    wait_done(app, "Applied the changes in copied.");
    assert_eq!(text(), "first\nsecond\n");
    wait_for(app, "Safe copy, nothing changed in it yet");

    assert!(terminal.inside(folder, "echo third >> note.txt"));
    pick(app, "copied", "discard");
    press(app, "question-agree");
    wait_done(app, "Deleted the safe copy copied.");
    wait(app, "no copy", |app| at(app, "copied").is_none());
    assert_eq!(text(), "first\nsecond\n");
}

/// What was typed runs as it does in a terminal. The app opens one; here only its command runs.
fn command(app: &mut Runtime<App>, folder: &Path) {
    pick(app, "app", "run-here");
    press(app, "run-command");
    app.paste(r#"printf '%s|' "a  b" 'c"d' | tr a-z A-Z; echo $((20 + 3)) > typed.txt; exit 3"#);
    settle(app);
    press(app, "run-go");
    let launch = launched(app).last().expect("no terminal").clone();
    let mut run = Command::new(&launch.program);
    run.args(&launch.args).current_dir(&launch.folder);
    let output = run.stdin(Stdio::null()).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), "A  B|C\"D|");
    assert_eq!(output.status.code(), Some(3));
    let typed = std::fs::read_to_string(folder.join("typed.txt"));
    assert_eq!(typed.unwrap(), "23\n");
}

/// What it uses now and keeps on disk, and the check for problems.
fn uses(app: &mut Runtime<App>, terminal: &Terminal) {
    // Only with cgroup v2.
    if terminal.json(&["usage", "--json"])["dungeons"][0]["cpu_seconds"].is_number() {
        wait_for(app, "100% is one processor.");
    }
    press(app, "details");
    wait(app, "sizes", |app| {
        let shown = says(app);
        let (_, sizes) = shown.split_once("Home | System image").unwrap_or_default();
        // A home with an agent, and the image: neither is unknown or nothing.
        sizes
            .split(" | ")
            .filter(|size| size.ends_with("B"))
            .count()
            == 2
    });
    press(app, "check");
    wait_for(app, "No problems found.");
    assert!(app.find("check-list").is_some(), "{}", says(app));
    press(app, "check-close");
}

/// What to paste to connect a computer. Nothing is pasted.
fn connects(app: &mut Runtime<App>) {
    press(app, "connect");
    for key in ["connect-local", "connect-remote"] {
        press(app, key);
        wait_for(app, "Undo it instead");
        assert!(app.find("guide-copy").is_some(), "{key}: {}", says(app));
        press(app, key);
        assert!(app.find("guide").is_none());
    }
    press(app, "ssh-trigger");
    press(app, "ssh-config");
    wait_for(app, &format!("Host dungeon-{NAME}"));
    assert!(app.find("ssh-include").is_some(), "{}", says(app));
}

/// Let a key that is made for this connect, and take it away again.
fn key(app: &mut Runtime<App>, terminal: &Terminal, beside: &Path) {
    let secret = beside.join("throwaway");
    let public = secret.with_extension("pub");
    let forget = || [&secret, &public].map(|file| std::fs::remove_file(file).is_ok());
    forget();
    let mut made = Command::new("ssh-keygen");
    made.args(["-q", "-t", "ed25519", "-N", "", "-f"]);
    assert!(made.arg(&secret).status().unwrap().success());
    let ssh = terminal.json(&["status", "--json"])["ssh"].take();
    let connects = || {
        let mut login = Command::new("ssh");
        login.args(["-F", "/dev/null", "-o", "BatchMode=yes"]);
        login.args(["-o", "IdentitiesOnly=yes", "-o", "IdentityAgent=none"]);
        login.args(["-o", "StrictHostKeyChecking=no"]);
        login.args(["-o", "UserKnownHostsFile=/dev/null", "-p"]);
        login.arg(ssh["port"].to_string()).arg("-i").arg(&secret);
        login.args(["-l", ssh["user"].as_str().unwrap(), "127.0.0.1", "true"]);
        let output = login.stdin(Stdio::null()).output().unwrap();
        output.status.success()
    };
    assert!(!connects());
    press(app, "key-add");
    press(app, "ssh-file");
    app.paste(public.to_string_lossy());
    press(app, "ssh-go");
    wait_done(app, "This key can connect now.");
    wait_for(app, "1 key besides Dungeon's own can connect.");
    assert!(connects());

    press(app, "more-ssh-keys");
    press(app, "key-remove");
    press(app, "ssh-file");
    app.paste(public.to_string_lossy());
    press(app, "ssh-go");
    press(app, "question-agree");
    wait_done(app, "This key can no longer connect.");
    wait_for(app, "Only Dungeon's own key can connect.");
    assert!(!connects());
    forget();
}

/// Copy some of the user's OpenCode settings, and remove the copy.
fn opencode(app: &mut Runtime<App>, terminal: &Terminal) {
    let status = terminal.json(&["status", "--json"]);
    // Beside Dungeon's own, and never the user's real ones.
    let config = Path::new(status["ssh"]["key_file"].as_str().unwrap());
    let config = config.ancestors().nth(4).unwrap().join("opencode");
    assert!(!config.exists(), "use an empty XDG_CONFIG_HOME");
    assert_eq!(status["opencode"]["available"], serde_json::json!([]));
    press(app, "agents");
    wait_for(app, "You have none that can be copied.");
    std::fs::create_dir_all(config.join("plugins")).unwrap();
    std::fs::write(config.join("AGENTS.md"), "Be brief.\n").unwrap();
    std::fs::write(config.join("plugins/own.js"), "export {}\n").unwrap();
    app.update(|app, _| app.changed());
    press(app, "opencode-copy");
    press(app, "opencode-go");
    // What is copied, and the restart.
    press(app, "question-agree");
    press(app, "question-agree");
    wait_done(app, "Copied your OpenCode settings.");
    // Plugins run code, so they are not ticked at first.
    wait(app, "copy", |app| {
        says(app)
            .split(" | ")
            .any(|text| text == "Copied: AGENTS.md")
    });
    let root = Path::new("/");
    assert!(terminal.inside(root, "grep brief ~/.config/opencode/AGENTS.md"));
    assert!(!terminal.inside(root, "echo more >> ~/.config/opencode/AGENTS.md"));

    press(app, "more-opencode");
    press(app, "opencode-remove");
    press(app, "question-agree");
    press(app, "question-agree");
    wait_done(app, "Removed the copy of your OpenCode settings.");
    wait_for(app, "Nothing copied from yours");
    // The dungeon can have its own again.
    let own = "cd ~/.config/opencode && test ! -s AGENTS.md && echo Own. > AGENTS.md";
    assert!(terminal.inside(root, own));
    std::fs::remove_dir_all(config).unwrap();
}

/// Change a setting of this dungeon only, and restart it from the settings.
fn settings(app: &mut Runtime<App>, terminal: &Terminal, folder: &Path) {
    assert!(terminal.inside(folder, "git init -q . && git config core.pager cat"));
    press(app, "details");
    press(app, "settings…");
    press(app, "set-limits.git_guard");
    press(app, &format!("restart-{NAME}"));
    press(app, "question-agree");
    wait_done(app, &format!("Restarted {NAME}."));
    assert!(!terminal.inside(folder, "git config core.pager less"));
    app.update(|app, _| app.open(Screen::Dungeons));
    press(app, "details");
    wait_for(app, "Git settings and hooks | Protected");
}
