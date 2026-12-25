//! Experimental background sessions. An agent started here runs in a tmux server
//! inside the guest, so it outlives the terminal that started or opened it. The
//! server has its own socket and gets its settings on the command line: the guest
//! user's tmux server and `~/.tmux.conf` are neither read nor changed. Sessions
//! end when the container stops. Dungeon keeps no record of them.

use crate::cli::hint;
use crate::engine::{Engine, Guest, State, capture};
use crate::env::{Env, GUEST_HOME, Harness};
use crate::{Error, Result, import, ui};

const NO_TMUX: i32 = 90;
const NO_HARNESS: i32 = 91;
const EXITED: i32 = 92;

/// `$1..`: the harness and its arguments. Prints the new session's name. The
/// settings let Shift+Enter and desktop notifications through to the terminal:
/// https://code.claude.com/docs/en/terminal-config.md
const START: &str = r#"command -v tmux >/dev/null 2>&1 || exit 90
command -v "$1" >/dev/null 2>&1 || exit 91
name=$1 n=1
while tmux -L dungeon has-session -t "=$name" 2>/dev/null; do n=$((n + 1)); name=$1-$n; done
tmux -L dungeon -f /dev/null start-server \; \
  set -s extended-keys on \; set -s focus-events on \; \
  set -g default-terminal tmux-256color \; set -g allow-passthrough on \; \
  set -g mouse on \; \
  set -g status-left ' #S ' \; set -g status-left-length 40 \; \
  set -g status-right ' Ctrl-b then d: leave it running ' \; set -g status-right-length 40 \; \
  set -g window-status-format '' \; set -g window-status-current-format '' \; \
  new-session -d -s "$name" "$@" || exit 1
sleep 1
tmux -L dungeon has-session -t "=$name" 2>/dev/null || exit 92
echo "$name""#;

/// One `name|start time|directory` line per session; none without a server.
const LIST: &str = r#"command -v tmux >/dev/null 2>&1 || exit 90
tmux -L dungeon list-sessions -F '#{session_name}|#{session_created}|#{session_path}' 2>/dev/null || true"#;

/// The guest lacks terminfo for some terminals (Ghostty, Kitty, foot), where tmux
/// refuses to start. `-T` states what tmux cannot detect: extended keys, which
/// other terminals ignore, and true colour. `-d` releases a client whose terminal
/// was closed.
const OPEN: &str = r#"infocmp "$TERM" >/dev/null 2>&1 || export TERM=xterm-256color
case "${COLORTERM:-}" in truecolor | 24bit) rgb=,RGB ;; *) rgb= ;; esac
exec tmux -u -T "extkeys$rgb" -L dungeon attach-session -d -t "=$1""#;

const END: &str = r#"tmux -L dungeon kill-session -t "=$1""#;

struct Session {
    name: String,
    started: u64,
    path: String,
}

/// Whether this dungeon can have sessions. Others skip every check here.
fn possible(env: &Env) -> bool {
    env.config.background || env.config.image.is_some()
}

/// The running sessions, or None when the guest has no tmux.
fn sessions(guest: &Guest<'_>) -> Result<Option<Vec<Session>>> {
    let (status, out) = guest.script(LIST, &[], None, 30)?;
    match status.code() {
        Some(0) => Ok(Some(out.lines().filter_map(parse).collect())),
        Some(NO_TMUX) => Ok(None),
        _ => Err(Error::new("could not list the guest's background sessions")),
    }
}

fn parse(line: &str) -> Option<Session> {
    let mut parts = line.splitn(3, '|');
    Some(Session {
        name: ui::clean(parts.next()?),
        started: parts.next()?.parse().ok()?,
        path: ui::clean(parts.next()?),
    })
}

fn no_tmux(env: &Env) -> Error {
    Error::new(match &env.config.image {
        Some(image) => format!(
            "image {image} has no tmux, which background sessions need; install it there, then run {}",
            hint(&env.name, "recreate")
        ),
        None => format!(
            "background sessions (experimental) are off for dungeon {:?}; turn them on with {}. It adds tmux to the guest image and keeps the home volume",
            env.name,
            hint(&env.name, "recreate --background")
        ),
    })
}

/// tmux treats an argument's final `;` as the end of its own command.
fn escape(arg: &str) -> String {
    match arg.strip_suffix(';') {
        Some(rest) => format!("{rest}\\;"),
        None => arg.to_string(),
    }
}

pub(crate) fn start(
    guest: &Guest<'_>,
    harness: Harness,
    args: &[String],
    workdir: &str,
) -> Result<i32> {
    let name = &guest.env.name;
    let mut argv: Vec<String> = ["sh", "-c", START, "sh", harness.command()]
        .map(String::from)
        .to_vec();
    argv.extend(args.iter().map(|arg| escape(arg)));
    let (status, out) = capture(guest.exec_command(&argv, workdir)?, None, 60)?;
    match status.code() {
        Some(0) => {}
        Some(NO_TMUX) => return Err(no_tmux(guest.env)),
        Some(NO_HARNESS) => {
            return Err(Error::new(format!(
                "{} is not installed: run {}",
                harness.command(),
                hint(name, &format!("update harness {}", harness.command()))
            )));
        }
        Some(EXITED) => {
            return Err(Error::new(format!(
                "{} exited right away; run {} to see why",
                harness.command(),
                hint(name, &format!("run {}", harness.command()))
            )));
        }
        _ => return Err(Error::new("could not start the background session")),
    }
    let session = out.trim();
    ui::ok(&format!(
        "{} is running in the background as {session}.",
        harness.name()
    ));
    eprintln!(
        "Open it: {}",
        ui::command(&hint(name, &format!("session open {session}")))
    );
    if let Some(note) = logout_note(guest.engine) {
        ui::warn(note);
    }
    Ok(0)
}

pub(crate) fn list(guest: &Guest<'_>) -> Result<i32> {
    let found = running(guest)?;
    if found.is_empty() {
        eprintln!(
            "No background sessions. Start one with {}.",
            hint(&guest.env.name, "session start HARNESS")
        );
    }
    for session in found {
        println!(
            "{}\t{}\t{}",
            session.name,
            session.path,
            age(now().saturating_sub(session.started))
        );
    }
    Ok(0)
}

/// Open the named session, or the only one.
pub(crate) fn open(guest: &Guest<'_>, name: Option<&str>) -> Result<i32> {
    use std::io::IsTerminal;
    let name = find(guest, name)?;
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        return Err(Error::new("opening a session requires a terminal"));
    }
    let argv = ["sh", "-c", OPEN, "sh", &name].map(String::from);
    guest.exec(&argv, GUEST_HOME, &[])
}

pub(crate) fn end(guest: &Guest<'_>, name: &str) -> Result<i32> {
    let name = find(guest, Some(name))?;
    if !guest.script(END, &[&name], None, 30)?.0.success() {
        return Err(Error::new(format!("could not end session {name}")));
    }
    eprintln!("Ended {name}.");
    Ok(0)
}

/// The sessions of a running guest; a stopped one has none and is not started.
fn running(guest: &Guest<'_>) -> Result<Vec<Session>> {
    if guest.state()?.0 != State::Running {
        return Ok(vec![]);
    }
    sessions(guest)?.ok_or_else(|| no_tmux(guest.env))
}

fn find(guest: &Guest<'_>, wanted: Option<&str>) -> Result<String> {
    let names: Vec<String> = running(guest)?.into_iter().map(|s| s.name).collect();
    match (wanted, names.as_slice()) {
        (Some(wanted), _) if names.iter().any(|n| n == wanted) => Ok(wanted.into()),
        (None, [only]) => Ok(only.clone()),
        (_, []) => Err(Error::new("no background sessions are running")),
        (Some(wanted), _) => Err(Error::new(format!(
            "no session {wanted:?}; running: {}",
            names.join(", ")
        ))),
        (None, _) => Err(Error::new(format!(
            "several sessions are running; name one of {}",
            names.join(", ")
        ))),
    }
}

/// Warn about sessions that stopping the container would end; true if there are
/// any, or if that could not be checked.
pub(crate) fn warn_running(guest: &Guest<'_>) -> Result<bool> {
    if !possible(guest.env) || guest.state()?.0 != State::Running {
        return Ok(false);
    }
    match sessions(guest) {
        Ok(found) => {
            let found = found.unwrap_or_default();
            if !found.is_empty() {
                ui::warn(&format!("This ends background sessions: {}", names(&found)));
            }
            Ok(!found.is_empty())
        }
        Err(_) => {
            ui::warn("Could not check for background sessions; any that are running will end.");
            Ok(true)
        }
    }
}

/// Ask before ending running sessions. Without any, nothing is asked.
pub(crate) fn confirm_end(guest: &Guest<'_>, yes: bool) -> Result<()> {
    if warn_running(guest)? && !yes && !import::confirm("Type yes to end them: ")? {
        return Err(Error::new("not confirmed; nothing changed"));
    }
    Ok(())
}

/// The `status` line, for dungeons that can have sessions.
pub(crate) fn status(guest: &Guest<'_>, state: &State) {
    let env = guest.env;
    if !possible(env) {
        return;
    }
    let text = match (state, env.config.background) {
        (State::Running, _) => match sessions(guest) {
            Ok(Some(found)) if found.is_empty() => {
                format!("none; {}", hint(&env.name, "session start HARNESS"))
            }
            Ok(Some(found)) => format!("{}; {}", names(&found), hint(&env.name, "session open")),
            Ok(None) if !env.config.background => return,
            Ok(None) => format!("no tmux yet: run {}", hint(&env.name, "recreate")),
            Err(e) => e.to_string(),
        },
        (_, true) => "none, the guest is not running".into(),
        (_, false) => return,
    };
    println!("Background   experimental: {text}");
    if let Some(note) = logout_note(guest.engine) {
        println!("             {}", note.replace('\n', "\n             "));
    }
}

fn names(sessions: &[Session]) -> String {
    sessions
        .iter()
        .map(|s| format!("{} ({})", s.name, s.path))
        .collect::<Vec<_>>()
        .join(", ")
}

/// systemd stops a user's services at logout unless the user lingers, and with
/// them rootless Podman containers. Lingering users have a file here.
fn logout_note(engine: Engine) -> Option<&'static str> {
    let user = std::env::var("USER").ok()?;
    let systemd = std::path::Path::new("/run/systemd/system").is_dir();
    let lingers = std::path::Path::new("/var/lib/systemd/linger")
        .join(user)
        .exists();
    (engine == Engine::Podman && systemd && !lingers).then_some(
        "Rootless Podman may stop this guest, and its sessions, when you log out.\n\
         `loginctl enable-linger` lets it keep running; Dungeon does not change that.",
    )
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn age(seconds: u64) -> String {
    match seconds / 60 {
        m @ 0..60 => format!("{m}m"),
        m @ 60..1440 => format!("{}h {}m", m / 60, m % 60),
        m => format!("{}d {}h", m / 1440, m % 1440 / 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_trailing_semicolon_stays_part_of_the_argument() {
        assert_eq!(escape("fix a; then b"), "fix a; then b");
        assert_eq!(escape("fix a;"), r"fix a\;");
        assert_eq!(escape(r"a\;"), r"a\\;");
        assert_eq!(escape(";"), r"\;");
    }

    #[test]
    fn guest_session_lines_are_parsed_and_cleaned() {
        let s = parse("claude-2|1700000000|/workspace/a|b\x1b[2J").unwrap();
        assert_eq!((s.name.as_str(), s.started), ("claude-2", 1_700_000_000));
        assert_eq!(s.path, "/workspace/a|b?[2J");
        assert!(parse("claude").is_none() && parse("claude|x|/").is_none());
        assert_eq!(
            [age(59), age(3 * 3600 + 120), age(90_000)],
            ["0m", "3h 2m", "1d 1h"]
        );
    }
}
