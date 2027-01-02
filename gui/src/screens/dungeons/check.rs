//! The check for problems. `dungeon doctor` prints text, and its lines become a list: a row for
//! each problem, with what to do, and below them what is fine. Text that does not look like that
//! is shown as it is.

use rune::{El, Tx, col, el, icon, row};
use rune_kit::{Kit, glyphs};

use super::{Press, act};
use crate::app::App;
use crate::cli::{Printed, Problem};
use crate::dungeon::Dungeon;
use crate::job;
use crate::look::{HAIR, NEAR, TIGHT};
use crate::ui::{self, Look, Output};

pub enum Checked {
    /// By the turn: one that was asked before is not taken for it.
    Reading(u32),
    Found(Findings),
    /// It said something else.
    Text(Output),
    Failed(Problem),
}

#[derive(Debug, Default, PartialEq)]
pub struct Findings {
    /// As Dungeon has them, without its headings: each says what it is about.
    all: Vec<Finding>,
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
        let (mut found, mut headed) = (Self::default(), false);
        for line in text.lines().filter(|line| !line.trim().is_empty()) {
            if line.starts_with("-- ") {
                headed = true;
                continue;
            }
            if !headed {
                return None;
            }
            let marks = MARKS.iter();
            let mut marks =
                marks.filter_map(|(start, mark)| Some((line.strip_prefix(start)?, mark)));
            if let Some((words, mark)) = marks.next() {
                found.all.push(Finding {
                    mark: *mark,
                    text: ui::sentence(&ui::clean(words)),
                    more: String::new(),
                });
            } else {
                let more = &mut found.all.last_mut()?.more;
                if !more.is_empty() {
                    more.push(' ');
                }
                more.push_str(&ui::clean(line.trim()));
            }
        }
        // The last line counts the problems.
        if found.all.last()?.text.ends_with(" found.") {
            found.result = found.all.pop()?.text;
        }
        Some(found)
    }

    fn rows(&self, k: &Kit) -> Vec<El> {
        let of = |mark| self.all.iter().filter(move |finding| finding.mark == mark);
        let alone = of(Mark::Bad).chain(of(Mark::Note));
        let mut rows: Vec<El> = alone.map(|one| ui::block([one.view(k)])).collect();
        let fine: Vec<El> = of(Mark::Good).map(|one| one.view(k)).collect();
        if !fine.is_empty() {
            let fine = col().w_full().gap(TIGHT).children(fine);
            rows.push(ui::block([fine.key("check-fine")]));
        }
        rows
    }
}

impl Finding {
    fn view(&self, k: &Kit) -> El {
        let (glyph, color, says) = match self.mark {
            Mark::Good => (&glyphs::CHECK, k.c.success.icon, "Fine"),
            Mark::Bad => (&glyphs::CLOSE, k.c.danger.icon, "Problem"),
            Mark::Note => (&glyphs::INFO, k.c.icon_muted, "Note"),
        };
        let (font, ink) = match self.mark {
            Mark::Bad => (k.ty.ui_medium, k.c.text_base),
            Mark::Good | Mark::Note => (k.ty.ui, k.c.text_muted),
        };
        let mark = icon(glyph, 14.0).color(color);
        let mark = el().size(16.0, 18.0).center().child(mark).label(says);
        let mut words = col().grow(1.0).min_w(0.0).gap(HAIR);
        words = words.child(ui::coded(k, &self.text, font, ink));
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
    let turn = app.dungeons.next_turn();
    app.dungeons.page.checked = Some(Checked::Reading(turn));
    let about = name.to_owned();
    let args = [&format!("--dungeon={name}"), "doctor"];
    app.print(&args, move |app, result, _| {
        let page = &app.dungeons.page;
        // It was closed, or a command has ended since.
        let waits = matches!(page.checked, Some(Checked::Reading(now)) if now == turn);
        if page.name != about || !waits {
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
    let reading = matches!(checked, Some(Checked::Reading(_)));
    let label = match checked {
        None | Some(Checked::Reading(_)) => "Check",
        Some(_) => "Check again",
    };
    let run: Press = |app, name, _| start(app, name);
    let check = act(k, &dungeon.name, label, Look::Plain, reading, run).key("check");
    let mut control = row().gap(NEAR).center_y();
    if let Some(Checked::Found(found)) = checked {
        control = control.child(ui::note(k, found.result.clone()));
    }
    if checked.is_some() && !reading {
        let close = ui::button("Hide", Look::Plain);
        let close = close.on_press(|app: &mut App, _: &mut Tx| app.dungeons.page.checked = None);
        control = control.child(close.build(k).key("check-close"));
    }
    let rows = match checked {
        None => vec![],
        Some(Checked::Reading(_)) => {
            let words = ui::note(k, "Checking …").role("status");
            vec![ui::block([words])]
        }
        Some(Checked::Found(found)) => found.rows(k),
        Some(Checked::Text(text)) => vec![ui::block([text.view(k, "check-text")])],
        Some(Checked::Failed(problem)) => {
            let title = "The check did not work";
            vec![ui::block([ui::banner(k, title, &job::told(problem), [])])]
        }
    };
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
                    -- Dungeon \"work\"\n[failed] some changes wait\n    Apply them with \
                    `dungeon reload`.\n\n[failed] 2 problems found.\n";
        let found = Findings::new(text).unwrap();
        let over = "You are connected over SSH.";
        let all = vec![
            finding(Mark::Good, "Ssh is installed", ""),
            finding(Mark::Bad, "Config.toml: line 2", "| x"),
            finding(Mark::Note, over, "Signing in takes a step."),
            finding(
                Mark::Bad,
                "Some changes wait",
                "Apply them with `dungeon reload`.",
            ),
        ];
        let result = "2 problems found.".to_owned();
        assert_eq!(found, Findings { all, result });
        for other in ["", "Something else", "-- Title\nno mark"] {
            assert_eq!(Findings::new(other), None, "{other}");
        }
    }
}
