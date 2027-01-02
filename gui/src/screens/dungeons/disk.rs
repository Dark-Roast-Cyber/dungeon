//! What a dungeon keeps on disk, as `dungeon usage --disk --json` tells. Measuring can take a
//! minute, so it is asked when its tab is opened and something may have changed, never again
//! by itself.

use std::collections::BTreeMap;

use rune::El;
use rune_kit::{BarChart, Kit};
use serde::Deserialize;

use super::usage::gigabytes;
use crate::app::App;
use crate::cli::Problem;
use crate::dungeon::Dungeon;
use crate::ui;

/// By the name of the dungeon.
#[derive(Default)]
pub struct State(BTreeMap<String, Measured>);

#[derive(Default)]
struct Measured {
    sizes: Option<Sizes>,
    busy: bool,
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

impl State {
    /// A command has ended.
    pub fn changed(&mut self) {
        for measured in self.0.values_mut() {
            measured.fresh = false;
        }
    }
}

/// The tab was opened.
pub fn read(app: &mut App, name: &str) {
    let measured = app.dungeons.disk.0.entry(name.to_owned()).or_default();
    if measured.busy || measured.fresh {
        return;
    }
    (measured.busy, measured.fresh) = (true, true);
    let about = name.to_owned();
    let args = [&format!("--dungeon={name}"), "usage", "--disk", "--json"];
    app.read(&args, move |app, usage: Result<Usage, Problem>, _| {
        let used = usage.ok().map(|usage| usage.dungeons).unwrap_or_default();
        let used = used.into_iter().find(|used| used.name == about);
        let measured = app.dungeons.disk.0.entry(about).or_default();
        // An older Dungeon cannot tell: then there is no chart.
        (measured.sizes, measured.busy) = (used.and_then(|used| used.disk), false);
    });
}

pub fn view(app: &App, k: &Kit, dungeon: &Dungeon) -> Option<El> {
    let measured = app.dungeons.disk.0.get(&dungeon.name)?;
    let Some(sizes) = measured.sizes else {
        let words = ui::note(k, "Measuring …").role("status");
        let section = || ui::section(k, "Disk space", [ui::block([words])]);
        return measured.busy.then(section);
    };
    // One that was never started.
    let all = [sizes.home, sizes.copies, sizes.image];
    if all.iter().all(|size| size.is_none_or(|size| size == 0)) {
        return None;
    }
    let size = |bytes: Option<u64>| bytes.map_or(f32::NAN, |bytes| (bytes as f64 / 1e9) as f32);
    let mut chart = BarChart::new("disk")
        .label("Disk space")
        .horizontal()
        .format(gigabytes)
        .bar("Home", size(sizes.home));
    if sizes.copies != Some(0) {
        chart = chart.bar("Safe copies", size(sizes.copies));
    }
    let chart = chart.bar("System image", size(sizes.image)).build(k);
    let about =
        "The home has the logins, sessions and agents. Other dungeons can share the system image.";
    let parts = [chart, ui::note(k, about)];
    Some(ui::section(k, "Disk space", [ui::block(parts)]).key("disk-space"))
}

#[cfg(test)]
mod tests {
    use crate::app::testing::{app, runtime, says, settle};
    use crate::cli::Problem;
    use crate::fake::{DISK, Fake};

    const READ: &str = "--dungeon=work usage --disk --json";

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
    }

    #[test]
    fn what_is_not_known_is_not_drawn_as_nothing() {
        let some = DISK.replace("\"home\":2310000000", "\"home\":null");
        let some = some.replace("184000000", "0");
        let mut runtime = runtime(app(Fake::new().answers("usage --disk", &some)));
        runtime.click("details");
        settle(&mut runtime);
        let shown = says(&runtime);
        assert!(shown.contains("Home | System image"), "{shown}");
        assert!(shown.contains("\u{2013} | 1.4 GB"), "{shown}");
    }

    #[test]
    fn without_sizes_there_is_no_chart() {
        let new = DISK.replace("2310000000", "0").replace("184000000", "0");
        let new = new.replace("1420000000", "null");
        let old = Fake::new().refuses("usage --disk", Problem::TooOld);
        for fake in [old, Fake::new().answers("usage --disk", &new)] {
            let mut runtime = runtime(app(fake));
            runtime.click("details");
            settle(&mut runtime);
            assert!(!says(&runtime).contains("Disk space"));
        }
    }
}
