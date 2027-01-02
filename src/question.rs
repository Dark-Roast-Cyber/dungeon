//! Questions for another program, such as the desktop app, instead of a terminal.
//!
//! With the hidden `--ask TOKEN`, a question is one line on standard error:
//!
//! `{"ask":"TOKEN","id":1,"kind":"confirm","action":"share it","prompt":"Type y to share it: "}`
//!
//! An empty line comes before it. What Dungeon printed before it says what the question is about. `kind` is `loss` when
//! work stops or something is deleted. The answer is one line on standard input: the id and
//! `yes`. Anything else refuses, and so does closing it.
//!
//! The token is new for each command, so that output of an agent's installer, which Dungeon
//! may repeat, cannot pass for a question. The id keeps `yes |` from agreeing to anything.
//! The same questions are asked as on a terminal; this answers none of them.
//!
//! If the command fails, its last line is `{"ask":"TOKEN","error":"why"}`.

use crate::Result;
#[cfg(unix)]
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};

/// For `dungeon.exe`, which asks before it has parsed anything.
#[cfg(any(windows, test))]
pub(crate) const FLAG: &str = "--ask";

#[cfg(unix)]
static TOKEN: OnceLock<String> = OnceLock::new();

#[cfg(unix)]
pub(crate) fn init(token: Option<String>) -> Result<()> {
    if let Some(token) = token {
        if token.len() < 16 || !token.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err(crate::Error::new(
                "--ask needs at least 16 random letters and digits",
            ));
        }
        let _ = TOKEN.set(token);
    }
    Ok(())
}

#[cfg(unix)]
pub(crate) fn token() -> Option<&'static str> {
    TOKEN.get().map(String::as_str)
}

/// Whether someone can answer `confirm` and `confirm_loss`. Other questions, such as
/// menus, need a terminal.
#[cfg(unix)]
pub(crate) fn possible() -> bool {
    use std::io::IsTerminal;
    token().is_some() || std::io::stdin().is_terminal()
}

/// Keep a program that Dungeon starts from reading an answer meant for Dungeon.
#[cfg(unix)]
pub(crate) fn keep_answers(command: &mut std::process::Command) -> &mut std::process::Command {
    if token().is_some() {
        command.stdin(std::process::Stdio::null());
    }
    command
}

pub(crate) fn ask(token: &str, loss: bool, prompt: &str) -> Result<bool> {
    use std::io::Write;
    static ASKED: AtomicU32 = AtomicU32::new(0);
    // `dungeon.exe` asks once, as 0, and then hands over to the Linux program.
    let id = ASKED.fetch_add(1, Ordering::Relaxed) + u32::from(cfg!(unix));
    // On a line of its own, also after output that stopped in the middle of one.
    let mut line = vec![b'\n'];
    line.extend(serde_json::to_vec(&serde_json::json!({
        "ask": token,
        "id": id,
        "kind": if loss { "loss" } else { "confirm" },
        "action": action(prompt),
        "prompt": prompt,
    }))?);
    line.push(b'\n');
    {
        // In one piece. If nobody reads it, nobody answers either.
        let mut out = std::io::stderr().lock();
        let _ = out.write_all(&line).and_then(|()| out.flush());
    }
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer)?;
    Ok(answer.trim() == format!("{id} yes"))
}

/// Why a command failed, for the program that started it. Output of a dungeon or a build can
/// look like an error of Dungeon's own, but does not have the token.
pub(crate) fn error(token: &str, text: &str) {
    eprintln!("\n{}", serde_json::json!({ "ask": token, "error": text }));
}

/// What agreeing does, for a button: `Type y to share it: ` is `share it`.
fn action(prompt: &str) -> Option<&str> {
    let rest = prompt
        .strip_prefix("Type yes to ")
        .or_else(|| prompt.strip_prefix("Type y to "))?;
    Some(rest.strip_suffix(": ").unwrap_or(rest))
}
