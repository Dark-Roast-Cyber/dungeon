//! Using a dungeon from desktop apps and from other computers. `dungeon connect` prints what
//! to paste there, and this shows it with what it is for. Behind `dungeon.exe`, `connect local`
//! prints nothing to paste: it has done it.

use rune::{El, Tx, row, text};
use rune_kit::{Callout, CopyButton, Kit};

use super::{facts, ssh, task};
use crate::app::App;
use crate::cli::Printed;
use crate::dungeon::Dungeon;
use crate::job::{self, Then};
use crate::look::NEAR;
use crate::ui::{self, Look, Output};

/// The widest a command gets beside what it does.
const COMMAND: f32 = 240.0;

/// What `connect` printed, to follow.
#[derive(Debug, PartialEq)]
pub struct Guide {
    remote: bool,
    undo: bool,
    /// What to paste. Empty if there is nothing left to do.
    value: String,
    /// The same by address, if the other computer may not find this one's name.
    by_address: Option<String>,
    /// Dungeon's notes about it.
    notes: String,
    /// All it said, if there is nothing to paste.
    said: Option<Output>,
}

impl Guide {
    fn new(remote: bool, undo: bool, printed: &Printed) -> Self {
        let value = printed.out.trim_end().to_owned();
        let parts: Vec<&str> = printed.err.split("\n\n").map(str::trim).collect();
        let start = value.split_whitespace().take(2).collect::<Vec<_>>();
        let same = |part: &&&str| {
            let words = part.split_whitespace().take(2);
            !part.contains('\n') && !value.contains('\n') && words.eq(start.iter().copied())
        };
        let by_address = parts.iter().filter(|_| !value.is_empty()).find(same);
        let is_note = |part: &&str| part.starts_with("note:") || part.starts_with("warning:");
        let notes: Vec<&str> = parts.iter().copied().filter(is_note).collect();
        Self {
            by_address: by_address.map(ToString::to_string),
            remote,
            undo,
            notes: notes.join("\n"),
            said: value.is_empty().then(|| Output::new(printed, |_| None)),
            value,
        }
    }
}

/// It can start the dungeon, which takes a while, so it is a job.
pub fn connect(app: &mut App, name: &str, remote: bool, undo: bool, tx: &mut Tx) {
    app.dungeons.page.guide = None;
    let mut args = vec!["connect", if remote { "remote" } else { "local" }];
    args.extend(undo.then_some("--undo"));
    let mut task = task(name, &args, [""; 3]);
    task.asks = format!("Get the instructions for \u{201c}{name}\u{201d}?");
    task.doing = "Getting the instructions".into();
    task.done = "The instructions are ready.".into();
    let found: fn(&mut App, &str, &Printed) = match (remote, undo) {
        (false, false) => |app, name, printed| show(app, name, false, false, printed),
        (false, true) => |app, name, printed| show(app, name, false, true, printed),
        (true, false) => |app, name, printed| show(app, name, true, false, printed),
        (true, true) => |app, name, printed| show(app, name, true, true, printed),
    };
    let then = Then {
        run: Some(found),
        ..Then::default()
    };
    job::start_then(app, task, then, tx);
}

fn show(app: &mut App, name: &str, remote: bool, undo: bool, printed: &Printed) {
    job::close(app, name);
    if printed.cut {
        // Part of a script must not be pasted.
        let problem =
            "Dungeon printed more than this app can show. Use `dungeon connect` in a terminal.";
        app.problem = Some(problem.into());
    } else if app.dungeons.page.name == name {
        app.dungeons.page.guide = Some(Guide::new(remote, undo, printed));
    }
}

fn cannot_connect(app: &App, dungeon: &Dungeon) -> bool {
    dungeon.is_running()
        && facts::of(app, dungeon).is_some_and(|facts| facts.ssh.reachable == Some(false))
}

/// Where the dungeon is, in words: the user may sit at another computer.
pub fn here(app: &App) -> String {
    match app.computers.chosen() {
        Some(computer) if app.is_remote() => ui::line(&computer.to_string()),
        _ => "this computer".into(),
    }
}

pub fn view(app: &App, k: &Kit, dungeon: &Dungeon, busy: bool, layer: &mut Vec<El>) -> Vec<El> {
    let here = here(app);
    let mut parts = Vec::new();
    if cannot_connect(app, dungeon) {
        let repair = super::act(k, &dungeon.name, "Repair", Look::Plain, busy, super::start);
        let callout = Callout::warning()
            .title("Apps cannot connect right now")
            .description("Dungeon can set up the connection again. Nothing stops.")
            .trailing(repair);
        parts.push(ui::notice(k, callout));
    }
    let starts = if dungeon.is_running() {
        ""
    } else {
        " This starts the dungeon."
    };
    let other = if app.is_remote() {
        "Such as the one you are at now."
    } else {
        "Such as your laptop, over SSH."
    };
    let places = [
        (
            false,
            format!("On {here}"),
            format!("In OpenCode Desktop, Claude Desktop, VS Code or a terminal.{starts}"),
        ),
        (
            true,
            "From another computer".to_owned(),
            format!("{other}{starts}"),
        ),
    ];
    let guide = app.dungeons.page.guide.as_ref();
    let mut rows = Vec::new();
    for (remote, title, about) in places {
        let guide = guide.filter(|guide| guide.remote == remote);
        let show = show_button(k, dungeon, &title, remote, guide.is_some(), busy);
        rows.push(ui::item(k, &title, &about, show));
        rows.extend(guide.map(|guide| guide_row(k, dungeon, guide, &here, busy)));
    }
    rows.push(command(app, k, dungeon, &here));
    parts.push(ui::section(k, "Use it in other apps", rows));
    parts.extend(ssh::view(app, k, dungeon, busy, layer));
    parts
}

fn command(app: &App, k: &Kit, dungeon: &Dungeon, here: &str) -> El {
    let title = match app.is_remote() {
        true => format!("In a terminal on {here}"),
        false => "In a terminal".into(),
    };
    let value = format!("dungeon -d {}", dungeon.name);
    let about = "Opens an agent in the folder you are in.";
    let shown = text(ui::line(&value)).font(k.ty.mono).color(k.c.text_base);
    let what = "Copy the command";
    let copy = CopyButton::new(value).label(what).help(what).build(k);
    let value = row().gap(NEAR).center_y().max_w(COMMAND);
    let value = value.child(shown.wrap_anywhere().selectable(true).min_w(0.0));
    ui::item(k, &title, about, value.child(copy.key("command")))
}

fn show_button(
    k: &Kit,
    dungeon: &Dungeon,
    place: &str,
    remote: bool,
    is_open: bool,
    busy: bool,
) -> El {
    let (key, name) = match remote {
        true => ("connect-remote", dungeon.name.clone()),
        false => ("connect-local", dungeon.name.clone()),
    };
    let button = ui::button(if is_open { "Hide" } else { "Show how" }, Look::Plain);
    let button = button.disabled(busy).expanded(is_open);
    let button = button.on_press(move |app: &mut App, tx: &mut Tx| {
        if is_open {
            app.dungeons.page.guide = None;
        } else {
            connect(app, &name, remote, false, tx);
        }
    });
    let label = format!("{}: {place}", if is_open { "Hide" } else { "Show how" });
    button.build(k).label(label).key(key)
}

/// What the pasted text does.
fn effect(guide: &Guide, here: &str) -> String {
    match (guide.undo, guide.remote) {
        (false, false) => {
            "It sets up SSH, tests it, and says what to choose in each app. You can run it again \
             at any time."
                .into()
        }
        (false, true) => format!(
            "It signs in to {here} over SSH, which can ask for your password, and gives that \
             computer a key for this dungeon. Then it says what to choose in each app."
        ),
        (true, false) => {
            "It removes this dungeon from the apps. The dungeon stays as it is.".into()
        }
        (true, true) => {
            "It takes that computer's key away and removes what was set up there. The dungeon \
             stays as it is."
                .into()
        }
    }
}

fn guide_row(k: &Kit, dungeon: &Dungeon, guide: &Guide, here: &str, busy: bool) -> El {
    let mut parts = Vec::new();
    if let Some(said) = &guide.said {
        parts.push(ui::prose(k, "Dungeon has set it up:"));
        parts.push(said.view(k, "guide-said"));
    } else {
        let what = if guide.value.contains('\n') {
            "1. Copy this whole text:"
        } else {
            "1. Copy this line:"
        };
        let place = if guide.remote {
            "the other computer (on Windows, in Git Bash)"
        } else {
            here
        };
        parts.push(ui::prose(k, what));
        parts.push(ui::copyable(k, "guide-copy", "what to paste", &guide.value));
        let paste = format!("2. Paste it in a terminal on {place} and press Enter.");
        parts.push(ui::prose(k, paste));
        parts.push(ui::note(k, effect(guide, here)));
        if let Some(line) = &guide.by_address {
            let about = format!("If it does not find {here} by that name, paste this instead:");
            parts.push(ui::note(k, about).pt(NEAR));
            parts.push(ui::copyable(k, "guide-address", "the line", line));
        }
        if !guide.notes.is_empty() {
            parts.push(ui::note(k, ui::clean(&guide.notes)));
        }
    }
    if !guide.undo {
        let (name, remote) = (dungeon.name.clone(), guide.remote);
        let undo = ui::quiet(k, "Undo it instead", busy, move |app, tx| {
            connect(app, &name, remote, true, tx);
        });
        let undo = row().w_full().justify_end().child(undo.key("guide-undo"));
        parts.push(undo);
    }
    ui::block(parts).key("guide")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn printed(out: String, err: String) -> Printed {
        let cut = false;
        Printed { out, err, cut }
    }

    #[test]
    fn what_to_paste_is_told_apart_from_what_is_said_about_it() {
        let line = "eval \"$(ssh me@desk 'dungeon -d work connect remote --script')\"";
        let address = line.replace("desk", "192.168.1.5");
        let err = format!(
            "Starting dungeon \"work\" ...\n\n-- Paste this line\nRun it in a terminal on that \
             computer.\n\nnote: this needs Windows' SSH server.\n\n\nIf that computer does not \
             find the name, use the address:\n\n{address}\n\n"
        );
        let out = format!("{line}\n");
        let guide = Guide::new(true, false, &printed(out, err));
        assert_eq!(guide.value, line);
        assert_eq!(guide.by_address, Some(address));
        assert_eq!(guide.notes, "note: this needs Windows' SSH server.");
        // On Windows it is done.
        let err = "[ok] Windows apps can now reach dungeon \"work\".\n".to_owned();
        let out = String::new();
        let guide = Guide::new(false, false, &printed(out, err));
        assert!(guide.value.is_empty() && guide.by_address.is_none());
        assert!(guide.said.is_some());
    }
}
