//! Commands that change something: at most one for each dungeon at a time. This has their
//! progress, Dungeon's questions, and how they ended.

use std::collections::{BTreeMap, VecDeque};
use std::time::Instant;

use rune::{El, ScrollSpec, Tx, col, row, text};
use rune_kit::{Callout, Kit, ScrollBar, Spinner};

use crate::app::App;
use crate::cli::{End, Event, Kind, Printed, Problem, Question, Running};
use crate::computers::Computer;
use crate::dungeon::Dungeon;
use crate::look::{HAIR, INSET, NEAR};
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

/// What else to do once a task is done.
#[derive(Clone, Copy, Default)]
pub struct Then {
    /// Show what Dungeon said since its last question: it has more to tell than `done`.
    pub tells: bool,
    /// Gets what it printed, unless the user has chosen another computer.
    pub run: Option<fn(&mut App, &str, Printed)>,
}

pub struct Job {
    asks: String,
    doing: String,
    done: String,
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
    then: Then,
    /// Everything it printed, by where, for `then.run`.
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
        Some(&job.doing)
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
    let (Some(computer), Some(cli)) = (app.computers.chosen().cloned(), app.cli.clone()) else {
        return;
    };
    if is_working(app, &task.about) {
        return;
    }
    let mut args = Vec::new();
    if task.about != GENERAL {
        args.push(format!("--dungeon={}", task.about));
    }
    args.extend(task.args);
    let key = (computer, task.about);
    let (ui, about) = (app.ui(), key.clone());
    let running = cli.start(&args, move |event| {
        let key = about.clone();
        ui.send(move |app, _| receive(app, &key, event));
    });
    let (state, running) = match running {
        Ok(running) => (State::Working, Some(running)),
        Err(problem) => (State::Failed(problem), None),
    };
    let job = Job {
        asks: task.asks,
        doing: task.doing,
        done: task.done,
        state,
        started: Instant::now(),
        log: VecDeque::new(),
        recent: Vec::new(),
        progress: String::new(),
        question: None,
        refused: false,
        details: false,
        running,
        then,
        printed: Printed::default(),
    };
    app.jobs.0.insert(key, job);
    tx.wake_at(tx.clock() + 1.0);
}

fn receive(app: &mut App, key: &Key, event: Event) {
    let Some(job) = app.jobs.0.get_mut(key) else {
        return;
    };
    match event {
        Event::Line(line) => {
            if job.then.run.is_some() {
                job.printed.err.push_str(&line);
                job.printed.err.push('\n');
            }
            job.line(ui::clean(&line));
        }
        Event::Output(line) => {
            if job.then.run.is_some() {
                job.printed.out.push_str(&line);
                job.printed.out.push('\n');
            }
            job.line(ui::clean(&line));
        }
        Event::Question(question) => job.question = Some(question),
        Event::Ended(end) => {
            job.end(end);
            let printed = std::mem::take(&mut job.printed);
            let run = job.then.run.filter(|_| job.state == State::Done);
            // Also after a no: a change can be saved by then, waiting for a restart.
            app.changed();
            if let Some(run) = run
                && app.computers.chosen() == Some(&key.0)
            {
                run(app, &key.1, printed);
            }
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

/// "step 3/12  00:41", of an image that is being built.
fn is_step(line: &str) -> bool {
    let words = line.trim().strip_prefix("step ");
    let count = words.and_then(|words| words.split_whitespace().next());
    let parts = count.and_then(|count| count.split_once('/'));
    let number = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    parts.is_some_and(|(at, of)| number(at) && number(of))
}

impl Job {
    /// It failed after it had done what was agreed to: `apply` with files that it leaves alone.
    fn did_something(&self) -> bool {
        self.recent.iter().any(|line| line.starts_with("[ok] "))
    }

    fn line(&mut self, line: String) {
        if !line.trim().is_empty() {
            self.progress = line.trim().to_owned();
        }
        if !is_step(&line) && self.recent.len() < MAX_LINES {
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
    let ended = |callout: Callout| callout.wrap_anywhere().on_close(close).build(k);
    let panel = match &job.state {
        State::Working => working(k, job, about),
        State::Done => {
            let mut callout = Callout::success().title(ui::line(&job.done));
            if job.then.tells {
                callout = callout.description(job.recent.join("\n").trim());
            }
            ended(callout).role("status")
        }
        State::Refused(said) => {
            let callout = Callout::neutral().title("You said no");
            ended(callout.description(ui::clean(said))).role("status")
        }
        State::Failed(Problem::Said(_)) if job.did_something() => {
            let title = format!("This worked only in part: {}", lower(&job.doing));
            let log: Vec<&str> = job.log.iter().map(String::as_str).collect();
            let callout = Callout::warning().title(ui::line(&title)).role("alert");
            ended(callout.description(log.join("\n").trim()))
        }
        State::Failed(problem) => {
            let title = format!("This did not work: {}", lower(&job.doing));
            let callout = Callout::danger().title(ui::line(&title)).role("alert");
            ended(callout.description(ui::clean(&told(problem))))
        }
    };
    Some(panel.key("job"))
}

fn lower(text: &str) -> String {
    let mut letters = text.chars();
    let first = letters.next().into_iter().flat_map(char::to_lowercase);
    first.chain(letters).collect()
}

fn told(problem: &Problem) -> String {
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
    let doing = text(ui::line(&job.doing)).font(k.ty.ui_medium);
    let doing = doing.color(k.c.text_base).truncate();
    let progress = ui::note(k, ui::line(&job.progress)).truncate();
    let elapsed = ui::note(k, crate::cli::elapsed(job.started));
    let name = about.to_owned();
    let details = if job.details {
        "Hide details"
    } else {
        "Show details"
    };
    let details = ui::button(details, Look::Plain).expanded(job.details);
    let details = details.on_press(move |app: &mut App| {
        let computer = app.computers.chosen().cloned();
        let key = computer.map(|computer| (computer, name.clone()));
        if let Some(job) = key.and_then(|key| app.jobs.0.get_mut(&key)) {
            job.details = !job.details;
        }
    });
    let words = col().grow(1.0).min_w(0.0).gap(HAIR);
    let head = row()
        .w_full()
        .gap(INSET)
        .center_y()
        .child(Spinner::new().size(18.0).color(k.c.icon_muted).build(k))
        .child(words.child(doing).child(progress))
        .child(elapsed.font_features([(*b"tnum", 1)]))
        .child(details.build(k).key("job-details"));
    let mut panel = col()
        .w_full()
        .padding(INSET)
        .gap(INSET)
        .radius(k.radius.lg)
        .border(1.0, k.c.border_weak)
        .role("status")
        .child(head);
    if job.details {
        let log: Vec<&str> = job.log.iter().map(String::as_str).collect();
        let log = text(log.join("\n")).font(k.ty.mono).color(k.c.text_muted);
        let scroll = ScrollSpec { stick_bottom: true };
        let log = col()
            .key("job-log")
            .w_full()
            .h(180.0)
            .radius(k.radius.md)
            .fill(k.c.bg_deep)
            .scroll(scroll)
            .child(log.wrap_anywhere().selectable(true).padding(NEAR))
            .scroll_bar(k);
        panel = panel.child(log);
    }
    panel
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
        title: &job.asks,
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
        assert!(is_step("step 3/12  00:41"));
        for line in ["step by step", "steps 1/2", "step 1/x", ""] {
            assert!(!is_step(line), "{line}");
        }
    }
}
