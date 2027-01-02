//! Commands that change something: at most one for each dungeon at a time, or several that
//! run one after the other. This has their progress, Dungeon's questions, and how they ended.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Instant;

use rune::{El, Tx, col, el, row, text};
use rune_kit::{Callout, Kit, Loader, Progress, glyphs};

use crate::app::App;
use crate::cli::{Cli, End, Event, Kind, Printed, Problem, Question, Running};
use crate::computers::Computer;
use crate::dungeon::Dungeon;
use crate::kept::Kept;
use crate::look::{HAIR, INSET, NEAR, TIGHT};
use crate::ui::{self, Look};

/// What a job can be about besides a dungeon, whose name never has a slash. The screen that
/// starts one shows its panel. Only one of them runs at a time.
pub const UPDATE: &str = "/update";
pub const BOOT: &str = "/boot";
pub const COMPLETION: &str = "/completion";

fn is_general(about: &str) -> bool {
    about.starts_with('/')
}

/// Bytes of an answer that are kept for [`Then::run`].
const MAX_ANSWER: usize = 256 * 1024;

/// How high the bar of an image that is built is.
const BAR: f32 = 4.0;

/// A command to run, and how to call it.
#[derive(Clone)]
pub struct Task {
    /// The dungeon, or one of [`UPDATE`] and its neighbours.
    pub about: String,
    /// After `dungeon --dungeon=NAME`. Never with `--yes`.
    pub args: Vec<String>,
    /// "Restart “work”?": a verb first, and the dungeon in these quotes if it is named. It is
    /// the title above Dungeon's explanation, and of a failure: "Could not restart “work”".
    pub asks: String,
    /// "Restarting work"
    pub doing: String,
    /// "Restarted work."
    pub done: String,
}

/// Commands that belong together, each run once the one before has succeeded. The first that
/// fails or is refused stops them, and the user can go on from there.
pub struct Sequence {
    /// The dungeon, or one of [`UPDATE`] and its neighbours.
    pub about: String,
    pub steps: Vec<Step>,
    /// "work is ready", once all are done.
    pub done: String,
    /// What to do then.
    pub next: Option<Next>,
    pub then: Then,
}

/// What else to do once all is done.
#[derive(Clone, Copy, Default)]
pub struct Then {
    /// Show what Dungeon said since its last question: it has more to tell than `done`.
    pub tells: bool,
    /// What else the user may need to know, below `done`.
    pub about: &'static str,
    /// Gets what the last command printed, if its computer is still the chosen one.
    pub run: Option<fn(&mut App, &str, &Printed)>,
}

/// The fields of a [`Task`] that differ between steps.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub args: Vec<String>,
    pub asks: String,
    pub doing: String,
    pub done: String,
}

/// A button that opens a command in a terminal.
pub struct Next {
    pub about: String,
    pub action: String,
    pub args: Vec<String>,
    pub folder: Option<PathBuf>,
}

pub struct Job {
    /// The computer's, which need not be the chosen one any more.
    cli: Cli,
    steps: Vec<Step>,
    /// The step at work, or the one that stopped it.
    at: usize,
    /// Counts commands: what one still says after it has ended is dropped.
    turn: u32,
    done: String,
    next: Option<Next>,
    then: Then,
    pub state: State,
    started: Instant,
    /// Everything it printed, for "Show details".
    log: Kept,
    /// What it printed since the last answer: what a question is about, or what came before
    /// it failed.
    recent: Kept,
    /// Why it will fail, in Dungeon's words.
    error: Option<String>,
    progress: String,
    /// How much of the system image is built, if that is what it does.
    built: Option<(u16, u16)>,
    /// With its number: see [`Jobs::asking`].
    question: Option<(u64, Question)>,
    refused: bool,
    details: bool,
    running: Option<Running>,
    /// What the command printed, by where, for `then.run`.
    printed: Printed,
}

#[derive(Debug, Clone, PartialEq)]
pub enum State {
    Working,
    Done,
    /// The user said no, and what Dungeon said then. It can have changed something before it
    /// asked.
    Refused(String),
    Failed(Problem),
}

type Key = (Computer, String);

#[derive(Default)]
pub struct Jobs {
    all: BTreeMap<Key, Job>,
    /// How many questions there were. Each has a number of its own, so that an answer never
    /// goes to another one.
    asked: u64,
}

impl Jobs {
    fn on<'a>(&'a self, computer: &Computer, about: &str) -> Option<&'a Job> {
        self.all.get(&(computer.clone(), about.to_owned()))
    }

    /// One that is at work on any computer, in words.
    pub fn working(&self) -> Option<&str> {
        let mut jobs = self.all.values();
        let job = jobs.find(|job| job.state == State::Working)?;
        Some(&job.step().doing)
    }

    /// Forget how jobs ended whose dungeon is gone. An error stays to be read.
    pub fn listed(&mut self, computer: &Computer, dungeons: &[Dungeon]) {
        self.all.retain(|(on, about), job| {
            on != computer
                || is_general(about)
                || matches!(job.state, State::Working | State::Failed(_))
                || dungeons.iter().any(|dungeon| dungeon.name == *about)
        });
    }

    /// The number of the question to show: the oldest. It stays until it has its answer or
    /// its command has ended.
    pub fn asking(&self) -> Option<u64> {
        let questions = self.all.values().filter_map(|job| job.question.as_ref());
        questions.map(|(number, _)| *number).min()
    }
}

/// The job about `about` on the chosen computer.
pub fn of<'a>(app: &'a App, about: &str) -> Option<&'a Job> {
    app.jobs.on(app.computers.chosen()?, about)
}

/// Whether nothing else can be started about it now.
pub fn is_working(app: &App, about: &str) -> bool {
    let works = |about: &&str| of(app, about).is_some_and(|job| job.state == State::Working);
    match is_general(about) {
        true => [UPDATE, BOOT, COMPLETION].iter().any(works),
        false => works(&about),
    }
}

/// How jobs failed whose dungeon is not listed, such as one that was not made or is only
/// partly deleted. Its page cannot show it.
pub fn without_page(app: &App, k: &Kit, except: Option<&str>) -> Vec<El> {
    let Some(here) = app.computers.chosen().filter(|_| app.ready) else {
        return Vec::new();
    };
    let listed = |about: &str| app.list.iter().any(|dungeon| dungeon.name == about);
    let jobs = app.jobs.all.iter().filter(|((on, about), job)| {
        on == here
            && !is_general(about)
            && Some(about.as_str()) != except
            && matches!(job.state, State::Failed(_))
            && !listed(about)
    });
    let panels = jobs.filter_map(|((_, about), _)| {
        let panel = col().w_full().child(panel(app, k, about)?);
        Some(panel.key(format!("failed-{about}")))
    });
    panels.collect()
}

/// Forget how the job about `about` ended.
pub fn close(app: &mut App, about: &str) {
    if let Some(computer) = app.computers.chosen().cloned() {
        app.jobs.all.remove(&(computer, about.to_owned()));
    }
}

/// Run `task` on the chosen computer, unless that dungeon already has one at work.
pub fn start(app: &mut App, task: Task, tx: &mut Tx) {
    start_then(app, task, Then::default(), tx);
}

/// [`start`], for a task whose answer matters too.
pub fn start_then(app: &mut App, task: Task, then: Then, tx: &mut Tx) {
    let step = Step {
        args: task.args,
        asks: task.asks,
        doing: task.doing,
        done: task.done.clone(),
    };
    let sequence = Sequence {
        about: task.about,
        steps: vec![step],
        done: task.done,
        next: None,
        then,
    };
    start_all(app, sequence, tx);
}

/// [`start`] for several commands.
pub fn start_all(app: &mut App, sequence: Sequence, tx: &mut Tx) {
    let (Some(computer), Some(cli)) = (app.computers.chosen().cloned(), app.cli.clone()) else {
        return;
    };
    if is_working(app, &sequence.about) || sequence.steps.is_empty() {
        return;
    }
    let key = (computer, sequence.about);
    let job = Job {
        cli,
        steps: sequence.steps,
        at: 0,
        turn: 0,
        done: sequence.done,
        next: sequence.next,
        then: sequence.then,
        state: State::Working,
        started: Instant::now(),
        log: Kept::default(),
        recent: Kept::default(),
        error: None,
        progress: String::new(),
        built: None,
        question: None,
        refused: false,
        details: false,
        running: None,
        printed: Printed::default(),
    };
    app.jobs.all.insert(key.clone(), job);
    run_step(app, &key, tx);
}

/// Run the step that stopped the job about `about` again, and then the rest.
fn try_again(app: &mut App, about: &str, tx: &mut Tx) {
    let Some(computer) = app.computers.chosen().cloned() else {
        return;
    };
    let key = (computer, about.to_owned());
    let stopped = app.jobs.all.get_mut(&key);
    if let Some(job) = stopped.filter(|job| job.state != State::Working) {
        job.started = Instant::now();
        run_step(app, &key, tx);
    }
}

fn run_step(app: &mut App, key: &Key, tx: &mut Tx) {
    let ui = app.ui();
    let Some(job) = app.jobs.all.get_mut(key) else {
        return;
    };
    let mut args = Vec::new();
    if !is_general(&key.1) {
        args.push(format!("--dungeon={}", key.1));
    }
    args.extend(job.step().args.iter().cloned());
    job.turn += 1;
    job.recent = Kept::default();
    job.error = None;
    job.progress.clear();
    job.built = None;
    job.printed = Printed::default();
    (job.question, job.refused) = (None, false);
    let (turn, about) = (job.turn, key.clone());
    let running = job.cli.start(&args, move |event| {
        let key = about.clone();
        ui.send(move |app, tx| receive(app, &key, turn, event, tx));
    });
    (job.state, job.running) = match running {
        Ok(running) => (State::Working, Some(running)),
        Err(problem) => (State::Failed(problem), None),
    };
    tx.wake_at(tx.clock() + 1.0);
}

fn receive(app: &mut App, key: &Key, turn: u32, event: Event, tx: &mut Tx) {
    let job = app.jobs.all.get_mut(key);
    let Some(job) = job.filter(|job| job.turn == turn) else {
        return;
    };
    match event {
        Event::Line(line) => {
            job.keep(&line, |printed| &mut printed.err);
            job.line(ui::clean(&line));
        }
        Event::Output(line) => {
            job.keep(&line, |printed| &mut printed.out);
            job.line(ui::clean(&line));
        }
        Event::Question(question) => {
            app.jobs.asked += 1;
            job.question = Some((app.jobs.asked, question));
        }
        Event::Error(error) => job.error = Some(ui::clean(&error)),
        Event::Ended(end) => {
            job.end(end);
            let (is_done, run) = (job.state == State::Done, job.then.run);
            if is_done && job.at + 1 < job.steps.len() {
                job.at += 1;
                run_step(app, key, tx);
            } else if let Some(run) = run.filter(|_| is_done)
                && app.computers.chosen() == Some(&key.0)
            {
                let printed = std::mem::take(&mut job.printed);
                run(app, &key.1, &printed);
            }
            // Also after a no: a change can be saved by then, waiting for a restart.
            app.changed();
        }
    }
}

/// Answer the question with this `number`, if it still waits.
fn answer(app: &mut App, number: u64, yes: bool) {
    let is_it = |job: &&mut Job| job.question.as_ref().is_some_and(|(n, _)| *n == number);
    let Some(job) = app.jobs.all.values_mut().find(is_it) else {
        return;
    };
    if let (Some((_, question)), Some(running)) = (job.question.take(), &job.running) {
        job.refused = !yes;
        job.recent = Kept::default();
        running.answer(&question, yes);
    }
}

/// A line without the marker that Dungeon gives it in a terminal.
fn plain(line: &str) -> &str {
    let markers = ["warning: ", "note: "];
    let rest = markers.iter().find_map(|marker| line.strip_prefix(marker));
    rest.unwrap_or(line)
}

/// The numbers of "step 3/12  00:41", of an image that is being built.
fn build_step(line: &str) -> Option<(u16, u16)> {
    let count = line.trim().strip_prefix("step ")?.split_whitespace().next();
    let (at, of) = count?.split_once('/')?;
    let (at, of) = (at.parse().ok()?, of.parse().ok()?);
    (1..=of).contains(&at).then_some((at, of))
}

impl Job {
    fn step(&self) -> &Step {
        &self.steps[self.at]
    }

    /// How many steps are behind it.
    pub fn steps_done(&self) -> usize {
        self.at + usize::from(self.state == State::Done)
    }

    /// What it says now.
    fn now(&self) -> &str {
        match self.question {
            Some(_) => "Waiting for your answer",
            None => plain(&self.progress),
        }
    }

    fn keep(&mut self, line: &str, part: fn(&mut Printed) -> &mut String) {
        if self.then.run.is_some() {
            let text = part(&mut self.printed);
            if text.len() + line.len() < MAX_ANSWER {
                text.push_str(line);
                text.push('\n');
            } else {
                self.printed.cut = true;
            }
        }
    }

    /// It failed without an error of Dungeon after it had done what was agreed to: `apply`
    /// with files that it leaves alone.
    fn did_something(&self) -> bool {
        let printed = self.recent.text();
        self.state == State::Failed(Problem::Silent)
            && printed.lines().any(|line| line.starts_with("[ok] "))
    }

    fn line(&mut self, line: String) {
        let built = build_step(&line);
        if !line.trim().is_empty() {
            self.built = built;
        }
        if let Some((at, of)) = built {
            self.progress = format!("System image: step {at} of {of}");
        } else if !line.trim().is_empty() {
            // There is room for one line of a window.
            self.progress = line.trim().chars().take(400).collect();
        }
        if built.is_none() {
            self.recent.push(line.clone());
        }
        self.log.push(line);
    }

    fn end(&mut self, end: End) {
        self.running = None;
        self.question = None;
        let problem = || end.failure(self.error.as_deref(), &self.recent.text());
        self.state = match (end.success(), self.refused) {
            (true, false) => State::Done,
            (true, true) => State::Refused(String::new()),
            (false, true) => match problem() {
                Problem::Said(text) => State::Refused(text),
                Problem::Silent => State::Refused(String::new()),
                other => State::Failed(other),
            },
            (false, false) => State::Failed(problem()),
        };
        // What it left alone was said before it asked.
        self.details |= self.did_something();
    }
}

/// What the job about `about` does, or how it ended. Put it on the screen that starts it.
pub fn panel(app: &App, k: &Kit, about: &str) -> Option<El> {
    let job = of(app, about)?;
    let name = about.to_owned();
    let close = move |app: &mut App| close(app, &name);
    let several = job.steps.len() > 1;
    let stopped = |callout: Callout| {
        if !several {
            return callout;
        }
        let name = about.to_owned();
        let label = match job.at {
            0 => "Try again",
            _ => "Try again from here",
        };
        let again = ui::button(label, Look::Plain);
        let again = again.on_press(move |app: &mut App, tx: &mut Tx| try_again(app, &name, tx));
        callout
            .child(steps(k, job, None).py(TIGHT))
            .action(again.build(k).key("job-again"))
    };
    // What it printed is not Dungeon's word: it can come from an agent or a build.
    let with_output = |mut callout: Callout| {
        if !job.recent.is_empty() || job.details {
            callout = callout.child(output(k, job));
        }
        if job.log != job.recent && !job.log.is_empty() {
            callout = callout.action(details(k, job, about));
        }
        callout
    };
    let ended = |callout: Callout| ui::notice(k, callout.wrap_anywhere().on_close(close));
    let panel = match &job.state {
        State::Working => working(k, job, about),
        State::Done => {
            let mut callout = Callout::success().title(ui::line(&job.done));
            if !job.then.about.is_empty() {
                callout = callout.description(job.then.about);
            }
            if job.then.tells && !job.recent.is_empty() {
                callout = callout.child(output(k, job));
            }
            if let Some(next) = &job.next {
                let (args, folder) = (next.args.clone(), next.folder.clone());
                // The dungeon's page has the main button: it opens the same.
                let open = ui::button(&next.action, Look::Plain);
                let open = open.on_press(move |app: &mut App, _: &mut Tx| {
                    app.terminal(&args, folder.as_deref());
                });
                let open = open.build(k).key("job-next");
                callout = callout.description(ui::clean(&next.about)).action(open);
            }
            ended(callout).role("status")
        }
        State::Refused(said) => {
            let said = if said.is_empty() { "You said no" } else { said };
            let callout = Callout::neutral().title(ui::clean(said));
            ended(with_output(stopped(callout))).role("status")
        }
        State::Failed(problem) => {
            let (callout, title, told) = if job.did_something() {
                let title = format!("This worked only in part: {}", lower(&job.step().doing));
                let told = "Dungeon left something as it was. The output says what.".into();
                (Callout::warning(), title, told)
            } else {
                let wanted = lower(job.step().asks.trim_end_matches('?'));
                let title = format!("Could not {wanted}");
                (Callout::danger(), title, told(problem))
            };
            let callout = callout.title(ui::line(&title)).role("alert");
            ended(with_output(stopped(callout.description(ui::clean(&told)))))
        }
    };
    Some(panel.key("job"))
}

/// What is done, what is not, and what is at work between them, for which there can be a row
/// `now`. The icon says which, and words do for those who do not see it.
fn steps(k: &Kit, job: &Job, mut now: Option<El>) -> El {
    let rows = job.steps.iter().enumerate().map(|(at, step)| {
        let is_here = at == job.at && job.state != State::Done;
        if let Some(now) = now.take_if(|_| is_here) {
            return now.key(format!("step-{at}-now"));
        }
        let dot = || el().size(6.0, 6.0).radius(3.0);
        let icon = |icon, color| rune::icon(icon, 14.0).color(color);
        let doing = step.doing.as_str();
        let (mark, words, status) = if at < job.steps_done() {
            let done = step.done.trim_end_matches('.');
            (icon(&glyphs::CHECK, k.c.success.icon), done, "done")
        } else if is_here && matches!(job.state, State::Failed(_)) {
            (icon(&glyphs::CLOSE, k.c.danger.icon), doing, "failed")
        } else {
            (dot().border(1.0, k.c.icon_muted), doing, "not done")
        };
        let words = ui::line(words);
        let label = format!("{words}: {status}");
        let words = text(words).font(k.ty.small).color(if is_here {
            k.c.text_base
        } else {
            k.c.text_muted
        });
        row()
            .w_full()
            .gap(NEAR)
            .center_y()
            .child(el().size(16.0, 16.0).center().child(mark).a11y_hidden())
            .child(words.truncate().grow(1.0).min_w(0.0).label(label))
            .key(format!("step-{at}"))
    });
    col().w_full().gap(TIGHT).children(rows).key("job-steps")
}

fn lower(text: &str) -> String {
    let mut letters = text.chars();
    let first = letters.next().into_iter().flat_map(char::to_lowercase);
    first.chain(letters).collect()
}

/// Why a command failed, for the user.
pub fn told(problem: &Problem) -> String {
    match problem {
        Problem::Said(text) => text.clone(),
        Problem::NoConnection(text) => {
            let told = "The connection to the other computer failed. If this had started there, \
                        it may still go on.";
            format!("{told}\n{text}").trim_end().to_owned()
        }
        other => crate::screens::computers::explain(other).1,
    }
}

/// What it does, for how long, and the rest of its steps around that.
fn working(k: &Kit, job: &Job, about: &str) -> El {
    let doing = ui::line(&job.step().doing);
    let label = format!("{doing}: now");
    let doing = text(doing).font(k.ty.ui_medium).color(k.c.text_base);
    let doing = doing.truncate().label(label);
    let progress = ui::note(k, ui::line(job.now())).truncate();
    let elapsed = ui::note(k, crate::cli::elapsed(job.started));
    let words = col().grow(1.0).min_w(0.0).gap(HAIR);
    let head = row()
        .w_full()
        .gap(NEAR)
        .center_y()
        .child(Loader::new().build(k))
        .child(words.child(doing).child(progress))
        .child(elapsed.font_features([(*b"tnum", 1)]))
        .child(details(k, job, about));
    let bar = job.built.map(|(at, of)| {
        // The step at work is not done yet.
        let done = f32::from(at - 1) / f32::from(of);
        let bar = Progress::new(Some(done)).height(BAR).color(k.c.icon_accent);
        let bar = bar.track_color(k.c.border_weak);
        bar.value_text(format!("Step {at} of {of}")).build(k)
    });
    let now = col().w_full().gap(NEAR).child(head).children(bar);
    let mut panel = col()
        .w_full()
        .padding(INSET)
        .gap(INSET)
        .radius(k.radius.lg)
        .border(1.0, k.c.border_weak)
        .role("status")
        .child(match job.steps.len() {
            1 => now,
            _ => steps(k, job, Some(now)),
        });
    if job.details {
        panel = panel.child(log(k, &job.log));
    }
    panel
}

fn details(k: &Kit, job: &Job, about: &str) -> El {
    let label = if job.details {
        "Hide details"
    } else {
        "Show details"
    };
    let name = about.to_owned();
    let details = ui::button(label, Look::Plain).expanded(job.details);
    let details = details.on_press(move |app: &mut App| {
        let computer = app.computers.chosen().cloned();
        let key = computer.map(|computer| (computer, name.clone()));
        if let Some(job) = key.and_then(|key| app.jobs.all.get_mut(&key)) {
            job.details = !job.details;
        }
    });
    details.build(k).key("job-details")
}

fn log(k: &Kit, lines: &Kept) -> El {
    ui::printed(k, "job-log", text(lines.text()), 180.0, true)
}

/// What a command printed that has ended: since the last answer, or all of it. It shows the
/// end first, which has the last error.
fn output(k: &Kit, job: &Job) -> El {
    let (title, lines) = match job.details {
        true => ("All output", &job.log),
        false => ("Output", &job.recent),
    };
    let title = text(title).font(k.ty.small).color(k.c.text_muted);
    let lines = ui::printed(k, "job-log", text(lines.text()), 180.0, true);
    col()
        .w_full()
        .gap(TIGHT)
        .py(TIGHT)
        .child(title)
        .child(lines)
}

/// What is asked, with the dungeon and the computer that it is about: a question shows above
/// every screen, also that of another computer.
fn title(asks: &str, about: &str, computer: &Computer) -> String {
    let asks = ui::line(asks.trim_end_matches('?'));
    let name = format!("\u{201c}{}\u{201d}", ui::line(about));
    let place = match computer {
        Computer::Here => "this computer".into(),
        other => other.to_string(),
    };
    if is_general(about) || asks.contains(&name) {
        format!("{asks} on {place}?")
    } else {
        format!("{asks} in {name} on {place}?")
    }
}

/// Dungeon's question `id`, which [`App::asks`] has chosen, above every screen.
pub fn dialog(app: &App, k: &Kit, id: &str, layer: &mut Vec<El>) {
    let Some(number) = app.jobs.asking() else {
        return;
    };
    let mut jobs = app.jobs.all.iter();
    let asking = jobs.find_map(|(key, job)| {
        let (n, question) = job.question.as_ref()?;
        (*n == number).then_some((key, job, question))
    });
    let Some(((computer, dungeon), job, question)) = asking else {
        return;
    };
    let title = title(&job.step().asks, dungeon, computer);
    let recent = job.recent.text();
    let recent: Vec<&str> = recent.lines().map(plain).collect();
    let mut about = recent.join("\n");
    let action = match &question.action {
        Some(action) => ui::sentence(&ui::line(action)),
        // Only without an action: it says what to type.
        None => {
            about = format!("{about}\n\n{}", question.prompt).trim().to_owned();
            "Yes".into()
        }
    };
    let left_out = job.recent.left_out();
    let cut = format!(
        "This is too long to show all of it: {} missing below.",
        match left_out {
            1 => "1 line is".into(),
            _ => format!("{left_out} lines are"),
        }
    );
    let ask = ui::Ask {
        id,
        title: &title,
        about: &about,
        cut: (left_out > 0).then_some(cut.as_str()),
        action: &action,
        refuse: "Cancel",
        danger: question.kind == Kind::Loss,
    };
    ask.build(k, layer, move |app, yes, _| answer(app, number, yes));
}

/// The steps as they are read out.
#[cfg(test)]
pub fn steps_told(runtime: &rune::Runtime<App>) -> Vec<String> {
    let elements = runtime.elements();
    let steps = elements
        .iter()
        .filter(|e| !e.exiting && e.path.contains("/step-"));
    let labels = steps.filter_map(|step| step.label.clone());
    // That at work has a spinner and a button too.
    labels.filter(|label| label.contains(": ")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::{app, runtime, says, settle};
    use crate::fake::{Fake, Reply};
    use crate::screens::Screen;

    fn task(about: &str) -> Task {
        Task {
            about: about.into(),
            args: vec!["reload".into()],
            asks: "Restart".into(),
            doing: "Restarting work".into(),
            done: "Restarted work.".into(),
        }
    }

    fn lines(lines: &[&str]) -> Vec<Reply> {
        lines
            .iter()
            .map(|line| match line.strip_prefix("dungeon: ") {
                Some(error) => Reply::Error(error.into()),
                None => Reply::Line((*line).into()),
            })
            .collect()
    }

    /// Two questions, as `reload` asks with changes waiting while an agent works.
    fn two_questions() -> Fake {
        let mut script = lines(&["memory  4g -> 8g"]);
        script.push(Reply::Ask(Kind::Confirm, "restart it with these changes"));
        script.extend(lines(&[
            "step 3/12  00:41",
            "An agent is still working:",
            "claude",
        ]));
        script.push(Reply::Ask(Kind::Loss, "stop it and restart the dungeon"));
        script.extend(lines(&[
            "dungeon: cancelled; the dungeon keeps running as before",
        ]));
        Fake::new().on("reload", script, 1)
    }

    #[test]
    fn each_question_has_its_own_explanation_and_no_is_told_in_dungeons_words() {
        let mut runtime = runtime(app(two_questions()));
        runtime.update(|app, tx| start(app, task("work"), tx));
        settle(&mut runtime);
        let shown = says(&runtime);
        assert!(shown.contains("memory  4g -> 8g"), "{shown}");
        assert!(shown.contains("Restart it with these changes"), "{shown}");
        assert!(!shown.contains("Type yes"), "{shown}");
        runtime.click("question-agree");
        settle(&mut runtime);
        let shown = says(&runtime);
        assert!(
            shown.contains("An agent is still working:\nclaude"),
            "{shown}"
        );
        assert!(
            !shown.contains("step 3/12\n") && !shown.contains("4g"),
            "{shown}"
        );
        runtime.click("question-refuse");
        settle(&mut runtime);
        let said = "Cancelled; the dungeon keeps running as before";
        let state = State::Refused(said.into());
        assert_eq!(of(&runtime.state, "work").unwrap().state, state);
        assert!(says(&runtime).contains(said));
        // What it may have saved before is read.
        assert!(runtime.state.fake().count("list --json") > 1);
    }

    #[test]
    fn a_dungeon_has_one_job_at_a_time_and_others_do_not_wait() {
        let mut runtime = runtime(app(two_questions()));
        runtime.update(|app, tx| {
            for about in ["work", "work", "scratch", UPDATE, BOOT] {
                start(app, task(about), tx);
            }
        });
        let ran = runtime.state.fake().ran();
        let ran: Vec<&str> = ran.iter().map(String::as_str).collect();
        let changes: Vec<&str> = ran
            .into_iter()
            .filter(|args| !args.ends_with("--json"))
            .collect();
        let wanted = [
            "--dungeon=work reload",
            "--dungeon=scratch reload",
            "reload",
        ];
        assert_eq!(changes, wanted);
    }

    #[test]
    fn a_job_about_no_dungeon_shows_only_where_it_was_started() {
        let mut runtime = runtime(app(Fake::new().on("reload", vec![Reply::Hang], 0)));
        runtime.update(|app, tx| start(app, task(BOOT), tx));
        let k = &crate::look::kit(true);
        let shows = |about| panel(&runtime.state, k, about).is_some();
        assert!(shows(BOOT) && !shows(UPDATE) && !shows(COMPLETION));
        assert!(
            is_working(&runtime.state, UPDATE),
            "they wait for each other"
        );
        assert!(!is_working(&runtime.state, "work"));
    }

    #[test]
    fn a_title_says_which_dungeon_on_which_computer() {
        let other = Computer::Other(crate::computers::Host::new("me@box").unwrap());
        for (asks, about, computer, wanted) in [
            (
                "Delete \u{201c}work\u{201d}?",
                "work",
                &Computer::Here,
                "Delete \u{201c}work\u{201d} on this computer?",
            ),
            (
                "Share ~/my work?",
                "work",
                &other,
                "Share ~/my work in \u{201c}work\u{201d} on me@box?",
            ),
            (
                "Update Dungeon?",
                UPDATE,
                &other,
                "Update Dungeon on me@box?",
            ),
        ] {
            assert_eq!(title(asks, about, computer), wanted);
        }
    }

    #[test]
    fn what_waits_for_an_answer_says_so_and_a_warning_has_no_marker() {
        let script = vec![
            Reply::Line("warning: Agents edit your real files.".into()),
            Reply::Ask(Kind::Confirm, "share it"),
        ];
        let mut runtime = runtime(app(Fake::new().on("reload", script, 0)));
        runtime.update(|app, tx| start(app, task("work"), tx));
        crate::app::testing::show(&mut runtime, Screen::Dungeons);
        let shown = says(&runtime);
        assert!(shown.contains("Waiting for your answer"), "{shown}");
        assert!(shown.contains("| Agents edit your real files."), "{shown}");
        assert!(!shown.contains("warning:"), "{shown}");
    }

    #[test]
    fn escape_refuses_and_an_error_stays_until_it_is_closed() {
        let fake = Fake::new().on("reload", lines(&["ok", "dungeon: no space left"]), 1);
        let mut first = runtime(app(fake));
        first.update(|app, tx| start(app, task("work"), tx));
        settle(&mut first);
        assert!(says(&first).contains("No space left"));

        let mut second = runtime(app(two_questions()));
        second.update(|app, tx| start(app, task("work"), tx));
        settle(&mut second);
        second.key(rune::Key::Escape.into());
        settle(&mut second);
        let state = &of(&second.state, "work").unwrap().state;
        assert!(matches!(state, State::Refused(_)), "{state:?}");
    }

    #[test]
    fn an_image_that_is_built_has_a_bar_until_something_else_is_said() {
        let bar = |replies: &[&str]| {
            let mut script = lines(replies);
            script.push(Reply::Hang);
            let mut runtime = runtime(app(Fake::new().on("reload", script, 0)));
            runtime.update(|app, tx| start(app, task("work"), tx));
            settle(&mut runtime);
            let elements = runtime.elements();
            elements.iter().any(|e| e.key.as_deref() == Some("fill"))
        };
        assert!(bar(&["step 3/12  00:41"]));
        assert!(!bar(&[
            "step 12/12  04:00",
            "Starting dungeon \"work\" ..."
        ]));
    }

    fn sequence(words: &[&str]) -> Sequence {
        let step = |word: &&str| Step {
            args: vec![(*word).into()],
            asks: format!("Do {word}?"),
            doing: format!("Doing {word}"),
            done: format!("Did {word}"),
        };
        Sequence {
            about: "work".into(),
            steps: words.iter().map(step).collect(),
            done: "All done".into(),
            next: None,
            then: Then {
                run: Some(|app, _, _| app.problem = Some("then".into())),
                ..Then::default()
            },
        }
    }

    #[test]
    fn steps_stop_at_the_first_failure_and_go_on_from_there() {
        let broken = Fake::new().on("two", lines(&["dungeon: no space left"]), 1);
        let mut runtime = runtime(app(broken));
        runtime.update(|app, tx| start_all(app, sequence(&["one", "two", "three"]), tx));
        settle(&mut runtime);
        let shown = says(&runtime);
        for words in ["Could not do two", "No space left"] {
            assert!(shown.contains(words), "{words}: {shown}");
        }
        let wanted = [
            "Did one: done",
            "Doing two: failed",
            "Doing three: not done",
        ];
        assert_eq!(steps_told(&runtime), wanted);
        assert!(runtime.state.problem.is_none());
        runtime.click("job-again");
        settle(&mut runtime);
        let fake = runtime.state.fake();
        let count = |word: &str| fake.count(&format!("--dungeon=work {word}"));
        assert_eq!([count("one"), count("two"), count("three")], [1, 2, 0]);
    }

    #[test]
    fn only_dungeons_own_error_is_the_reason_and_the_rest_is_output() {
        // An agent's installer can print what Dungeon prints.
        let faked = Reply::Line("dungeon: run this as root".into());
        let script = vec![faked, Reply::Error("npm failed".into())];
        let mut told = runtime(app(Fake::new().on("reload", script, 1)));
        told.update(|app, tx| start(app, task("work"), tx));
        settle(&mut told);
        let shown = says(&told);
        assert!(
            shown.contains("| Npm failed | Output | dungeon: run this as root"),
            "{shown}"
        );

        let output: Vec<String> = (1..=90).map(|at| format!("npm line {at}.")).collect();
        let output: Vec<Reply> = output.into_iter().map(Reply::Line).collect();
        let mut silent = runtime(app(Fake::new().on("reload", output, 1)));
        silent.update(|app, tx| start(app, task("work"), tx));
        settle(&mut silent);
        let shown = says(&silent);
        for words in ["Dungeon did not say why", "npm line 1.", "npm line 90."] {
            assert!(shown.contains(words), "{words}: {shown}");
        }
    }

    /// The title of the question that shows, which has the dungeon.
    fn place(runtime: &rune::Runtime<App>) -> Option<String> {
        let elements = runtime.elements();
        let mut shown = elements.iter().filter(|element| !element.exiting);
        let place = shown.find(|e| e.text.as_ref().is_some_and(|t| t.starts_with("Restart in")))?;
        place.text.clone()
    }

    #[test]
    fn a_question_stays_until_its_own_answer_and_a_yes_needs_a_look() {
        let mut runtime = runtime(app(two_questions()));
        let of_scratch = Some("Restart in \u{201c}scratch\u{201d} on this computer?".to_owned());
        let of_new = Some("Restart in \u{201c}new\u{201d} on this computer?".to_owned());
        runtime.update(|app, tx| start(app, task("scratch"), tx));
        settle(&mut runtime);
        assert_eq!(place(&runtime), of_scratch);
        // One that comes before it in the alphabet.
        runtime.update(|app, tx| start(app, task("new"), tx));
        settle(&mut runtime);
        assert_eq!(place(&runtime), of_scratch);
        runtime.click("question-agree");
        runtime.frame(0.05);
        runtime.frame(0.05);
        // The next one, where the user may still be pressing.
        assert_eq!(place(&runtime), of_new);
        let asked = |app: &App| of(app, "new").unwrap().question.as_ref().unwrap().0;
        let number = asked(&runtime.state);
        runtime.click("question-agree");
        runtime.frame(0.05);
        runtime.update(|_, tx| tx.focus("question-agree", true));
        runtime.key(rune::Key::Enter.into());
        runtime.frame(0.05);
        assert_eq!(asked(&runtime.state), number);
        // What was meant for the one before does nothing either way.
        let now = 1e9;
        assert!(!runtime.state.may_answer("question-1", true, now));
        assert!(!runtime.state.may_answer("question-1", false, now));
        runtime.update(|app, _| answer(app, 1, true));
        assert_eq!(asked(&runtime.state), number);
        settle(&mut runtime);
        runtime.click("question-agree");
        settle(&mut runtime);
        // The second of "scratch" is older than the second of "new".
        assert_eq!(place(&runtime), of_scratch);
        let focus = crate::app::testing::key_of_focus(&runtime);
        assert_eq!(focus.as_deref(), Some("question-refuse"));
        // Its command ends, so nobody waits for the answer.
        runtime.update(|app, tx| {
            let key = (Computer::Here, "scratch".to_owned());
            let end = End {
                code: Some(1),
                remote: false,
            };
            receive(app, &key, 1, Event::Ended(end), tx);
        });
        settle(&mut runtime);
        assert_eq!(place(&runtime), of_new);
    }

    #[test]
    fn a_long_explanation_keeps_both_ends_and_says_what_is_missing() {
        let mut runtime = runtime(app(two_questions()));
        runtime.update(|app, tx| {
            start(app, task("work"), tx);
            let key = (Computer::Here, "work".to_owned());
            for at in 0..30_000 {
                receive(app, &key, 1, Event::Line(format!("file {at}")), tx);
            }
        });
        settle(&mut runtime);
        let shown = says(&runtime);
        for words in [
            "memory  4g -> 8g",
            "file 29999",
            "lines not shown \u{2026}",
            "This is too long to show all of it",
        ] {
            assert!(shown.contains(words), "{words}");
        }
    }

    #[test]
    fn a_failure_without_a_page_is_shown_with_the_others() {
        let fails = lines(&["dungeon: the volume is in use"]);
        let mut runtime = runtime(app(Fake::new().on("reload", fails, 1)));
        runtime.update(|app, tx| {
            start(app, task("gone"), tx);
            start(app, task("scratch"), tx);
        });
        for screen in [Screen::Dungeons, Screen::Create] {
            crate::app::testing::show(&mut runtime, screen);
            let shown = says(&runtime);
            // That of "scratch" is on its page.
            assert_eq!(shown.matches("The volume is in use").count(), 1, "{shown}");
        }
        runtime.update(|app, _| close(app, "gone"));
        settle(&mut runtime);
        assert!(!says(&runtime).contains("The volume is in use"));
    }

    #[test]
    fn steps_stay_on_the_computer_they_began_on() {
        let ask = vec![Reply::Ask(Kind::Confirm, "go on"), Reply::Line("no".into())];
        let mut runtime = runtime(app(Fake::new().on("one", ask, 0)));
        runtime.update(|app, tx| start_all(app, sequence(&["one", "two"]), tx));
        let Some(Cli::Fake(first)) = runtime.state.cli.clone() else {
            panic!("a test runs a real dungeon");
        };
        runtime.update(|app, _| {
            let host = crate::computers::Host::new("box").unwrap();
            app.computers.add(host).unwrap();
            crate::fake::show(app, Fake::new());
        });
        settle(&mut runtime);
        assert!(says(&runtime).contains("Do one in \u{201c}work\u{201d} on this computer?"));
        runtime.click("question-agree");
        settle(&mut runtime);
        assert_eq!(first.count("--dungeon=work two"), 1);
        assert_eq!(runtime.state.fake().count("--dungeon=work two"), 0);
        // What follows is for who looks at that computer.
        assert!(runtime.state.problem.is_none() && runtime.state.jobs.working().is_none());
    }

    #[test]
    fn a_failure_after_something_was_done_is_told_as_such() {
        let mut script = lines(&["C\tnotes.md\t(changed in both)"]);
        script.push(Reply::Ask(Kind::Confirm, "apply 1 change"));
        script.extend(lines(&["[ok] Done: 1 file written."]));
        let mut runtime = runtime(app(Fake::new().on("reload", script, 1)));
        runtime.update(|app, tx| start(app, task("work"), tx));
        settle(&mut runtime);
        runtime.click("question-agree");
        settle(&mut runtime);
        let shown = says(&runtime);
        assert!(shown.contains("This worked only in part"), "{shown}");
        assert!(
            shown.contains("notes.md") && shown.contains("Done: 1 file"),
            "{shown}"
        );
    }

    #[test]
    fn build_steps_are_progress_and_not_an_explanation() {
        assert_eq!(build_step("step 3/12  00:41"), Some((3, 12)));
        for line in [
            "step by step",
            "steps 1/2",
            "step 1/x",
            "step 0/3",
            "step 4/3",
            "",
        ] {
            assert!(build_step(line).is_none(), "{line}");
        }
    }
}
