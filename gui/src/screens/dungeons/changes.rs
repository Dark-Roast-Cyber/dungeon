//! What agents changed in a safe copy: shown, applied to the folder, or deleted with the copy.

use rune::{El, Tx, el, row, text};
use rune_kit::Kit;

use super::{Shown, task};
use crate::app::App;
use crate::cli::Printed;
use crate::dungeon::{Dungeon, Folder};
use crate::job::{self, Task, Then};
use crate::look::NEAR;
use crate::ui::{self, Look, Mark, Output};

/// Of the bar that compares added and removed lines.
const BAR: [f32; 2] = [72.0, 4.0];

/// What `dungeon diff` said about one safe copy.
pub struct Changes {
    copy: String,
    shown: Shown,
    /// None without changes, or if not all of it was read.
    sum: Option<Sum>,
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

    /// With the lines beside it, and a bar of how many were added and removed.
    fn view(&self, k: &Kit) -> El {
        let words = text(self.words()).font(k.ty.ui_medium);
        let words = words.color(k.c.text_base).wrap().grow(1.0).min_w(0.0);
        let line = row().w_full().gap(NEAR).center_y().child(words);
        let [added, removed] = self.lines;
        if added + removed == 0 {
            return line;
        }
        let count = |shown: String, color| text(shown).font(k.ty.small).color(color);
        let [width, height] = BAR;
        let green = width * added as f32 / (added + removed) as f32;
        let part = |width: f32, color| el().size(width, height).fill(color);
        let bar = row()
            .clip_rounded(height / 2.0)
            .child(part(green, k.c.success.icon))
            .child(part(width - green, k.c.danger.icon));
        let told = format!("{} added, {removed} removed", ui::count(added, "line"));
        let lines = row()
            .gap(NEAR)
            .center_y()
            .child(count(format!("+{added}"), k.c.success.fg))
            .child(count(format!("\u{2212}{removed}"), k.c.danger.fg))
            .child(bar.a11y_hidden());
        line.child(lines.role("img").label(told))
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

/// The files first, then what Dungeon says about them, and last what is in them.
fn arrange(printed: &Printed) -> (Option<Sum>, Output) {
    let (files, contents) = files(&printed.out);
    let sum = Sum::new(files, contents);
    let parts = match files {
        "" => ["No changes.", printed.err.trim(), contents],
        files => [files, printed.err.trim(), contents],
    };
    let parts: Vec<&str> = parts.into_iter().filter(|part| !part.is_empty()).collect();
    let all = Printed {
        out: parts.join("\n\n"),
        err: String::new(),
        cut: printed.cut,
    };
    // The files come last, so without the end they are not known.
    let known = !files.is_empty() && !printed.cut;
    (known.then_some(sum), Output::new(&all, mark))
}

/// Show them below the row of `copy`.
pub fn read(app: &mut App, name: &str, copy: &str) {
    let args = [&format!("--dungeon={name}"), "diff", "--", copy];
    app.dungeons.page.changes = Some(Changes {
        copy: copy.to_owned(),
        shown: Shown::Reading,
        sum: None,
    });
    let (about, copy) = (name.to_owned(), copy.to_owned());
    app.print(&args, move |app, result, _| {
        let page = &mut app.dungeons.page;
        let changes = page.changes.as_mut().filter(|changes| changes.copy == copy);
        let Some(changes) = changes.filter(|_| page.name == about) else {
            return;
        };
        (changes.sum, changes.shown) = match result {
            Ok(printed) => {
                let (sum, output) = arrange(&printed);
                (sum, Shown::Text(output))
            }
            Err(problem) => (None, Shown::Failed(problem)),
        };
    });
}

pub fn apply(app: &mut App, name: &str, copy: &Folder, tx: &mut Tx) {
    app.dungeons.page.changes = None;
    let verb = [
        "Apply the changes in",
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
    let changes = changes.filter(|changes| copy.is_copy() && changes.copy == copy.name)?;
    let sum = changes
        .sum
        .as_ref()
        .map(|sum| sum.view(k).key("changes-sum"));
    let text = changes.shown.view(k, "changes-text");
    let close = ui::button("Close", Look::Plain);
    let close = close.on_press(|app: &mut App, _: &mut Tx| app.dungeons.page.changes = None);
    let (name, copy) = (dungeon.name.clone(), copy.clone());
    let take = ui::button("Apply changes…", Look::Plain).disabled(busy);
    let take = take.on_press(move |app: &mut App, tx: &mut Tx| apply(app, &name, &copy, tx));
    let buttons = row()
        .w_full()
        .justify_end()
        .gap(NEAR)
        .child(close.build(k).key("changes-close"))
        .child(take.build(k).key("changes-apply"));
    let parts = sum.into_iter().chain([text, buttons]);
    Some(ui::block(parts).key("changes"))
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

    #[test]
    fn what_was_not_read_to_its_end_is_not_counted() {
        let printed = |cut| Printed {
            out: format!("{CONTENTS}M\tsrc/main.rs\n"),
            err: "1 change can be applied.\n".into(),
            cut,
        };
        assert!(arrange(&printed(true)).0.is_none());
        assert!(arrange(&printed(false)).0.is_some());
    }
}
