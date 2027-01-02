//! What the chosen dungeon uses while it runs: processor and memory of the last minutes, as
//! `dungeon usage --json` tells. It is asked each time the list was read, while the charts
//! can show, and nothing of it is kept.

use std::collections::{BTreeMap, VecDeque};
use std::time::Instant;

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
/// Further apart, in times of the usual, two answers say nothing about what was between them:
/// this computer slept, or something else was shown.
const GAP: f64 = 3.0;
const HEIGHT: f32 = 72.0;
/// Spaces between the lines across a chart: both have the same, so that they line up.
const LINES: u8 = 3;

#[derive(Default)]
pub struct State {
    /// By name, oldest first.
    seen: BTreeMap<String, VecDeque<Sample>>,
    busy: bool,
    /// Dungeon there does not have the command, or cannot tell about the chosen one.
    unknown: bool,
    /// What the pointer is on.
    hovered: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Sample {
    /// Seconds since 1970, on that computer.
    time: f64,
    cpu_seconds: f64,
    memory: Option<u64>,
    /// When it came, for as long as this computer is awake.
    read: Instant,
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
    state: Option<String>,
    cpu_seconds: Option<f64>,
    memory: Option<u64>,
}

impl State {
    /// The charts can show again, or something has changed: a command, the version of Dungeon or
    /// what is chosen. Answers from before a break are about another time.
    pub fn resumed(&mut self, every: f64) {
        self.unknown = false;
        let is_new = |last: &Sample| last.read.elapsed().as_secs_f64() <= every * GAP;
        self.seen.retain(|_, seen| seen.back().is_some_and(is_new));
    }

    fn add(&mut self, name: &str, sample: Sample, every: f64) {
        let seen = self.seen.entry(name.to_owned()).or_default();
        if seen
            .back()
            .is_some_and(|last| !follows(last, &sample, every))
        {
            seen.clear();
        }
        seen.push_back(sample);
        if seen.len() > KEPT + 1 {
            seen.pop_front();
        }
    }
}

/// Else it was restarted, the clock was set or there was a break, and a line from one to the
/// other would be made up.
fn follows(last: &Sample, next: &Sample, every: f64) -> bool {
    let between = next.time - last.time;
    between > 0.0 && between <= every * GAP && next.cpu_seconds >= last.cpu_seconds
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
        let every = App::reads_every(app.is_remote());
        let is_chosen = app.dungeons.page.name == name;
        let state = &mut app.dungeons.usage;
        state.busy = false;
        let usage = match usage {
            Ok(usage) => usage,
            // Anything else can be over the next time.
            Err(problem) => return state.unknown = problem == Problem::TooOld,
        };
        let mut used = usage.dungeons.into_iter();
        let Some(used) = used.find(|used| used.name == name) else {
            return;
        };
        if let Some(cpu_seconds) = used.cpu_seconds {
            let sample = Sample {
                time: usage.time,
                cpu_seconds,
                memory: used.memory,
                read: Instant::now(),
            };
            state.add(&name, sample, every);
        } else if used.state.as_deref() == Some("running") {
            // The system there does not count it.
            state.unknown = is_chosen;
        }
    });
}

/// Of one processor in percent, and gigabytes, between each two answers.
fn points(seen: &VecDeque<Sample>) -> Vec<(f64, f32, f32)> {
    let pairs = seen.iter().zip(seen.iter().skip(1));
    let point = |(last, next): (&Sample, &Sample)| {
        let busy = (next.cpu_seconds - last.cpu_seconds) / (next.time - last.time);
        let memory = next
            .memory
            .map_or(f32::NAN, |bytes| (bytes as f64 / 1e9) as f32);
        (next.time, (busy * 100.0) as f32, memory)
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
        0..=2 => "now".into(),
        s @ 3..=59 => format!("{s} sec ago"),
        s => format!("{}:{:02} min ago", s / 60, s % 60),
    }
}

/// The values of the lines across a chart that has room for `most`: round ones, as
/// [`LineChart`] draws them for this range.
fn lines(most: f32) -> Vec<f32> {
    let spaces = f32::from(LINES);
    let power = 10_f32.powf((most / spaces).log10().floor());
    let mut steps = [1.0, 2.0, 5.0].map(|step| step * power).into_iter();
    let step = steps.find(|step| step * spaces >= most);
    let step = step.unwrap_or(10.0 * power);
    (0..=LINES).map(|at| f32::from(at) * step).collect()
}

/// One of the charts.
struct Chart {
    key: &'static str,
    name: &'static str,
    values: Vec<f32>,
    /// What the lines across it are at.
    lines: Vec<f32>,
    unit: fn(f32) -> String,
}

impl Chart {
    /// `least`: what it has room for, also if nothing is that high. None if nothing is known.
    fn new(
        names: [&'static str; 2],
        values: Vec<f32>,
        least: f32,
        unit: fn(f32) -> String,
    ) -> Option<Self> {
        let [key, name] = names;
        let known = values.iter().copied().filter(|value| value.is_finite());
        let most = known.reduce(f32::max)?.max(least);
        let lines = lines(most);
        Some(Self {
            key,
            name,
            values,
            lines,
            unit,
        })
    }

    /// The width of the words at its lines.
    fn words(&self, k: &Kit) -> f32 {
        let width = |line: &f32| rune::text::measure(&(self.unit)(*line), &[], k.ty.small, None).0;
        self.lines.iter().map(width).fold(0.0, f32::max)
    }

    /// `words`: the width of those in the widest chart.
    fn view(self, k: &Kit, labels: &[String], at: Option<usize>, words: f32) -> El {
        let indent = words - self.words(k);
        let newest = self
            .values
            .last()
            .copied()
            .filter(|value| value.is_finite());
        let newest = newest.map(self.unit).unwrap_or_default();
        let chart = LineChart::new(self.key)
            .label(format!("{} of the last minutes", self.name))
            .labels(labels.to_vec())
            .max_x_labels(2)
            .height(HEIGHT)
            .line_width(1.5)
            .range(0.0, self.lines.last().copied().unwrap_or(1.0))
            .format(self.unit)
            .series(self.name, self.values)
            .hovered(at)
            .on_hover(|app: &mut App, at| app.dungeons.usage.hovered = at);
        let chart = row().w_full().pl(indent).child(chart.build(k));
        // The chart says above itself what the pointer is on, and leaves that line empty
        // without one: then it has the newest value.
        let now = row()
            .absolute(0.0, 0.0)
            .gap(TIGHT)
            .child(text(self.name).font(k.ty.small).color(k.c.text_muted))
            .child(text(newest).font(k.ty.small).color(k.c.text_base));
        let all = col().grow(1.0).min_w(0.0).child(chart);
        all.children(at.is_none().then_some(now))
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
    let mut labels: Vec<String> = std::iter::repeat_n(String::new(), empty)
        .chain(times)
        .collect();
    // The chart names its first and its last.
    let minutes = KEPT as f64 * App::reads_every(app.is_remote()) / 60.0;
    labels[0] = format!("{minutes:.0} min ago");
    let busy = gap.clone().chain(points.iter().map(|p| p.1)).collect();
    let memory = gap.chain(points.iter().map(|p| p.2)).collect();
    let charts = [
        Chart::new(["cpu", "Processor"], busy, 25.0, percent),
        Chart::new(["memory", "Memory"], memory, 0.25, gigabytes),
    ];
    let words = charts.iter().flatten().map(|chart| chart.words(k));
    let words = words.fold(0.0, f32::max);
    let at = state.hovered.filter(|at| *at >= empty);
    let charts = charts.into_iter().flatten();
    let charts = charts.map(|chart| chart.view(k, &labels, at, words));
    let charts = row().w_full().gap(EDGE).children(charts);
    let about = ui::note(k, "100% is one processor.");
    Some(ui::section_with(k, "Activity", about, [ui::block([charts])]).key("usage"))
}

/// Four minutes of an agent at work, for pictures.
#[cfg(feature = "tooling")]
pub fn scene(app: &mut App, name: &str) {
    // What the made-up dungeon answers does not follow these.
    app.dungeons.usage.busy = true;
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
            memory: Some(memory as u64),
            read: Instant::now(),
        });
    }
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

    const READ: &str = "--dungeon=work usage --json";

    /// Time for the next read of the list, and what the chart needs of it.
    fn wait(runtime: &mut rune::Runtime<App>) -> usize {
        for _ in 0..5 {
            runtime.frame(1.0);
        }
        runtime.state.fake().count(READ)
    }

    fn next(runtime: &mut rune::Runtime<App>, json: &str) -> String {
        runtime.state.fake().set_answer("usage --json", json);
        wait(runtime);
        match runtime.find("usage") {
            Some(_) => says(runtime),
            None => String::new(),
        }
    }

    #[test]
    fn a_chart_comes_with_the_second_answer_and_starts_again_after_a_restart_or_a_break() {
        let first = Fake::new().answers("usage --json", &answer(100.0, 50.0));
        let mut runtime = runtime(app(first));
        assert!(runtime.find("usage").is_none());
        let shown = next(&mut runtime, &answer(110.0, 54.0));
        assert!(shown.contains("Processor | 40%"), "{shown}");
        assert!(shown.contains("Memory | 1.4 GB"), "{shown}");
        assert!(shown.contains("5 min ago | now"), "{shown}");
        let shown = next(&mut runtime, &answer(120.0, 74.0));
        assert!(shown.contains("Processor | 200%"), "{shown}");
        // It was restarted.
        assert_eq!(next(&mut runtime, &answer(130.0, 1.0)), "");
        assert!(!next(&mut runtime, &answer(135.0, 2.0)).is_empty());
        // This computer slept.
        assert_eq!(next(&mut runtime, &answer(155.0, 3.0)), "");
    }

    #[test]
    fn what_is_not_known_is_left_out() {
        let without = |time, cpu| answer(time, cpu).replace("1400000000", "null");
        let first = Fake::new().answers("usage --json", &without(100.0, 50.0));
        let mut runtime = runtime(app(first));
        let shown = next(&mut runtime, &without(105.0, 51.0));
        assert!(
            shown.contains("Processor") && !shown.contains("Memory"),
            "{shown}"
        );
    }

    #[test]
    fn a_dungeon_that_cannot_tell_is_not_asked_again_until_something_changes() {
        let null = USAGE.replace("812.5", "null");
        let old = Fake::new().refuses("usage --json", Problem::TooOld);
        for fake in [old, Fake::new().answers("usage --json", &null)] {
            let mut runtime = runtime(app(fake));
            wait(&mut runtime);
            assert_eq!(wait(&mut runtime), 1);
            assert!(runtime.find("usage").is_none() && runtime.find("less").is_none());
            // Dungeon can have been updated.
            runtime.key(rune::Key::Function(5).into());
            assert_eq!(wait(&mut runtime), 2);
        }
    }

    #[test]
    fn one_failure_is_not_the_end() {
        let why = Problem::Said("podman did not answer".into());
        let mut runtime = runtime(app(Fake::new().refuses("usage --json", why)));
        assert_eq!(wait(&mut runtime), 2);
        next(&mut runtime, &answer(100.0, 50.0));
        assert!(!next(&mut runtime, &answer(105.0, 51.0)).is_empty());
    }

    #[test]
    fn it_is_asked_only_while_the_charts_can_show() {
        let mut runtime = runtime(app(Fake::new()));
        let asked = wait(&mut runtime);
        runtime.click("details");
        assert_eq!(wait(&mut runtime), asked);
        runtime.update(|app, _| app.open(crate::screens::Screen::Settings));
        assert_eq!(wait(&mut runtime), asked);
        runtime.click("dungeon-work");
        runtime.click("work");
        assert!(wait(&mut runtime) > asked);
    }

    #[test]
    fn a_chart_from_before_a_break_does_not_come_back_as_now() {
        let mut state = State::default();
        let sample = Sample {
            time: 0.0,
            cpu_seconds: 0.0,
            memory: None,
            read: Instant::now(),
        };
        state.add("work", sample, 5.0);
        state.resumed(5.0);
        assert!(state.seen.contains_key("work"));
        std::thread::sleep(std::time::Duration::from_millis(5));
        state.resumed(0.001);
        assert!(state.seen.is_empty());
    }

    #[test]
    fn numbers_are_read_at_a_glance() {
        let all = [0.0, 5e-5, 0.42, 1.0, 1.44, 12.3].map(gigabytes);
        assert_eq!(all, ["0 GB", "< 1 MB", "420 MB", "1 GB", "1.4 GB", "12 GB"]);
        let times = [1.0, 12.0, 150.0].map(ago);
        assert_eq!(times, ["now", "12 sec ago", "2:30 min ago"]);
        assert_eq!(lines(25.0), [0.0, 10.0, 20.0, 30.0]);
        assert_eq!(lines(150.0), [0.0, 50.0, 100.0, 150.0]);
        assert_eq!(lines(151.0), [0.0, 100.0, 200.0, 300.0]);
    }
}
