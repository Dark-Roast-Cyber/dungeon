//! The computers to show dungeons of, and what to do when one cannot be used.

use rune::{El, TextEdit, Tx, row, text};
use rune_kit::{Kit, Menu, MenuItem, glyphs};

use crate::app::App;
use crate::cli::Problem;
use crate::computers::{Computer, Host};
use crate::look::{NEAR, TIGHT};
use crate::ui::{self, Look};

pub const TITLE: &str = "Computers";
const INSTALL: &str = "curl -fsSL https://raw.githubusercontent.com/Dark-Roast-Cyber/dungeon/main/scripts/install.sh | sh";
/// For Windows, where that line does not work.
const DOWNLOAD: &str = "https://github.com/Dark-Roast-Cyber/dungeon/releases/latest";

#[derive(Default)]
pub struct State {
    pub name: TextEdit,
    pub wrong: Option<String>,
    /// The computer whose menu is open.
    menu: Option<Host>,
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

pub fn view(app: &App, k: &Kit, layer: &mut Vec<El>) -> El {
    let mut rows: Vec<El> = Vec::new();
    for computer in app.computers.all() {
        rows.push(one(app, k, &computer, layer));
    }
    rows.push(new(app, k));
    ui::page(k, "computers", [ui::list(k, rows)])
}

fn one(app: &App, k: &Kit, computer: &Computer, layer: &mut Vec<El>) -> El {
    let chosen = app.computers.chosen() == Some(computer);
    let name = computer.to_string();
    let mut control = row().gap(NEAR).center_y();
    if chosen {
        let mark = rune::icon(&glyphs::CHECK, 14.0).color(k.c.icon_accent);
        let word = text("In use").font(k.ty.ui).color(k.c.text_muted);
        let word = row().gap(TIGHT).center_y().child(mark).child(word);
        control = control.child(word.key("chosen"));
    } else {
        let choice = computer.clone();
        let choose = ui::button("Use", Look::Plain)
            .on_press(move |app: &mut App, _: &mut Tx| app.choose(choice.clone()));
        let choose = choose.build(k).label(format!("Use {name}"));
        control = control.child(choose.key(format!("choose-{name}")));
    }
    if let Computer::Other(host) = computer {
        control = control.child(menu(app, k, host, layer));
    }
    ui::item(k, &name, &about(app, computer, chosen), control).key(format!("row-{name}"))
}

/// What is known without asking it: another one answers only once it is chosen.
fn about(app: &App, computer: &Computer, chosen: bool) -> String {
    let works = chosen && app.cli.is_some();
    if *computer == Computer::Here && !works && !app.computers.is_installed() {
        return "Dungeon is not installed here".into();
    }
    match &app.unreadable {
        // The row has its name already.
        Some(problem) if chosen => explain(problem).0.into(),
        None if chosen && app.ready => {
            let running = app.list.iter().filter(|dungeon| dungeon.is_running());
            let all = ui::count(app.list.len(), "dungeon");
            format!("{all}, {} running", running.count())
        }
        _ => String::new(),
    }
}

fn menu(app: &App, k: &Kit, host: &Host, layer: &mut Vec<El>) -> El {
    let label = format!("More for {host}");
    let (toggled, gone) = (host.clone(), host.clone());
    let trigger = ui::more_button(k, label.clone()).key(format!("more-{host}"));
    let item = MenuItem::new("Remove from this list").key(format!("remove-{host}"));
    let item = item.on_select_tx(move |app: &mut App, _: &mut Tx| {
        app.adding.menu = None;
        remove(app, &gone);
    });
    Menu::new(format!("menu-{host}"))
        .label(label)
        .placement(rune_kit::Placement::BottomEnd)
        .open(app.adding.menu.as_ref() == Some(host))
        .on_toggle(move |app: &mut App| {
            let menu = &mut app.adding.menu;
            *menu = (menu.as_ref() != Some(&toggled)).then(|| toggled.clone());
        })
        .on_close(|app: &mut App| app.adding.menu = None)
        .trigger(trigger)
        .item(item)
        .build(k, layer)
}

/// The last row: a computer that is not in the list yet.
fn new(app: &App, k: &Kit) -> El {
    let name = ui::field_with(
        k,
        "computer-name",
        "SSH name of the computer",
        "me@workstation",
        &app.adding.name,
        |app| &mut app.adding.name,
        |input| input.on_submit(add),
    );
    let go = ui::button("Add", Look::Main).on_press(add).build(k);
    let line = row().w_full().gap(NEAR).center_y().child(name);
    let line = line.child(go.key("computer-add"));
    let about = match &app.adding.wrong {
        Some(wrong) => ui::mistake(k, wrong),
        None => ui::note(
            k,
            "As you would type it after ssh. This app signs in with your own SSH settings and \
             keys. Dungeon has to be installed there.",
        ),
    };
    ui::form_row(k, "Add a computer", "", [line, about])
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

/// What is wrong on the chosen computer, by its name if it is another one.
pub fn title(app: &App, problem: &Problem) -> String {
    let (title, _) = explain(problem);
    match app.computers.chosen() {
        Some(Computer::Other(host)) => {
            let title = title.replace("This computer", host.as_str());
            title.replace("this computer", host.as_str())
        }
        _ => title.into(),
    }
}

/// What is wrong, for [`title`], and what that means or what to do.
pub fn explain(problem: &Problem) -> (&'static str, String) {
    match problem {
        Problem::Missing => (
            "Dungeon is not installed on this computer",
            "Install it on that computer, then try again:".into(),
        ),
        Problem::TooOld => (
            "This app needs a newer Dungeon on this computer",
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
        Problem::Said(text) => ("The dungeons on this computer cannot be read", text.clone()),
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
    let (_, about) = explain(problem);
    let host = match app.computers.chosen() {
        Some(Computer::Other(host)) => Some(host),
        _ => None,
    };
    let again = |look| {
        let again = ui::button("Try again", look);
        let again = again.on_press(|app: &mut App, _: &mut Tx| app.try_again());
        again.build(k).key("try-again")
    };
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
    let connect = |host: &Host, look| {
        let host = host.clone();
        let connect = ui::button("Connect once in a terminal", look)
            .on_press(move |app: &mut App, _: &mut Tx| app.connect_once(&host));
        connect.build(k).key("connect-once")
    };
    let buttons = row().gap(NEAR);
    actions.push(match (problem, host) {
        (Problem::NewHost, Some(host)) => buttons
            .child(connect(host, Look::Main))
            .child(again(Look::Plain)),
        (Problem::NoLogin, Some(host)) => buttons
            .child(again(Look::Main))
            .child(connect(host, Look::Plain)),
        _ => buttons.child(again(Look::Main)),
    });
    ui::empty(k, &title(app, problem), &ui::clean(&about), actions)
        .role("alert")
        .key("trouble")
}

/// There is no `dungeon` on this computer, or it is a Mac without another one yet.
pub fn welcome(app: &App, k: &Kit) -> El {
    let other = |label: &str, look| {
        let add = ui::button(label, look);
        let add = add.on_press(|app: &mut App, _: &mut Tx| {
            app.open(super::Screen::Computers);
        });
        add.build(k).key("add-computer")
    };
    if app.computers.chosen().is_none() {
        let about = "A dungeon is a container for your coding agents. Dungeons do not run on a \
                     Mac yet, but this app can use those on another computer.";
        let add = row().child(other("Add a computer", Look::Main));
        return ui::empty(k, "Where are your dungeons?", about, [add]);
    }
    let again = ui::button("I have installed it", Look::Main);
    let again = again.on_press(|app: &mut App, _: &mut Tx| app.try_again());
    let buttons = row()
        .gap(NEAR)
        .child(again.build(k).key("try-again"))
        .child(other("Add another computer", Look::Plain));
    let about = if cfg!(windows) {
        "A dungeon is a container for your coding agents: they see only the folders you \
         share. Here is how to install Dungeon on this computer:"
    } else {
        "A dungeon is a container for your coding agents: they see only the folders you \
         share. To install Dungeon on this computer, run this line in a terminal:"
    };
    let actions = [install(app, k), buttons];
    ui::empty(k, "Dungeon is not installed yet", about, actions)
}

/// Two others, and the menu of one.
#[cfg(feature = "tooling")]
pub fn several(app: &mut App) {
    crate::fake::show(app, crate::fake::Fake::new());
    for name in ["build.example.org", "me@workstation"] {
        let host = Host::new(name).expect("a good name");
        let _ = app.computers.add(host.clone());
        app.adding.menu = Some(host);
    }
    let _ = app.computers.choose(Computer::Here);
    app.open(super::Screen::Computers);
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
        runtime.click("more-me@box");
        settle(&mut runtime);
        runtime.click("remove-me@box");
        assert_eq!(runtime.state.computers.chosen(), Some(&Computer::Here));
        assert_eq!(runtime.state.screen, Screen::Computers);
    }

    #[test]
    fn enter_adds_a_computer_and_the_list_chooses_another() {
        let mut runtime = runtime(app(Fake::new()));
        show(&mut runtime, Screen::Computers);
        assert!(says(&runtime).contains("4 dungeons, 1 running"));
        runtime.update(|app, _| app.adding.name = TextEdit::new("me@box"));
        runtime.click("computer-name");
        settle(&mut runtime);
        runtime.key(rune::Key::Enter.into());
        settle(&mut runtime);
        let host = Computer::Other(Host::new("me@box").unwrap());
        assert_eq!(runtime.state.computers.chosen(), Some(&host));
        show(&mut runtime, Screen::Computers);
        // There is no `dungeon` in a test.
        assert!(says(&runtime).contains("Dungeon is not installed here"));
        runtime.click("choose-This computer");
        settle(&mut runtime);
        assert_eq!(runtime.state.computers.chosen(), Some(&Computer::Here));
        assert_eq!(runtime.state.screen, Screen::Dungeons);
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
            let title = title(&runtime.state, &problem);
            assert!(
                title.contains("me@box") && shown.contains(&title),
                "{title}"
            );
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
