//! An experimental terminal interface for Dungeon. It lists dungeons and runs
//! the `dungeon` command for everything else; it has no engine, SSH or
//! configuration logic of its own.

mod app;
mod dungeon;
mod view;

use app::{App, Request};
use ratatui::DefaultTerminal;
use ratatui::crossterm::event;
use std::io::{self, IsTerminal};
use std::path::PathBuf;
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

    let real = |path: io::Result<PathBuf>| path.and_then(|p| p.canonicalize());
    let mut app = App {
        default: std::env::var("DUNGEON_ENV").unwrap_or_else(|_| "default".into()),
        cwd: real(std::env::current_dir())?,
        home: real(std::env::home_dir().ok_or(io::ErrorKind::NotFound.into())).unwrap_or_default(),
        ..App::default()
    };
    // Each pass owns the screen until a command needs the terminal.
    while let Request::Run(action) = ratatui::run(|t| interact(t, &mut app))? {
        println!("$ dungeon {}", action.args.join(" "));
        let ended = dungeon::run(&action.args, action.dir.as_deref());
        if let Err(e) = &ended {
            // Quoted: a path can hold anything.
            let dir = action.dir.unwrap_or_default();
            println!("could not run dungeon in {dir:?}: {e}");
        }
        if action.pause || !ended.is_ok_and(|status| status.success()) {
            println!("\nPress Enter to go back.");
            io::stdin().read_line(&mut String::new())?;
        }
    }
    Ok(())
}

fn interact(terminal: &mut DefaultTerminal, app: &mut App) -> io::Result<Request> {
    let updates = watch();
    loop {
        if let Ok(result) = updates.try_recv() {
            app.update(result);
        }
        terminal.draw(|frame| view::draw(frame, app))?;
        if event::poll(Duration::from_millis(200))?
            && let Some(key) = event::read()?.as_key_press_event()
            && let Some(request) = app.key(key)
        {
            return Ok(request);
        }
    }
}

/// List now and every few seconds, off the main thread: a slow engine must not
/// freeze the keys. It ends when the receiver is dropped.
fn watch() -> mpsc::Receiver<Result<Vec<dungeon::Dungeon>, String>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        while tx.send(dungeon::list()).is_ok() {
            std::thread::sleep(Duration::from_secs(5));
        }
    });
    rx
}
