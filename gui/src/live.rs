//! One dungeon's whole life with the real `dungeon` and a real engine. It builds the system
//! image, so it takes minutes and runs only when asked: see README.md.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use rune::Runtime;

use crate::app::App;
use crate::app::testing::{runtime, says, settle};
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
    read(app);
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
    wait_for(app, "1 change is not in your folder yet");

    pick(app, "copied", "see");
    wait_for(app, "+second");
    press(app, "changes-apply");
    press(app, "question-agree");
    wait_done(app, "Applied the changes in copied.");
    assert_eq!(text(), "first\nsecond\n");
    wait_for(app, "Nothing was changed in it yet");

    assert!(terminal.inside(folder, "echo third >> note.txt"));
    pick(app, "copied", "discard");
    press(app, "question-agree");
    wait_done(app, "Deleted the safe copy copied.");
    wait(app, "no copy", |app| at(app, "copied").is_none());
    assert_eq!(text(), "first\nsecond\n");
}

/// The check, and what to paste to connect a computer. Nothing is pasted.
fn read(app: &mut Runtime<App>) {
    press(app, "details");
    press(app, "check");
    wait_for(app, "[ok]");
    println!("check: {}", says(app));
    press(app, "check-close");
    press(app, "connect");
    for (key, words) in [
        ("connect-local", "Undo it instead"),
        ("connect-remote", "Undo it instead"),
    ] {
        press(app, key);
        wait(app, key, |app| app.find("guide-close").is_some());
        wait_for(app, words);
        println!("{key}: {}", says(app));
        press(app, "guide-close");
    }
}

/// Change a setting of this dungeon only, and restart it from the settings.
fn settings(app: &mut Runtime<App>, terminal: &Terminal, folder: &Path) {
    assert!(terminal.inside(folder, "git init -q . && git config core.pager cat"));
    press(app, "settings…");
    press(app, "set-limits.git_guard");
    press(app, &format!("restart-{NAME}"));
    press(app, "question-agree");
    wait_done(app, &format!("Restarted {NAME}."));
    assert!(!terminal.inside(folder, "git config core.pager less"));
    app.update(|app, _| app.open(Screen::Dungeons));
    wait_for(app, "Agents cannot change Git settings and hooks.");
}
