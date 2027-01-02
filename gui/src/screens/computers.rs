//! The computers to show dungeons of, and what to do when one cannot be used.

use rune::{El, TextEdit, Tx, row};
use rune_kit::Kit;

use crate::app::App;
use crate::cli::Problem;
use crate::computers::{Computer, Host};
use crate::ui::{self, Look};

pub const TITLE: &str = "Computers";
const INSTALL: &str = "curl -fsSL https://raw.githubusercontent.com/Dark-Roast-Cyber/dungeon/main/scripts/install.sh | sh";
/// For Windows, where that line does not work.
const DOWNLOAD: &str = "https://github.com/Dark-Roast-Cyber/dungeon/releases/latest";

#[derive(Default)]
pub struct State {
    pub name: TextEdit,
    pub wrong: Option<String>,
}

fn add(app: &mut App, _: &mut Tx) {
    let added = Host::new(&app.adding.name.text).and_then(|host| app.computers.add(host));
    match added {
        Ok(()) => {
            app.adding = State::default();
            app.computer_changed();
        }
        Err(wrong) => app.adding.wrong = Some(wrong),
    }
}

pub fn view(app: &App, k: &Kit) -> El {
    let name = ui::field(
        k,
        "computer-name",
        "SSH name of the computer",
        "me@workstation",
        &app.adding.name,
        |app| &mut app.adding.name,
    );
    let go = ui::button("Add", Look::Main).on_press(add).build(k);
    let field = row()
        .w(crate::look::FIELD)
        .gap(crate::look::NEAR)
        .center_y();
    let field = field.child(name).child(go.key("computer-add"));
    let about = "As you would type it after ssh, or a name from your SSH settings.";
    let mut parts = vec![
        ui::prose(
            k,
            "See and use dungeons on another computer. This app signs in there with your own \
             SSH settings and keys, and Dungeon has to be installed there.",
        ),
        ui::section(k, "Add a computer", [ui::item(k, "SSH name", about, field)]),
    ];
    if let Some(wrong) = &app.adding.wrong {
        parts.push(ui::banner(k, "This name cannot be used", wrong, []).key("computer-wrong"));
    }
    let listed = app.computers.others().iter().map(|host| {
        let gone = host.clone();
        let remove = ui::button("Remove", Look::Plain)
            .on_press(move |app: &mut App, _: &mut Tx| remove(app, &gone));
        let remove = remove.build(k).label(format!("Remove {host}"));
        ui::item(k, host.as_str(), "", remove.key(format!("remove-{host}")))
    });
    let listed: Vec<El> = listed.collect();
    if !listed.is_empty() {
        parts.push(ui::section(k, "Your other computers", listed));
        let note = "Removing one only takes it off this list. Its dungeons stay as they are.";
        parts.push(ui::note(k, note));
    }
    ui::page(k, "computers", parts)
}

fn remove(app: &mut App, host: &Host) {
    let was = app.computers.chosen().cloned();
    if let Err(problem) = app.computers.remove(host) {
        app.problem = Some(problem);
    }
    if app.computers.chosen() != was.as_ref() {
        let screen = app.screen;
        app.computer_changed();
        app.open(screen);
    }
}

/// What is wrong, and what that means or what to do.
pub fn explain(problem: &Problem) -> (&'static str, String) {
    match problem {
        Problem::Missing => (
            "Dungeon is not installed there",
            "Install it on that computer, then try again:".into(),
        ),
        Problem::TooOld => (
            "This app needs a newer Dungeon",
            "Dungeon is too old for this app. Update it, then try again:".into(),
        ),
        Problem::Silent => (
            "This did not work",
            "Dungeon did not say why. The output may tell.".into(),
        ),
        Problem::NoConnection(text) => ("This computer does not answer", text.clone()),
        Problem::NewHost => (
            "This computer is new here",
            "Connect once in a terminal. SSH shows you its key and asks if you trust it. \
             After that, this app can connect."
                .into(),
        ),
        Problem::NoLogin => (
            "This computer did not let you in",
            "This app cannot type a password, so it needs an SSH key. If you have one, this \
             sends it there. If yours has a passphrase, add it to your SSH agent first."
                .into(),
        ),
        Problem::Said(text) => ("Your dungeons cannot be shown", text.clone()),
    }
}

/// How to install or update Dungeon on the chosen computer. Another one has Linux.
pub fn install(app: &App, k: &Kit) -> El {
    let (what, value) = how(cfg!(windows) && !app.is_remote());
    ui::copyable(k, "install", what, value)
}

fn how(windows: bool) -> (&'static str, &'static str) {
    match windows {
        true => ("the address", DOWNLOAD),
        false => ("the command", INSTALL),
    }
}

/// Instead of the dungeons, when they cannot be read.
pub fn trouble(app: &App, k: &Kit, problem: &Problem) -> El {
    let (title, about) = explain(problem);
    let host = match app.computers.chosen() {
        Some(Computer::Other(host)) => Some(host),
        _ => None,
    };
    let again = ui::button("Try again", Look::Plain);
    let again = again.on_press(|app: &mut App, _: &mut Tx| app.try_again());
    let again = again.build(k).key("try-again");
    let mut actions = Vec::new();
    match (problem, host) {
        (Problem::Missing | Problem::TooOld, _) => {
            actions.push(install(app, k));
        }
        (Problem::NoLogin, Some(host)) => {
            let command = format!("ssh-copy-id {}", crate::cli::quote(host.as_str()));
            actions.push(ui::copyable(k, "copy-id", "the command", &command));
        }
        _ => {}
    }
    let mut buttons = row().gap(crate::look::NEAR);
    if let (Problem::NewHost | Problem::NoLogin, Some(host)) = (problem, host) {
        let host = host.clone();
        let connect = ui::button("Connect once in a terminal", Look::Main)
            .on_press(move |app: &mut App, _: &mut Tx| app.connect_once(&host));
        buttons = buttons.child(connect.build(k).key("connect-once"));
    }
    actions.push(buttons.child(again));
    ui::empty(k, title, &ui::clean(&about), actions)
        .role("alert")
        .key("trouble")
}

/// There is no `dungeon` on this computer, or it is a Mac without another one yet.
pub fn welcome(app: &App, k: &Kit) -> El {
    let other = |look| {
        let add = ui::button("Add another computer", look);
        let add = add.on_press(|app: &mut App, _: &mut Tx| {
            app.open(super::Screen::Computers);
        });
        add.build(k).key("add-computer")
    };
    if app.computers.chosen().is_none() {
        return ui::empty(
            k,
            "Where are your dungeons?",
            "A dungeon is a container for your coding agents. Dungeons do not run on a Mac \
             yet, but this app can use those on another computer.",
            [other(Look::Main)],
        );
    }
    let again = ui::button("I have installed it", Look::Main);
    let again = again.on_press(|app: &mut App, _: &mut Tx| app.try_again());
    let buttons = row().gap(crate::look::NEAR);
    let buttons = buttons
        .child(other(Look::Plain))
        .child(again.build(k).key("try-again"));
    let how = install(app, k);
    let about = if cfg!(windows) {
        "A dungeon is a container for your coding agents: they see only the folders you \
         share. Here is how to install Dungeon on this computer:"
    } else {
        "A dungeon is a container for your coding agents: they see only the folders you \
         share. To install Dungeon on this computer, run this line in a terminal:"
    };
    ui::empty(k, "Welcome to Dungeon", about, [how, buttons])
}

#[cfg(feature = "tooling")]
pub fn scene(app: &mut App, problem: Problem) {
    use crate::fake::{Fake, show};
    let host = Host::new("me@workstation").expect("a good name");
    app.computers = crate::computers::Computers::new(rune::prefs::Prefs::memory(), None, true);
    let _ = app.computers.add(host);
    show(app, Fake::new().lists(Err(problem)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::{app, launched, runtime, says, settle, show};
    use crate::fake::Fake;
    use crate::screens::Screen;

    #[test]
    fn a_computer_is_added_chosen_and_removed() {
        let mut runtime = runtime(app(Fake::new()));
        show(&mut runtime, Screen::Computers);
        runtime.update(|app, _| app.adding.name = TextEdit::new("-oProxyCommand=x"));
        runtime.click("computer-add");
        assert!(says(&runtime).contains("cannot start with a dash"));
        runtime.update(|app, _| app.adding.name = TextEdit::new("me@box"));
        runtime.click("computer-add");
        let host = Host::new("me@box").unwrap();
        let chosen = runtime.state.computers.chosen();
        assert_eq!(chosen, Some(&Computer::Other(host)));
        assert_eq!(runtime.state.screen, Screen::Dungeons);
        show(&mut runtime, Screen::Computers);
        runtime.click("remove-me@box");
        assert_eq!(runtime.state.computers.chosen(), Some(&Computer::Here));
        assert_eq!(runtime.state.screen, Screen::Computers);
    }

    #[test]
    fn windows_has_a_download_and_not_a_line_for_linux() {
        assert!(how(true).1.ends_with("/releases/latest"));
        assert!(how(false).1.ends_with("| sh"));
    }

    #[test]
    fn each_problem_says_what_to_do() {
        for (problem, says_so, offers_terminal) in [
            (Problem::NewHost, "if you trust it", true),
            (Problem::NoLogin, "ssh-copy-id 'me@box'", true),
            (Problem::Missing, "install.sh", false),
            (Problem::TooOld, "newer Dungeon", false),
            (Problem::NoConnection("No route".into()), "No route", false),
        ] {
            let mut runtime = runtime(app(Fake::new()));
            runtime.update(|app, _| {
                app.computers.add(Host::new("me@box").unwrap()).unwrap();
                app.fake().set_list(Err(problem.clone()));
                app.computer_changed();
            });
            settle(&mut runtime);
            let shown = says(&runtime);
            assert!(shown.contains(says_so), "{problem:?}: {shown}");
            let connect = runtime.find("connect-once").is_some();
            assert_eq!(connect, offers_terminal, "{problem:?}");
            if connect {
                runtime.click("connect-once");
                let launch = &launched(&runtime)[0];
                assert_eq!(launch.args[2..], ["--", "me@box"]);
                // They see the key and decide, whatever their SSH settings say.
                assert_eq!(launch.args[1], "StrictHostKeyChecking=ask");
            }
            // Refused logins can lock the user out, so only the user tries again.
            let before = runtime.state.fake().count("list --json");
            for _ in 0..40 {
                runtime.frame(1.0);
            }
            assert_eq!(runtime.state.fake().count("list --json"), before);
            runtime.click("try-again");
            settle(&mut runtime);
            assert_eq!(runtime.state.fake().count("list --json"), before + 1);
        }
    }
}
