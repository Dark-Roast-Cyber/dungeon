//! An experimental terminal interface for Dungeon. It lists dungeons and runs
//! the `dungeon` command for everything else; it has no engine, SSH or
//! configuration logic of its own.

mod app;
mod dungeon;
mod view;

use app::{App, Request};
use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{self, Event};
use std::io::{self, IsTerminal};
use std::sync::mpsc;
use std::time::Duration;

fn main() -> io::Result<()> {
    if std::env::args().len() > 1 || !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        eprintln!(
            "dungeon-tui {}: run it in a terminal, without arguments",
            env!("CARGO_PKG_VERSION")
        );
        std::process::exit(2);
    }
    // Ctrl-C while a command has the terminal must end that command, not this
    // program. A handler, unlike SIG_IGN, is reset in the child.
    #[cfg(unix)]
    signal_hook::flag::register(signal_hook::consts::SIGINT, Default::default())?;

    let mut app = App::default();
    // Each pass owns the screen until a command needs the terminal.
    while let Request::Run { args, session } = ratatui::run(|t| interact(t, &mut app))? {
        println!("$ dungeon {}", args.join(" "));
        let ended = dungeon::run(&args);
        match &ended {
            Ok(status) if status.success() => {}
            Ok(status) => println!("\ndungeon ended with {status}"),
            Err(e) => println!("\ncould not run dungeon: {e}"),
        }
        if !session || !ended.is_ok_and(|s| s.success()) {
            println!("\nPress Enter to go back.");
            io::stdin().read_line(&mut String::new())?;
        }
    }
    Ok(())
}

fn interact(terminal: &mut DefaultTerminal, app: &mut App) -> io::Result<Request> {
    let mut updates = refresh(app);
    loop {
        if let Ok(result) = updates.try_recv() {
            app.update(result);
        }
        terminal.draw(|frame| view::draw(frame, app))?;
        if !event::poll(Duration::from_millis(200))? {
            continue;
        }
        if let Event::Key(key) = event::read()?
            && key.is_press()
        {
            match app.key(key) {
                Some(Request::Refresh) if !app.loading => updates = refresh(app),
                None | Some(Request::Refresh) => {}
                Some(request) => return Ok(request),
            }
        }
    }
}

/// List in the background: a slow engine must not freeze the keys.
fn refresh(app: &mut App) -> mpsc::Receiver<Result<Vec<dungeon::Dungeon>, String>> {
    app.loading = true;
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || tx.send(dungeon::list()));
    rx
}
