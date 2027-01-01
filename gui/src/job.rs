//! Commands that change something: at most one for each dungeon at a time, or several that
//! run one after the other. This has their progress, Dungeon's questions, and how they ended.

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::time::Instant;

use rune::{El, Tx, col, el, row, text};
use rune_kit::{Callout, Kit, Spinner, glyphs};

use crate::app::App;
use crate::cli::{Cli, End, Event, Kind, Printed, Problem, Question, Running};
use crate::computers::Computer;
use crate::dungeon::Dungeon;
use crate::look::{HAIR, INSET, NEAR, TIGHT};
use crate::ui::{self, Look};

/// A job that is not about one dungeon.
pub const GENERAL: &str = "";
/// Lines that are kept.
const MAX_LINES: usize = 1000;

/// A command to run, and how to call it.
#[derive(Clone)]
pub struct Task {
    /// The dungeon, or [`GENERAL`].
    pub about: String,
    /// After `dungeon --dungeon=NAME`. Never with `--yes`.
    pub args: Vec<String>,
    /// "Restart work?", above Dungeon's explanation.
    pub asks: String,
    /// "Restarting work"
    pub doing: String,
    /// "Restarted work."
    pub done: String,
}

/// Commands that belong together, each run once the one before has succeeded. The first that
/// fails or is refused stops them, and the user can go on from there.
pub struct Sequence {
    /// The dungeon, or [`GENERAL`].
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
    log: VecDeque<String>,
    /// What it printed since the last answer: what a question is about, or why it failed.
    recent: Vec<String>,
    progress: String,
    question: Option<Question>,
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
    /// The user said no. It can have changed something before it asked.
    Refused(String),
    Failed(Problem),
}

type Key = (Computer, String);

#[derive(Default)]
pub struct Jobs(BTreeMap<Key, Job>);

impl Jobs {
    fn on<'a>(&'a self, computer: &Computer, about: &str) -> Option<&'a Job> {
        self.0.get(&(computer.clone(), about.to_owned()))
    }

    /// One that is at work on any computer, in words.
    pub fn working(&self) -> Option<&str> {
        let mut jobs = self.0.values();
        let job = jobs.find(|job| job.state == State::Working)?;
        Some(&job.step().doing)
    }

    /// Forget how jobs ended whose dungeon is gone. An error stays to be read.
    pub fn listed(&mut self, computer: &Computer, dungeons: &[Dungeon]) {
        self.0.retain(|(on, about), job| {
            on != computer
                || about == GENERAL
                || matches!(job.state, State::Working | State::Failed(_))
                || dungeons.iter().any(|dungeon| dungeon.name == *about)
        });
    }

    fn asking(&self) -> Option<(&Key, &Job, &Question)> {
        let mut jobs = self.0.iter();
        jobs.find_map(|(key, job)| Some((key, job, job.question.as_ref()?)))
    }
}

/// The job about `about` on the chosen computer.
pub fn of<'a>(app: &'a App, about: &str) -> Option<&'a Job> {
    app.jobs.on(app.computers.chosen()?, about)
}

pub fn is_working(app: &App, about: &str) -> bool {
    of(app, about).is_some_and(|job| job.state == State::Working)
}

/// Forget how the job about `about` ended.
pub fn close(app: &mut App, about: &str) {
    if let Some(computer) = app.computers.chosen().cloned() {
        app.jobs.0.remove(&(computer, about.to_owned()));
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
        log: VecDeque::new(),
        recent: Vec::new(),
        progress: String::new(),
        question: None,
        refused: false,
        details: false,
        running: None,
        printed: Printed::default(),
    };
    app.jobs.0.insert(key.clone(), job);
    run_step(app, &key, tx);
}

/// Run the step that stopped the job about `about` again, and then the rest.
fn try_again(app: &mut App, about: &str, tx: &mut Tx) {
    let Some(computer) = app.computers.chosen().cloned() else {
        return;
    };
    let key = (computer, about.to_owned());
    let stopped = app.jobs.0.get_mut(&key);
    if let Some(job) = stopped.filter(|job| job.state != State::Working) {
        job.started = Instant::now();
        run_step(app, &key, tx);
    }
}

fn run_step(app: &mut App, key: &Key, tx: &mut Tx) {
    let ui = app.ui();
    let Some(job) = app.jobs.0.get_mut(key) else {
        return;
    };
    let mut args = Vec::new();
    if key.1 != GENERAL {
        args.push(format!("--dungeon={}", key.1));
    }
    args.extend(job.step().args.iter().cloned());
    job.turn += 1;
    job.recent.clear();
    job.progress.clear();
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
    let job = app.jobs.0.get_mut(key);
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
        Event::Question(question) => job.question = Some(question),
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

fn answer(app: &mut App, yes: bool) {
    let asking = app.jobs.asking().map(|(key, ..)| key.clone());
    let Some(job) = asking.and_then(|key| app.jobs.0.get_mut(&key)) else {
        return;
    };
    if let (Some(question), Some(running)) = (job.question.take(), &job.running) {
        job.refused = !yes;
        job.recent.clear();
        running.answer(&question, yes);
    }
}

/// The numbers of "step 3/12  00:41", of an image that is being built.
fn build_step(line: &str) -> Option<(&str, &str)> {
    let count = line.trim().strip_prefix("step ")?.split_whitespace().next();
    let (at, of) = count?.split_once('/')?;
    let number = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    (number(at) && number(of)).then_some((at, of))
}

impl Job {
    fn step(&self) -> &Step {
        &self.steps[self.at]
    }

    /// Everything it printed.
    fn log(&self) -> String {
        let lines: Vec<&str> = self.log.iter().map(String::as_str).collect();
        lines.join("\n")
    }

    /// How many steps are behind it.
    pub fn steps_done(&self) -> usize {
        self.at + usize::from(self.state == State::Done)
    }

    /// "Step 2 of 4: sharing ~/src/app", or only what it does if that is all.
    fn heading(&self) -> String {
        let doing = &self.step().doing;
        match self.steps.len() {
            1 => doing.clone(),
            all => format!("Step {} of {all}: {}", self.at + 1, lower(doing)),
        }
    }

    fn keep(&mut self, line: &str, part: fn(&mut Printed) -> &mut String) {
        if self.then.run.is_some() {
            let text = part(&mut self.printed);
            text.push_str(line);
            text.push('\n');
        }
    }

    /// The command failed after it had done what was agreed to: `apply` with files that it
    /// leaves alone.
    fn did_something(&self) -> bool {
        self.recent.iter().any(|line| line.starts_with("[ok] "))
    }

    fn line(&mut self, line: String) {
        if let Some((at, of)) = build_step(&line) {
            self.progress = format!("Building the system image: step {at} of {of}");
        } else if !line.trim().is_empty() {
            self.progress = line.trim().to_owned();
        }
        if build_step(&line).is_none() && self.recent.len() < MAX_LINES {
            self.recent.push(line.clone());
        }
        if self.log.len() == MAX_LINES {
            self.log.pop_front();
        }
        self.log.push_back(line);
    }

    fn end(&mut self, end: End) {
        self.running = None;
        self.question = None;
        let problem = || end.problem(&self.recent.join("\n"));
        self.state = match (end.success(), self.refused) {
            (true, false) => State::Done,
            (true, true) => State::Refused(self.recent.join("\n").trim().to_owned()),
            (false, true) => match problem() {
                Problem::Said(text) => State::Refused(text),
                other => State::Failed(other),
            },
            (false, false) => State::Failed(problem()),
        };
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
            .child(steps(k, job).py(TIGHT))
            .action(again.build(k).key("job-again"))
    };
    let ended = |callout: Callout| callout.wrap_anywhere().on_close(close).build(k);
    let panel = match &job.state {
        State::Working => working(k, job, about),
        State::Done => {
            let mut callout = Callout::success().title(ui::line(&job.done));
            if job.then.tells {
                callout = callout.description(job.recent.join("\n").trim());
            }
            if let Some(next) = &job.next {
                let (args, folder) = (next.args.clone(), next.folder.clone());
                let open = ui::button(&next.action, Look::Main);
                let open = open.on_press(move |app: &mut App, _: &mut Tx| {
                    app.terminal(&args, folder.as_deref());
                });
                let open = open.build(k).key("job-next");
                callout = callout.description(ui::clean(&next.about)).action(open);
            }
            ended(callout).role("status")
        }
        State::Refused(said) => {
            let callout = Callout::neutral().title("You said no");
            ended(stopped(callout.description(ui::clean(said)))).role("status")
        }
        State::Failed(problem) => {
            let doing = lower(&job.step().doing);
            let said = matches!(problem, Problem::Said(_));
            let (callout, title, told) = if said && job.did_something() {
                let title = format!("This worked only in part: {doing}");
                (Callout::warning(), title, job.log())
            } else {
                let title = format!("This did not work: {doing}");
                (Callout::danger(), title, told(problem))
            };
            let told = ending(told.trim());
            let callout = callout.title(ui::line(&title)).role("alert");
            let mut callout = stopped(callout.description(ui::clean(&told)));
            if job.log.len() > told.lines().count() {
                callout = callout.action(details(k, job, about));
                if job.details {
                    callout = callout.child(log(k, job));
                }
            }
            ended(callout)
        }
    };
    Some(panel.key("job"))
}

/// What is done, what is not, and what is at work between them.
fn steps(k: &Kit, job: &Job) -> El {
    let rows = job.steps.iter().enumerate().map(|(at, step)| {
        let is_here = at == job.at && job.state != State::Done;
        let (icon, color, words, status) = if at < job.steps_done() {
            let done = step.done.trim_end_matches('.');
            (Some(&glyphs::CHECK), k.c.success.icon, done, "Done")
        } else if is_here && job.state == State::Working {
            (None, k.c.text_base, step.doing.as_str(), "Now")
        } else if is_here && matches!(job.state, State::Failed(_)) {
            let words = step.doing.as_str();
            (Some(&glyphs::CLOSE), k.c.danger.icon, words, "Failed")
        } else {
            let words = step.doing.as_str();
            (None, k.c.icon_faint, words, "Not done")
        };
        let mark = match icon {
            Some(icon) => rune::icon(icon, 14.0).color(color),
            None => el().size(6.0, 6.0).radius(3.0).fill(color),
        };
        let words = text(ui::line(words)).font(k.ty.small);
        let words = words.color(if is_here {
            k.c.text_base
        } else {
            k.c.text_muted
        });
        row()
            .w_full()
            .gap(NEAR)
            .center_y()
            .child(el().size(16.0, 16.0).center().child(mark).a11y_hidden())
            .child(words.truncate().grow(1.0).min_w(0.0))
            .child(ui::note(k, status))
            .key(format!("step-{at}"))
    });
    col().w_full().gap(TIGHT).children(rows).key("job-steps")
}

fn lower(text: &str) -> String {
    let mut letters = text.chars();
    let first = letters.next().into_iter().flat_map(char::to_lowercase);
    first.chain(letters).collect()
}

/// The last lines: an installer can fail with pages of output, which the details have.
fn ending(text: &str) -> String {
    const MOST: usize = 8;
    let lines = text.lines().filter(|line| !line.trim().is_empty());
    let lines: Vec<&str> = lines.collect();
    match lines.len().checked_sub(MOST) {
        None | Some(0) => text.to_owned(),
        Some(left_out) => format!("\u{2026}\n{}", lines[left_out..].join("\n")),
    }
}

/// Why a command failed, for the user.
pub fn told(problem: &Problem) -> String {
    match problem {
        Problem::Said(text) => text.clone(),
        Problem::NoConnection(text) => format!(
            "The connection to the other computer failed. If this had started there, it may \
             still go on.\n{text}"
        ),
        other => crate::screens::computers::explain(other).1,
    }
}

fn working(k: &Kit, job: &Job, about: &str) -> El {
    let doing = text(ui::line(&job.heading())).font(k.ty.ui_medium);
    let doing = doing.color(k.c.text_base).truncate();
    let progress = ui::note(k, ui::line(&job.progress)).truncate();
    let elapsed = ui::note(k, crate::cli::elapsed(job.started));
    let words = col().grow(1.0).min_w(0.0).gap(HAIR);
    let head = row()
        .w_full()
        .gap(INSET)
        .center_y()
        .child(Spinner::new().size(18.0).color(k.c.icon_muted).build(k))
        .child(words.child(doing).child(progress))
        .child(elapsed.font_features([(*b"tnum", 1)]))
        .child(details(k, job, about));
    let mut panel = col()
        .w_full()
        .padding(INSET)
        .gap(INSET)
        .radius(k.radius.lg)
        .border(1.0, k.c.border_weak)
        .role("status")
        .child(head);
    if job.steps.len() > 1 {
        panel = panel.child(steps(k, job));
    }
    if job.details {
        panel = panel.child(log(k, job));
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
        if let Some(job) = key.and_then(|key| app.jobs.0.get_mut(&key)) {
            job.details = !job.details;
        }
    });
    details.build(k).key("job-details")
}

fn log(k: &Kit, job: &Job) -> El {
    ui::printed(k, "job-log", text(job.log()), 180.0, true)
}

/// Dungeon's question, above every screen. One at a time.
pub fn dialog(app: &App, k: &Kit, layer: &mut Vec<El>) {
    let Some(((computer, _), job, question)) = app.jobs.asking() else {
        return;
    };
    let mut about = job.recent.join("\n").trim().to_owned();
    if app.computers.chosen() != Some(computer) {
        about = format!("On {computer}:\n{about}");
    }
    let action = match &question.action {
        Some(action) => ui::sentence(&ui::line(action)),
        // Only without an action: it says what to type.
        None => {
            about = format!("{about}\n\n{}", question.prompt).trim().to_owned();
            "Yes".into()
        }
    };
    let ask = ui::Ask {
        title: &job.step().asks,
        about: &about,
        action: &action,
        refuse: "Cancel",
        danger: question.kind == Kind::Loss,
    };
    ask.build(
        k,
        layer,
        |app, _| answer(app, true),
        |app, _| answer(app, false),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::{app, runtime, says, settle};
    use crate::fake::{Fake, Reply};

    fn task(about: &str) -> Task {
        Task {
            about: about.into(),
            args: vec!["reload".into()],
            asks: "Restart work?".into(),
            doing: "Restarting work".into(),
            done: "Restarted work.".into(),
        }
    }

    fn lines(lines: &[&str]) -> Vec<Reply> {
        lines
            .iter()
            .map(|line| Reply::Line((*line).into()))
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
            for about in ["work", "work", "scratch", GENERAL] {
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
        for words in [
            "This did not work: doing two",
            "No space left",
            "Did one | Done",
            "Doing two | Failed",
            "Doing three | Not done",
        ] {
            assert!(shown.contains(words), "{words}: {shown}");
        }
        assert!(runtime.state.problem.is_none());
        runtime.click("job-again");
        settle(&mut runtime);
        let fake = runtime.state.fake();
        let count = |word: &str| fake.count(&format!("--dungeon=work {word}"));
        assert_eq!([count("one"), count("two"), count("three")], [1, 2, 0]);
    }

    #[test]
    fn a_long_error_is_cut_and_the_details_have_all_of_it() {
        let output: Vec<String> = (1..=30).map(|at| format!("npm line {at}.")).collect();
        let output: Vec<&str> = output.iter().map(String::as_str).collect();
        let mut script = lines(&["Installing claude ..."]);
        script.extend(lines(&output));
        script.extend(lines(&["dungeon: it failed"]));
        let cut = Fake::new().on("reload", lines(&output), 1);
        let mut first = runtime(app(cut));
        first.update(|app, tx| start(app, task("work"), tx));
        settle(&mut first);
        let shown = says(&first);
        assert!(
            shown.contains("npm line 30.") && !shown.contains("npm line 20."),
            "{shown}"
        );

        let mut second = runtime(app(Fake::new().on("reload", script, 1)));
        second.update(|app, tx| start(app, task("work"), tx));
        settle(&mut second);
        assert!(!says(&second).contains("npm line 1."));
        second.click("job-details");
        settle(&mut second);
        assert!(says(&second).contains("npm line 1."));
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
        assert!(says(&runtime).contains("On This computer"));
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
        assert_eq!(build_step("step 3/12  00:41"), Some(("3", "12")));
        for line in ["step by step", "steps 1/2", "step 1/x", ""] {
            assert!(build_step(line).is_none(), "{line}");
        }
    }
}
