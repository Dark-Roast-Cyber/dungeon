//! Questions for another program, such as the desktop app, instead of a terminal.
//!
//! With the hidden `--ask-json`, a question is one line on standard error: the byte 0x1E,
//! then `{"ask":"confirm"|"loss","prompt":"Type y to share it: ","action":"share it"}`.
//! What Dungeon printed before it says what the question is about. The answer is one line
//! on standard input: `yes`, or anything else to refuse. So does closing it.
//! The same questions are asked as on a terminal; this answers none of them.

use crate::Result;
use std::io::Write;
#[cfg(unix)]
use std::sync::atomic::{AtomicBool, Ordering};

/// For `dungeon.exe`, which asks before it has parsed anything.
#[cfg(any(windows, test))]
pub(crate) const FLAG: &str = "--ask-json";

#[cfg(unix)]
static ON: AtomicBool = AtomicBool::new(false);

#[cfg(unix)]
pub(crate) fn init(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

#[cfg(unix)]
pub(crate) fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// Whether someone can answer `confirm` and `confirm_loss`. Other questions, such as
/// menus, need a terminal.
#[cfg(unix)]
pub(crate) fn possible() -> bool {
    use std::io::IsTerminal;
    on() || std::io::stdin().is_terminal()
}

/// Ask the program that started this one. `loss`: work stops or something is deleted.
pub(crate) fn ask(loss: bool, prompt: &str) -> Result<bool> {
    let mut line = serde_json::to_vec(&serde_json::json!({
        "ask": if loss { "loss" } else { "confirm" },
        "prompt": prompt,
        "action": action(prompt),
    }))?;
    line.insert(0, 0x1e);
    line.push(b'\n');
    // In one piece, and no error if nobody reads it: then nobody answers either.
    let mut out = std::io::stderr().lock();
    let _ = out.write_all(&line).and_then(|()| out.flush());
    drop(out);
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer)?;
    Ok(answer.trim() == "yes")
}

/// What agreeing does, for a button: `Type y to share it: ` is `share it`.
fn action(prompt: &str) -> Option<&str> {
    let rest = prompt
        .strip_prefix("Type yes to ")
        .or_else(|| prompt.strip_prefix("Type y to "))?;
    Some(rest.strip_suffix(": ").unwrap_or(rest))
}
