//! Entry point, shared error type and print macros. Linux and macOS build everything;
//! Windows builds only `windows/` and `access.rs`.

use std::io::Write;

/// The standard print macros panic when the reader is gone, as in
/// `dungeon status | head -1`. Dungeon finishes its work instead.
fn print_to(mut out: impl Write, text: std::fmt::Arguments<'_>) {
    if let Err(e) = out.write_fmt(text).and_then(|()| out.flush())
        && e.kind() != std::io::ErrorKind::BrokenPipe
    {
        std::process::exit(1);
    }
}

macro_rules! print {
    ($($arg:tt)*) => { crate::print_to(std::io::stdout(), format_args!($($arg)*)) };
}
macro_rules! println {
    () => { print!("\n") };
    ($($arg:tt)*) => { crate::print_to(std::io::stdout(), format_args!("{}\n", format_args!($($arg)*))) };
}
macro_rules! eprint {
    ($($arg:tt)*) => { crate::print_to(std::io::stderr(), format_args!($($arg)*)) };
}
macro_rules! eprintln {
    () => { eprint!("\n") };
    ($($arg:tt)*) => { crate::print_to(std::io::stderr(), format_args!("{}\n", format_args!($($arg)*))) };
}

// `dungeon.exe` is only `windows/` and `access.rs`; the rest needs Linux (or builds on macOS).
mod access;
#[cfg(unix)]
mod boot;
#[cfg(unix)]
mod cli;
#[cfg(unix)]
mod copy;
#[cfg(unix)]
mod engine;
#[cfg(unix)]
mod env;
#[cfg(unix)]
mod import;
#[cfg(unix)]
mod network;
#[cfg(unix)]
mod packages;
#[cfg(unix)]
mod paths;
mod question;
#[cfg(unix)]
mod remote;
#[cfg(test)]
#[path = "../tests/support/script.rs"]
mod script;
#[cfg(unix)]
mod settings;
#[cfg(unix)]
mod ssh;
#[cfg(unix)]
mod ui;
#[cfg(unix)]
mod update;
#[cfg(unix)]
mod usage;
mod windows;

/// The everyday commands. `dungeon help --all` lists everything.
pub(crate) const HELP: &str = include_str!("help.txt");

pub(crate) type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
pub(crate) struct Error(String);

impl Error {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl std::error::Error for Error {}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<std::io::Error> for Error {
    fn from(value: std::io::Error) -> Self {
        Self(value.to_string())
    }
}

impl From<serde_json::Error> for Error {
    fn from(value: serde_json::Error) -> Self {
        Self(value.to_string())
    }
}

#[cfg(unix)]
fn main() {
    let result = windows::inside::resume().and_then(|()| cli::run());
    ui::flush_later();
    std::process::exit(match result {
        Ok(code) => code,
        Err(error) => {
            match question::token() {
                Some(token) => question::error(token, &error.to_string()),
                None => ui::error(error),
            }
            1
        }
    });
}

#[cfg(windows)]
fn main() {
    std::process::exit(windows::front::run().unwrap_or_else(|error| {
        windows::front::report(&error);
        1
    }));
}
