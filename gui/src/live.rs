//! One dungeon's whole life with the real `dungeon` and a real engine. It builds the system
//! image, so it takes minutes and runs only when asked: see README.md.

use std::time::{Duration, Instant};

use rune::Runtime;

use crate::app::App;
use crate::app::testing::{runtime, says};
use crate::cli::Cli;
use crate::computers::Computers;
use crate::screens::{Screen, create};

fn wait(app: &mut Runtime<App>, what: &str, done: impl Fn(&Runtime<App>) -> bool) {
    let end = Instant::now() + Duration::from_secs(900);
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
    app.click(key);
}

#[test]
#[ignore = "needs a container engine"]
fn a_dungeon_is_created_restarted_stopped_started_and_deleted() {
    let env = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("set {name}"));
    let (program, folder) = (env("DUNGEON_PROGRAM"), env("DUNGEON_FOLDER"));
    let mut app = App::new(Computers::new(rune::prefs::Prefs::memory(), None, true));
    app.cli = Some(Cli::Here(program.into()));
    let app = &mut runtime(app);
    wait(app, "list", |app| app.state.ready);
    assert!(app.state.list.is_empty(), "use an empty XDG_CONFIG_HOME");
    app.update(|app, _| app.open(Screen::Create));
    wait(app, "settings", |app| says(app).contains("More options"));
    for _ in 0..20 {
        app.frame(0.1);
        std::thread::sleep(Duration::from_millis(100));
    }
    app.update(|app, tx| create::fill_and_create(app, "app-live-test", &folder, tx));
    press(app, "question-agree");
    wait(app, "new dungeon", |app| {
        says(app).contains("app-live-test is ready")
    });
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
