//! An optional desktop app for Dungeon. It shows `dungeon list --json` and runs `dungeon`
//! for everything else; it has no engine, SSH or settings logic of its own.
//!
//! | To change | Look in |
//! | --- | --- |
//! | One screen: what it shows, its state and its tests | its file in `screens/` |
//! | Which screens there are | `screens/mod.rs` |
//! | The window, the sidebar, when the list is read again | `app.rs` |
//! | Running `dungeon`, here or over SSH: reading JSON, long commands | `cli.rs` |
//! | The list of computers and the app's own settings file | `computers.rs` |
//! | A command's progress, its questions and how it ended | `job.rs` |
//! | What a command printed, in bounded space | `kept.rs` |
//! | Opening a command in the user's terminal | `terminal.rs` |
//! | What `list --json` says | `dungeon.rs` |
//! | Pieces the screens share: rows, buttons, banners | `ui.rs` |
//! | Colors and sizes | `look.rs` |
//! | Icons that Rune does not have | `icons.rs` |
//! | Made-up dungeons, for tests and pictures | `fake.rs` |

#![forbid(unsafe_code)]
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod cli;
mod computers;
mod dungeon;
#[cfg(any(test, feature = "tooling"))]
mod fake;
mod icons;
mod job;
mod kept;
#[cfg(test)]
mod live;
mod look;
mod screens;
mod terminal;
mod ui;

fn main() {
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--version")
    {
        println!("dungeon-gui {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    app::run();
}
