//! What agents changed in a safe copy: shown, applied to the folder, or deleted with the copy.

use rune::{El, Tx, row, text};
use rune_kit::Kit;

use super::task;
use crate::app::App;
use crate::cli::{Printed, Problem};
use crate::dungeon::{Dungeon, Folder};
use crate::job::{self, Task, Then};
use crate::look::NEAR;
use crate::ui::{self, Look, Mark, Output};

/// What `dungeon diff` said about one safe copy.
pub struct Changes {
    copy: String,
    /// Of the last time it was asked: an answer from before is not taken for it.
    turn: u32,
    read: Read,
}

enum Read {
    Busy,
    Done(Found),
    Failed(Problem),
}

struct Found {
    /// How many files were changed, in words.
    files: String,
    /// Lines added and removed, if all was read.
    lines: [usize; 2],
    text: Option<Output>,
    /// As far as is known, there is something to apply.
    some: bool,
}

#[derive(Debug, Default, PartialEq)]
struct Sum {
    added: usize,
    changed: usize,
    deleted: usize,
    /// Changed in the folder too. Dungeon leaves those alone.
    both: usize,
    /// Lines added and removed.
    lines: [usize; 2],
}

/// `diff` ends with a line for each file: a letter, a tab and its name. Nothing before it looks
/// like that: a line of a file starts with a space, `+` or `-`.
fn files(out: &str) -> (&str, &str) {
    let out = out.trim_end();
    let is_file = |line: &str| matches!(line.as_bytes(), [b'A' | b'M' | b'D' | b'C', b'\t', ..]);
    let lines = out.rsplit('\n').take_while(|line| is_file(line));
    let size: usize = lines.map(|line| line.len() + 1).sum();
    let (contents, files) = out.split_at(out.len().saturating_sub(size));
    (files.trim_start(), contents.trim_end())
}

impl Sum {
    fn new(files: &str, contents: &str) -> Self {
        let count = |text: &str, first: char| text.lines().filter(|l| l.starts_with(first)).count();
        Self {
            added: count(files, 'A'),
            changed: count(files, 'M'),
            deleted: count(files, 'D'),
            both: count(files, 'C'),
            lines: ['+', '-'].map(|first| count(contents, first)),
        }
    }

    /// "1 file added, 2 changed"
    fn words(&self) -> String {
        let kinds = [
            (self.added, "added"),
            (self.changed, "changed"),
            (self.deleted, "deleted"),
            (self.both, "changed in your folder too"),
        ];
        let mut words = String::new();
        for (count, kind) in kinds.into_iter().filter(|(count, _)| *count > 0) {
            words.push_str(&match words.is_empty() {
                true => format!("{} {kind}", ui::count(count, "file")),
                false => format!(", {count} {kind}"),
            });
        }
        words
    }
}

/// Of a line of a diff. Each file starts with `== modified: NAME`.
fn mark(line: &str) -> Option<Mark> {
    match line.as_bytes().first() {
        Some(b'+') => Some(Mark::Good),
        Some(b'-') => Some(Mark::Bad),
        _ => line.starts_with("== ").then_some(Mark::Title),
    }
}

/// What Dungeon says about the files, and what is in them, which starts with their names.
fn arrange(printed: &Printed) -> Found {
    let (files, contents) = files(&printed.out);
    let sum = Sum::new(files, contents);
    // The files come last, so without the end they are not known.
    let (told, lines) = match files {
        _ if printed.cut => ("The changes are too long to read all".into(), [0, 0]),
        "" => ("No files changed".into(), [0, 0]),
        _ => (sum.words(), sum.lines),
    };
    // Without Git there are only names. Else Dungeon speaks only of those "marked C".
    let named = files.lines();
    let named = named.filter(|line| contents.is_empty() || line.starts_with('C'));
    let named = named.collect::<Vec<_>>().join("\n");
    let parts = [named.as_str(), printed.err.trim(), contents].into_iter();
    let parts: Vec<&str> = parts.filter(|part| !part.is_empty()).collect();
    let all = Printed {
        // A file can have a sequence that would hide something in a terminal: show it.
        out: parts.join("\n\n").replace('\u{1b}', "?"),
        err: String::new(),
        cut: printed.cut,
    };
    Found {
        files: told,
        lines,
        some: printed.cut || !files.is_empty(),
        text: (all.cut || !all.out.is_empty()).then(|| Output::new(&all, mark)),
    }
}

/// Whether the changes in `copy` show.
pub fn is_open(app: &App, copy: &Folder) -> bool {
    let changes = app.dungeons.page.changes.as_ref();
    changes.is_some_and(|changes| copy.is_copy() && changes.copy == copy.name)
}

/// Show them below the row of `copy`, or hide them.
pub fn toggle(app: &mut App, name: &str, copy: &Folder) {
    if is_open(app, copy) {
        app.dungeons.page.changes = None;
    } else {
        read(app, name, &copy.name);
    }
}

/// An agent or a command can have changed what shows.
pub fn read_again(app: &mut App) {
    let page = &app.dungeons.page;
    if let Some(copy) = page.changes.as_ref().map(|changes| changes.copy.clone()) {
        let name = page.name.clone();
        read(app, &name, &copy);
    }
}

pub fn read(app: &mut App, name: &str, copy: &str) {
    let args = [&format!("--dungeon={name}"), "diff", "--", copy];
    let turn = app.dungeons.next_turn();
    app.dungeons.page.changes = Some(Changes {
        copy: copy.to_owned(),
        turn,
        read: Read::Busy,
    });
    let about = name.to_owned();
    app.print(&args, move |app, result, _| {
        let page = &mut app.dungeons.page;
        let changes = page.changes.as_mut().filter(|changes| changes.turn == turn);
        if let Some(changes) = changes.filter(|_| page.name == about) {
            changes.read = match result {
                Ok(printed) => Read::Done(arrange(&printed)),
                Err(problem) => Read::Failed(problem),
            };
        }
    });
}

pub fn apply(app: &mut App, name: &str, copy: &Folder, tx: &mut Tx) {
    app.dungeons.page.changes = None;
    let verb = [
        "Apply the changes of",
        "Applying the changes in",
        "Applied the changes in",
    ];
    // It says where a branch is, or what it left alone.
    let then = Then {
        tells: true,
        ..Then::default()
    };
    let task = about_copy(name, "apply", copy, verb);
    job::start_then(app, task, then, tx);
}

pub fn discard(app: &mut App, name: &str, copy: &Folder, tx: &mut Tx) {
    app.dungeons.page.changes = None;
    let verb = [
        "Delete the safe copy",
        "Deleting the safe copy",
        "Deleted the safe copy",
    ];
    let task = about_copy(name, "discard", copy, verb);
    job::start(app, task, tx);
}

/// `args` about one safe copy, by its name: a folder can have several.
fn about_copy(name: &str, command: &str, copy: &Folder, verb: [&str; 3]) -> Task {
    let [ask, doing, done] = verb;
    let shown = ui::line(&copy.name);
    Task {
        asks: format!("{ask} {shown}?"),
        doing: format!("{doing} {shown}"),
        done: format!("{done} {shown}."),
        ..task(name, &[command, "--", &copy.name], [""; 3])
    }
}

/// Below the row of `copy`, if its changes are what shows.
pub fn view(app: &App, k: &Kit, dungeon: &Dungeon, copy: &Folder, busy: bool) -> Option<El> {
    let changes = app.dungeons.page.changes.as_ref();
    let changes = changes.filter(|_| is_open(app, copy))?;
    let parts = match &changes.read {
        Read::Busy => vec![ui::note(k, "Reading the changes …").role("status")],
        Read::Failed(problem) => {
            let title = format!("Could not read the changes in {}", ui::line(&copy.name));
            vec![ui::banner(k, &title, &job::told(problem), [])]
        }
        Read::Done(found) => {
            let text = found.text.as_ref().map(|text| text.view(k, "changes-text"));
            let heading = heading(k, dungeon, copy, found, busy);
            [heading].into_iter().chain(text).collect()
        }
    };
    Some(ui::block(parts).key("changes"))
}

fn heading(k: &Kit, dungeon: &Dungeon, copy: &Folder, found: &Found, busy: bool) -> El {
    let files = text(found.files.clone()).font(k.ty.ui_medium);
    let files = files.color(k.c.text_base).wrap().grow(1.0).min_w(0.0);
    let mut line = row().w_full().gap(NEAR).center_y().child(files);
    let [added, removed] = found.lines;
    if added + removed > 0 {
        let count = |shown: String, color| text(shown).font(k.ty.small).color(color);
        let told = format!("{} added, {removed} removed", ui::count(added, "line"));
        let lines = row()
            .pr(NEAR)
            .gap(NEAR)
            .child(count(format!("+{added}"), k.c.success.fg))
            .child(count(format!("\u{2212}{removed}"), k.c.danger.fg));
        line = line.child(lines.role("img").label(told));
    }
    if !found.some {
        return line;
    }
    let (name, copy) = (dungeon.name.clone(), copy.clone());
    let take = ui::button("Apply changes…", Look::Plain).disabled(busy);
    let take = take.on_press(move |app: &mut App, tx: &mut Tx| apply(app, &name, &copy, tx));
    line.child(take.build(k).key("changes-apply"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONTENTS: &str = "== modified: src/main.rs\n@@ -1,2 +1,3 @@\n fn main() {\n-A\tb\n+A\tb\n+c\n\n\
        == added: notes.md\n@@ -0,0 +1 @@\n+M\tnotes\n\n";

    #[test]
    fn the_files_are_told_apart_from_what_is_in_them() {
        let list = "M\tsrc/main.rs\nA\tnotes.md\nC\tREADME.md\t(changed in both)";
        let all = format!("{CONTENTS}{list}\n");
        let (named, contents) = files(&all);
        assert_eq!((named, contents), (list, CONTENTS.trim_end()));
        let sum = Sum::new(named, contents);
        assert_eq!(
            sum.words(),
            "1 file added, 1 changed, 1 changed in your folder too"
        );
        assert_eq!(sum.lines, [3, 1]);
        // Without Git there are only the files.
        assert_eq!(files("D\ta\nD\tb\n"), ("D\ta\nD\tb", ""));
        assert_eq!(Sum::new("D\ta\nD\tb", "").words(), "2 files deleted");
        assert_eq!(files(""), ("", ""));
    }

    #[test]
    fn what_each_line_is_shows() {
        let first = CONTENTS.lines().map(mark);
        let (good, bad) = (Some(Mark::Good), Some(Mark::Bad));
        let wanted = [Some(Mark::Title), None, None, bad, good, good, None];
        assert_eq!(first.take(7).collect::<Vec<_>>(), wanted);
    }

    fn found(out: &str, err: &str, cut: bool) -> Found {
        let (out, err) = (out.to_owned(), err.to_owned());
        arrange(&Printed { out, err, cut })
    }

    #[test]
    fn what_was_not_read_to_its_end_is_not_counted_and_not_called_empty() {
        let all = format!("{CONTENTS}M\tsrc/main.rs\n");
        let whole = found(&all, "1 change can be applied.\n", false);
        assert_eq!((&*whole.files, whole.lines), ("1 file changed", [3, 1]));
        let none = found("", "", false);
        assert!(none.files == "No files changed" && none.text.is_none());
        for out in ["", CONTENTS, &all] {
            let part = found(out, "", true);
            let told = ("The changes are too long to read all", [0, 0]);
            assert_eq!((&*part.files, part.lines), told, "{out}");
        }
    }

    #[test]
    fn names_show_only_where_nothing_else_has_them() {
        let text = |out: &str, err: &str| {
            let found = found(out, err, false);
            found.text.unwrap().text().to_owned()
        };
        let files = "M\tsrc/main.rs\nC\tREADME.md\t(changed in both)\n";
        let all = text(
            &format!("{CONTENTS}{files}"),
            "1 file marked C also changed.",
        );
        let start =
            "C    README.md    (changed in both)\n\n1 file marked C also changed.\n\n== mod";
        assert!(all.starts_with(start), "{all}");
        assert!(!all.contains("M    src/main.rs"), "{all}");
        assert!(text("D\ta\nD\tb\n", "install Git").starts_with("D    a\nD    b\n\ninstall"));
        assert_eq!(
            text("== added: a\n@@ @@\n+\u{1b}[8mx\n", ""),
            "== added: a\n@@ @@\n+?[8mx"
        );
    }
}
