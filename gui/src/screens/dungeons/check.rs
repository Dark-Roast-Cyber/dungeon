//! The check for problems. `dungeon doctor` prints text, and its lines become a list: whether
//! each is fine, and what to do if it is not. Nothing it says is left out: text that does not
//! look like that is shown as it is.

use rune::{El, Tx, col, el, icon, row, text};
use rune_kit::{Kit, glyphs};

use super::act;
use crate::app::App;
use crate::cli::{Printed, Problem};
use crate::dungeon::Dungeon;
use crate::job;
use crate::look::{GAP, HAIR, NEAR};
use crate::ui::{self, Look, Output};

pub enum Checked {
    Reading,
    Found(Findings),
    /// It said something else.
    Text(Output),
    Failed(Problem),
}

#[derive(Debug, Default, PartialEq)]
pub struct Findings {
    groups: Vec<(String, Vec<Finding>)>,
    /// "1 problem found."
    result: String,
}

#[derive(Debug, PartialEq)]
struct Finding {
    mark: Mark,
    text: String,
    /// What to do, or the rest of a note.
    more: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Mark {
    Good,
    Bad,
    Note,
}

const MARKS: [(&str, Mark); 4] = [
    ("[ok] ", Mark::Good),
    ("[failed] ", Mark::Bad),
    ("note: ", Mark::Note),
    ("warning: ", Mark::Bad),
];

impl Findings {
    /// None if `text` starts in a way this does not know.
    fn new(text: &str) -> Option<Self> {
        let mut found = Self::default();
        for line in text.lines().filter(|line| !line.trim().is_empty()) {
            if let Some(title) = line.strip_prefix("-- ") {
                found.groups.push((ui::line(title), Vec::new()));
                continue;
            }
            let (_, group) = found.groups.last_mut()?;
            let marks = MARKS.iter();
            let mut marks =
                marks.filter_map(|(start, mark)| Some((line.strip_prefix(start)?, mark)));
            if let Some((words, mark)) = marks.next() {
                group.push(Finding {
                    mark: *mark,
                    text: ui::clean(words),
                    more: String::new(),
                });
            } else {
                let more = &mut group.last_mut()?.more;
                if !more.is_empty() {
                    more.push(' ');
                }
                more.push_str(&ui::clean(line.trim()));
            }
        }
        // The last line counts the problems.
        let (_, last) = found.groups.last_mut()?;
        if last
            .last()
            .is_some_and(|last| last.text.ends_with(" found."))
        {
            found.result = last.pop()?.text;
        }
        Some(found)
    }

    fn view(&self, k: &Kit) -> El {
        let mut all = col().w_full().gap(GAP).key("check-list");
        for (title, findings) in &self.groups {
            let title = text(title.clone()).font(k.ty.ui).color(k.c.text_muted);
            let group = col().w_full().gap(NEAR).child(title.wrap());
            all = all.child(group.children(findings.iter().map(|finding| finding.view(k))));
        }
        all
    }
}

impl Finding {
    fn view(&self, k: &Kit) -> El {
        let (glyph, color, says) = match self.mark {
            Mark::Good => (&glyphs::CHECK, k.c.success.icon, "Fine"),
            Mark::Bad => (&glyphs::CLOSE, k.c.danger.icon, "Problem"),
            Mark::Note => (&glyphs::INFO, k.c.icon_muted, "Note"),
        };
        let mark = icon(glyph, 14.0).color(color);
        let mark = el().size(16.0, 18.0).center().child(mark).label(says);
        let mut words = col().grow(1.0).min_w(0.0).gap(HAIR);
        words = words.child(ui::coded(k, &self.text, k.ty.ui, k.c.text_base));
        if !self.more.is_empty() {
            words = words.child(ui::words(k, &self.more));
        }
        row()
            .w_full()
            .gap(NEAR)
            .items_start()
            .child(mark)
            .child(words)
    }
}

pub fn start(app: &mut App, name: &str) {
    app.dungeons.page.checked = Some(Checked::Reading);
    let about = name.to_owned();
    let args = [&format!("--dungeon={name}"), "doctor"];
    app.print(&args, move |app, result, _| {
        if app.dungeons.page.name != about {
            return;
        }
        let found = |printed: &Printed| {
            let text = format!("{}\n{}", printed.out, printed.err);
            let found = (!printed.cut).then_some(text);
            match found.and_then(|text| Findings::new(&text)) {
                Some(found) => Checked::Found(found),
                None => Checked::Text(Output::new(printed, |_| None)),
            }
        };
        app.dungeons.page.checked = Some(match result {
            Ok(printed) => found(&printed),
            // It fails when it finds a problem, and has said which.
            Err(Problem::Said(out)) => found(&Printed {
                out,
                ..Printed::default()
            }),
            Err(problem) => Checked::Failed(problem),
        });
    });
}

pub fn view(app: &App, k: &Kit, dungeon: &Dungeon) -> El {
    let checked = app.dungeons.page.checked.as_ref();
    let reading = matches!(checked, Some(Checked::Reading));
    let check = act(
        k,
        &dungeon.name,
        "Check",
        Look::Plain,
        reading,
        |app, name, _| {
            start(app, name);
        },
    );
    let mut control = row().gap(NEAR).center_y();
    if let Some(Checked::Found(found)) = checked {
        control = control.child(ui::note(k, found.result.clone()));
    }
    if checked.is_some() && !reading {
        let close = ui::button("Close", Look::Plain);
        let close = close.on_press(|app: &mut App, _: &mut Tx| app.dungeons.page.checked = None);
        control = control.child(close.build(k).key("check-close"));
    }
    let shown = checked.map(|checked| match checked {
        Checked::Reading => ui::note(k, "Checking …").role("status"),
        Checked::Found(found) => found.view(k),
        Checked::Text(text) => text.view(k, "check-text"),
        Checked::Failed(problem) => ui::banner(k, "That did not work", &job::told(problem), []),
    });
    let rows = shown.map(|shown| ui::block([shown]).key("checked"));
    ui::section_with(k, "Check for problems", control.child(check), rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finding(mark: Mark, text: &str, more: &str) -> Finding {
        let (text, more) = (text.into(), more.into());
        Finding { mark, text, more }
    }

    #[test]
    fn what_was_checked_is_a_list_and_nothing_is_left_out() {
        let text = "\n-- This computer\n[ok] ssh is installed\n[failed] config.toml: line 2\n  | x\n\
                    note: you are connected over SSH.\n  Signing in takes a step.\n\n\
                    -- Dungeon \"work\"\n[failed] it runs with your settings\n    Apply them with \
                    `dungeon reload`.\n\n[failed] 2 problems found.\n";
        let found = Findings::new(text).unwrap();
        let here = vec![
            finding(Mark::Good, "ssh is installed", ""),
            finding(Mark::Bad, "config.toml: line 2", "| x"),
            finding(
                Mark::Note,
                "you are connected over SSH.",
                "Signing in takes a step.",
            ),
        ];
        let there = vec![finding(
            Mark::Bad,
            "it runs with your settings",
            "Apply them with `dungeon reload`.",
        )];
        let groups = vec![
            ("This computer".to_owned(), here),
            ("Dungeon \"work\"".to_owned(), there),
        ];
        let result = "2 problems found.".to_owned();
        assert_eq!(found, Findings { groups, result });
        for other in ["", "Something else", "-- Title\nno mark"] {
            assert_eq!(Findings::new(other), None, "{other}");
        }
    }
}
