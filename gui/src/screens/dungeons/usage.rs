//! What the chosen dungeon uses while it runs: processor and memory of the last minutes, as
//! `dungeon usage --json` tells. It is asked each time the list was read, while the page
//! shows, and nothing of it is kept.

use std::collections::{BTreeMap, VecDeque};

use rune::{El, col, row, text};
use rune_kit::{Kit, LineChart};
use serde::Deserialize;

use crate::app::App;
use crate::cli::Problem;
use crate::dungeon::Dungeon;
use crate::look::{EDGE, TIGHT};
use crate::ui;

/// How many answers a chart has room for: five minutes here, more over SSH.
const KEPT: usize = 60;
const HEIGHT: f32 = 72.0;

#[derive(Default)]
pub struct State {
    /// By name, oldest first.
    seen: BTreeMap<String, VecDeque<Sample>>,
    busy: bool,
    /// Dungeon there does not have the command, or cannot tell.
    unknown: bool,
    /// What the pointer is on.
    hovered: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Sample {
    /// Seconds since 1970, on that computer.
    time: f64,
    cpu_seconds: f64,
    memory: u64,
}

#[derive(Deserialize)]
struct Usage {
    time: f64,
    dungeons: Vec<Used>,
}

/// Null is unknown.
#[derive(Deserialize)]
struct Used {
    name: String,
    cpu_seconds: Option<f64>,
    memory: Option<u64>,
}

impl State {
    fn add(&mut self, usage: &Usage, name: &str) {
        let used = usage.dungeons.iter().find(|used| used.name == name);
        let Some((used, cpu_seconds)) = used.and_then(|used| Some((used, used.cpu_seconds?)))
        else {
            return;
        };
        let sample = Sample {
            time: usage.time,
            cpu_seconds,
            memory: used.memory.unwrap_or_default(),
        };
        let seen = self.seen.entry(name.to_owned()).or_default();
        // It was restarted, or the clock was set: the old numbers are about something else.
        if seen.back().is_some_and(|last| !follows(last, &sample)) {
            seen.clear();
        }
        seen.push_back(sample);
        if seen.len() > KEPT + 1 {
            seen.pop_front();
        }
    }
}

fn follows(last: &Sample, next: &Sample) -> bool {
    next.time > last.time && next.cpu_seconds >= last.cpu_seconds
}

/// The list was read, so it is time for the next numbers.
pub fn read(app: &mut App, dungeon: &str) {
    let state = &mut app.dungeons.usage;
    if state.busy || state.unknown {
        return;
    }
    state.busy = true;
    let name = dungeon.to_owned();
    let args = [&format!("--dungeon={name}"), "usage", "--json"];
    app.read(&args, move |app, usage: Result<Usage, Problem>, _| {
        let state = &mut app.dungeons.usage;
        state.busy = false;
        match usage {
            Ok(usage) => state.add(&usage, &name),
            Err(Problem::NoConnection(_)) => {}
            // It is asked again when the app or the computer is opened again.
            Err(_) => state.unknown = true,
        }
    });
}

/// Of one processor in percent, and gigabytes, between each two answers.
fn points(seen: &VecDeque<Sample>) -> Vec<(f64, f32, f32)> {
    let pairs = seen.iter().zip(seen.iter().skip(1));
    let point = |(last, next): (&Sample, &Sample)| {
        let busy = (next.cpu_seconds - last.cpu_seconds) / (next.time - last.time);
        let memory = next.memory as f64 / 1e9;
        (next.time, (busy * 100.0) as f32, memory as f32)
    };
    pairs.map(point).collect()
}

fn percent(value: f32) -> String {
    format!("{value:.0}%")
}

pub fn gigabytes(value: f32) -> String {
    match value {
        v if v > 0.0 && v < 0.0005 => "< 1 MB".into(),
        v if v > 0.0 && v < 0.995 => format!("{:.0} MB", v * 1000.0),
        v if v >= 9.95 || v == v.trunc() => format!("{v:.0} GB"),
        v => format!("{v:.1} GB"),
    }
}

fn ago(seconds: f64) -> String {
    match seconds.round() as u64 {
        0..=2 => "Now".into(),
        s @ 3..=59 => format!("{s} seconds ago"),
        s => format!("{}:{:02} minutes ago", s / 60, s % 60),
    }
}

/// None until there is something to draw.
pub fn view(app: &App, k: &Kit, dungeon: &Dungeon) -> Option<El> {
    let state = &app.dungeons.usage;
    let seen = state.seen.get(&dungeon.name);
    let points = seen.map(points).filter(|_| dungeon.is_running())?;
    let (now, ..) = points.last()?;
    // What was before stays empty, so that a chart fills from the right and does not stretch.
    let empty = KEPT.saturating_sub(points.len());
    let gap = std::iter::repeat_n(f32::NAN, empty);
    let times = points.iter().map(|(time, ..)| ago(now - time));
    let labels: Vec<String> = std::iter::repeat_n(String::new(), empty)
        .chain(times)
        .collect();
    let busy: Vec<f32> = gap.clone().chain(points.iter().map(|p| p.1)).collect();
    let memory: Vec<f32> = gap.chain(points.iter().map(|p| p.2)).collect();
    let at = state.hovered.filter(|at| *at >= empty);
    let chart = |key: &str, name: &str, values: Vec<f32>, least: f32, unit: fn(f32) -> String| {
        let newest = values.last().copied().unwrap_or_default();
        let most = values.iter().copied().filter(|v| v.is_finite());
        let most = most.fold(least, f32::max);
        let chart = LineChart::new(key)
            .label(format!("{name} of the last minutes"))
            .labels(labels.clone())
            .max_x_labels(0)
            .height(HEIGHT)
            .line_width(1.5)
            .range(0.0, most * 1.1)
            .format(unit)
            .series(name, values)
            .hovered(at)
            .on_hover(|app: &mut App, at| app.dungeons.usage.hovered = at);
        let chart = col().grow(1.0).min_w(0.0).child(chart.build(k));
        // The chart says above itself what the pointer is on, and leaves that line empty
        // without one: then it has the newest value.
        let now = row()
            .absolute(0.0, 0.0)
            .gap(TIGHT)
            .child(text(name.to_owned()).font(k.ty.small).color(k.c.text_muted))
            .child(text(unit(newest)).font(k.ty.small).color(k.c.text_base));
        chart.children(at.is_none().then_some(now))
    };
    let charts = row()
        .w_full()
        .gap(EDGE)
        .child(chart("cpu", "Processor", busy, 25.0, percent))
        .child(chart("memory", "Memory", memory, 0.25, gigabytes));
    let minutes = KEPT as f64 * App::reads_every(app.is_remote()) / 60.0;
    let span = ui::note(
        k,
        format!("Last {minutes:.0} minutes. 100% is one processor."),
    );
    Some(ui::section_with(k, "Activity", span, [ui::block([charts])]).key("usage"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::{app, runtime, says};
    use crate::fake::{Fake, USAGE};

    fn answer(time: f64, cpu_seconds: f64) -> String {
        USAGE
            .replace("1798856971.5", &time.to_string())
            .replace("812.5", &cpu_seconds.to_string())
    }

    #[test]
    fn a_chart_comes_with_the_second_answer_and_starts_again_after_a_restart() {
        let mut runtime = runtime(app(
            Fake::new().answers("usage --json", &answer(100.0, 50.0))
        ));
        assert!(runtime.find("usage").is_none());
        let mut next = |time: f64, cpu: f64| {
            let fake = runtime.state.fake();
            fake.set_answer("usage --json", &answer(time, cpu));
            for _ in 0..5 {
                runtime.frame(1.0);
            }
            (runtime.find("usage").is_some(), says(&runtime))
        };
        let (shown, says) = next(110.0, 54.0);
        assert!(
            shown && says.contains("40%") && says.contains("1.4 GB"),
            "{says}"
        );
        let (shown, says) = next(120.0, 74.0);
        assert!(shown && says.contains("200%"), "{says}");
        assert!(!next(130.0, 1.0).0);
    }

    #[test]
    fn a_dungeon_that_cannot_tell_is_not_asked_again() {
        let old = Fake::new().refuses("usage --json", Problem::TooOld);
        let mut runtime = runtime(app(old));
        for _ in 0..20 {
            runtime.frame(1.0);
        }
        let asked = runtime.state.fake().count("--dungeon=work usage --json");
        assert_eq!(asked, 1);
        assert!(runtime.find("usage").is_none() && runtime.find("less").is_none());
    }

    #[test]
    fn numbers_are_read_at_a_glance() {
        let all = [0.0, 5e-5, 0.42, 1.0, 1.44, 12.3].map(gigabytes);
        assert_eq!(all, ["0 GB", "< 1 MB", "420 MB", "1 GB", "1.4 GB", "12 GB"]);
        let times = [1.0, 12.0, 150.0].map(ago);
        assert_eq!(times, ["Now", "12 seconds ago", "2:30 minutes ago"]);
    }
}

/// Four minutes of an agent at work, for pictures.
#[cfg(feature = "tooling")]
pub fn scene(app: &mut App, name: &str) {
    let (mut time, mut cpu_seconds) = (1_798_856_000.0, 300.0);
    let seen = app.dungeons.usage.seen.entry(name.to_owned()).or_default();
    for at in 0..49_u32 {
        let wave = f64::from(at * 7919 % 13) / 13.0;
        let busy = match at {
            0..=9 => 0.03 + wave * 0.04,
            10..=21 => 0.6 + wave * 0.7,
            22..=28 => 0.15 + wave * 0.1,
            29..=40 => 0.9 + wave * 0.5,
            _ => 0.12 + wave * 0.12,
        };
        time += 5.0;
        cpu_seconds += busy * 5.0;
        let grown = f64::from(at.clamp(10, 40) - 10) / 30.0;
        let memory = (0.62 + grown * 0.75 + wave * 0.05) * 1e9;
        seen.push_back(Sample {
            time,
            cpu_seconds,
            memory: memory as u64,
        });
    }
}
