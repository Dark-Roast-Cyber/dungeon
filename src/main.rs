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

mod cli;
mod copy;
mod engine;
mod env;
mod import;
mod remote;
mod ssh;
mod ui;
mod update;

pub(crate) type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
pub(crate) struct Error(String);

impl Error {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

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

fn main() {
    let result = cli::run();
    ui::flush_later();
    std::process::exit(match result {
        Ok(code) => code,
        Err(error) => {
            ui::error(error);
            1
        }
    });
}
