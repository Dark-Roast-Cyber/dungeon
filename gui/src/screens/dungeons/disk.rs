//! What a dungeon keeps on disk, as `dungeon usage --json --disk` tells. Measuring can take a
//! minute, so it is asked only while its tab shows, and when something may have changed.

use std::collections::BTreeMap;

use rune::{El, el, row, text};
use rune_kit::Kit;
use serde::Deserialize;

use super::Tab;
use super::usage::gigabytes;
use crate::app::App;
use crate::cli::Problem;
use crate::dungeon::Dungeon;
use crate::job;
use crate::look::GAP;
use crate::ui;

/// The widths of a name and of a size beside the bar, and how high that is.
const NAME: f32 = 88.0;
const SIZE: f32 = 56.0;
const BAR: f32 = 6.0;

/// By the name of the dungeon.
#[derive(Default)]
pub struct State(BTreeMap<String, Measured>);

#[derive(Default)]
struct Measured {
    sizes: Option<Sizes>,
    /// Why there are none.
    problem: Option<String>,
    busy: bool,
    /// A command has ended while it was measured: what comes may be from before.
    stale: bool,
    /// It was asked and nothing has happened since.
    fresh: bool,
}

/// In bytes. Null is unknown.
#[derive(Debug, Clone, Copy, Deserialize)]
struct Sizes {
    home: Option<u64>,
    copies: Option<u64>,
    image: Option<u64>,
}

#[derive(Deserialize)]
struct Usage {
    dungeons: Vec<Used>,
}

#[derive(Deserialize)]
struct Used {
    name: String,
    disk: Option<Sizes>,
}

impl Sizes {
    fn all(self) -> [(&'static str, Option<u64>); 3] {
        [
            ("Home", self.home),
            ("Safe copies", self.copies),
            ("System image", self.image),
        ]
    }
}

impl State {
    /// A command has ended, or the user asks.
    pub fn changed(&mut self) {
        for measured in self.0.values_mut() {
            (measured.fresh, measured.stale) = (false, measured.busy);
        }
    }
}

/// The tab shows.
pub fn read(app: &mut App, name: &str) {
    let measured = app.dungeons.disk.0.entry(name.to_owned()).or_default();
    if measured.busy || measured.fresh {
        return;
    }
    (measured.busy, measured.fresh) = (true, true);
    let about = name.to_owned();
    // In this order an older Dungeon complains of `--json`, which says that it is older.
    let args = [&format!("--dungeon={name}"), "usage", "--json", "--disk"];
    app.read(&args, move |app, usage: Result<Usage, Problem>, _| {
        let measured = app.dungeons.disk.0.entry(about.clone()).or_default();
        measured.busy = false;
        (measured.sizes, measured.problem) = match usage {
            Ok(usage) => {
                let used = usage.dungeons.into_iter().find(|used| used.name == about);
                let sizes = used.and_then(|used| used.disk);
                let sizes = sizes.filter(|sizes| sizes.all().iter().any(|(_, s)| s.is_some()));
                let why = "Dungeon could not measure it.";
                (sizes, sizes.is_none().then(|| why.into()))
            }
            // An older Dungeon cannot tell: then there is nothing here.
            Err(Problem::TooOld) => (None, None),
            Err(problem) => (None, Some(job::told(&problem))),
        };
        // If not, it is measured again when the tab is opened again.
        measured.fresh = measured.problem.is_none() && !measured.stale;
        let stale = std::mem::take(&mut measured.stale);
        let page = &app.dungeons.page;
        if stale && page.tab == Tab::Details && page.name == about {
            read(app, &about);
        }
    });
}

pub fn view(app: &App, k: &Kit, dungeon: &Dungeon) -> Option<El> {
    let measured = app.dungeons.disk.0.get(&dungeon.name)?;
    let rows = match (&measured.sizes, &measured.problem) {
        (Some(sizes), _) => bars(k, *sizes)?,
        _ if measured.busy => vec![ui::note(k, "Measuring …").role("status")],
        (None, Some(problem)) => {
            vec![ui::banner(
                k,
                "Could not measure the disk space",
                problem,
                [],
            )]
        }
        (None, None) => return None,
    };
    Some(ui::section(k, "Disk space", [ui::block(rows)]).key("disk-space"))
}

/// None for a dungeon that was never started.
fn bars(k: &Kit, sizes: Sizes) -> Option<Vec<El>> {
    let all = sizes.all();
    let most = all.iter().filter_map(|(_, size)| *size).max();
    let most = most.filter(|most| *most > 0)?;
    let shown = all.iter().filter(|one| **one != ("Safe copies", Some(0)));
    let mut rows: Vec<El> = shown.map(|one| bar(k, *one, most)).collect();
    let about =
        "The home has the logins, sessions and agents. Other dungeons can share the system image.";
    rows.push(ui::note(k, about));
    Some(rows)
}

fn bar(k: &Kit, (name, size): (&str, Option<u64>), most: u64) -> El {
    let words = |words: String, color| text(words).font(k.ty.ui).color(color);
    let share = size.unwrap_or_default() as f32 / most as f32;
    let bar = el().w_frac(share).h(BAR).radius(BAR / 2.0);
    let bar = bar.fill(k.c.icon_accent).a11y_hidden();
    let size = size.map_or("\u{2013}".into(), |size| {
        gigabytes((size as f64 / 1e9) as f32)
    });
    let name = words(name.into(), k.c.text_muted);
    let size = words(size, k.c.text_base);
    row()
        .w_full()
        .gap(GAP)
        .center_y()
        .child(row().w(k.text_size(NAME)).child(name))
        .child(row().grow(1.0).min_w(0.0).child(bar))
        .child(row().w(k.text_size(SIZE)).justify_end().child(size))
}

#[cfg(test)]
mod tests {
    use crate::app::testing::{app, runtime, says, settle};
    use crate::cli::Problem;
    use crate::fake::{DISK, Fake};

    const READ: &str = "--dungeon=work usage --json --disk";

    #[test]
    fn it_is_measured_when_the_tab_opens_and_not_again_until_something_changes() {
        let mut runtime = runtime(app(Fake::new()));
        let count = |runtime: &rune::Runtime<crate::app::App>| runtime.state.fake().count(READ);
        assert_eq!(count(&runtime), 0);
        for _ in 0..2 {
            runtime.click("details");
            settle(&mut runtime);
            for _ in 0..20 {
                runtime.frame(1.0);
            }
            runtime.click("work");
            settle(&mut runtime);
        }
        assert_eq!(count(&runtime), 1);
        runtime.update(|app, _| app.changed());
        settle(&mut runtime);
        assert_eq!(count(&runtime), 1);
        runtime.click("details");
        settle(&mut runtime);
        assert_eq!(count(&runtime), 2);
        // While it shows, F5 and the end of a command measure it again.
        runtime.key(rune::Key::Function(5).into());
        settle(&mut runtime);
        assert_eq!(count(&runtime), 3);
    }

    #[test]
    fn a_command_that_ends_while_it_is_measured_has_it_measured_again() {
        let mut runtime = runtime(app(Fake::new()));
        runtime.click("details");
        runtime.update(|app, _| app.changed());
        settle(&mut runtime);
        assert_eq!(runtime.state.fake().count(READ), 2);
        assert!(says(&runtime).contains("Home | 2.3 GB"));
    }

    #[test]
    fn what_is_not_known_is_not_drawn_as_nothing() {
        let some = DISK.replace("\"home\":2310000000", "\"home\":null");
        let some = some.replace("184000000", "0");
        let mut runtime = runtime(app(Fake::new().answers("usage --json --disk", &some)));
        runtime.click("details");
        settle(&mut runtime);
        let shown = says(&runtime);
        let rows = "Home | \u{2013} | System image | 1.4 GB";
        assert!(shown.contains(rows), "{shown}");
    }

    #[test]
    fn a_measure_that_failed_says_so_and_is_tried_again() {
        let null = DISK.replace("2310000000", "null");
        let null = null
            .replace("184000000", "null")
            .replace("1420000000", "null");
        let why = Problem::Said("the volume is gone".into());
        let wrong = Fake::new().refuses("usage --json --disk", why);
        for (fake, told) in [
            (wrong, "The volume is gone"),
            (
                Fake::new().answers("usage --json --disk", &null),
                "Dungeon could not measure it.",
            ),
        ] {
            let mut runtime = runtime(app(fake));
            runtime.click("details");
            settle(&mut runtime);
            let shown = says(&runtime);
            assert!(
                shown.to_lowercase().contains(&told.to_lowercase()),
                "{shown}"
            );
            runtime.state.fake().set_answer("usage --json --disk", DISK);
            runtime.click("work");
            runtime.click("details");
            settle(&mut runtime);
            assert!(says(&runtime).contains("Home | 2.3 GB"));
        }
    }

    #[test]
    fn without_sizes_there_is_no_chart() {
        let new = DISK.replace("2310000000", "0").replace("184000000", "0");
        let new = new.replace("1420000000", "null");
        let old = Fake::new().refuses("usage --json --disk", Problem::TooOld);
        for fake in [old, Fake::new().answers("usage --json --disk", &new)] {
            let mut runtime = runtime(app(fake));
            runtime.click("details");
            settle(&mut runtime);
            assert!(!says(&runtime).contains("Disk space"));
        }
    }
}
