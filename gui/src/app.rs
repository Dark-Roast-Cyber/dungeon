//! The app's state and its window: the sidebar, the chosen screen, and when the list of
//! dungeons is read again.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use rune::prefs::Prefs;
use rune::{
    AppSpec, Chrome, CloseResponse, Cx, El, Key, KeyEvent, QuitResponse, TextEdit, Tx, Waker, col,
    el, row, text,
};
use rune_kit::shell::{
    PaneState, RowStatus, Sidebar, SidebarRow, SplitView, Toolbar, is_sidebar_toggle,
};
use rune_kit::{Kit, Select, SelectOption, SelectState, glyphs};

use crate::cli::{Cli, Printed, Problem};
use crate::computers::{Computer, Computers, Host};
use crate::dungeon::Dungeon;
use crate::icons;
use crate::job::{self, Jobs};
use crate::look::{self, EDGE, HAIR, INSET, NEAR, SIDEBAR_ROW};
use crate::screens::{Screen, computers, create, dungeons, settings, updates};
use crate::terminal::Launch;
use crate::ui::{self, Confirm};

const APP_ID: &str = "io.darkroastcyber.dungeon";
/// Seconds between reads of the list, here and over SSH.
const EVERY: [f64; 2] = [5.0, 15.0];
const SIDEBAR_WIDTHS: [f32; 2] = [200.0, 360.0];
/// In a window narrower than this, the sidebar is as narrow as it can be.
const NARROW: f32 = 860.0;
/// In the list of computers, what opens their screen. No SSH name has a space.
const COMPUTERS: &str = "all computers";

/// What may wait for the window. A command that prints more has to wait.
const QUEUE: usize = 256;
/// How much of it is done before the window is drawn again: this many at least, and then for
/// so long.
const AT_ONCE: (usize, Duration) = (32, Duration::from_millis(10));
/// How long a question has to show before a yes counts: a click or a key that was meant for
/// what was there before must not agree to it.
const LOOK_FIRST: f64 = 0.5;

type Apply = Box<dyn FnOnce(&mut App, &mut Tx) + Send>;

/// Sends work to the UI thread from any other, which waits while there is too much of it. Only
/// made-up dungeons send from the UI thread itself.
#[derive(Clone)]
pub struct Ui {
    sender: SyncSender<Apply>,
    waker: Arc<Mutex<Option<Waker>>>,
}

impl Ui {
    pub fn send(&self, apply: impl FnOnce(&mut App, &mut Tx) + Send + 'static) {
        // It fails only once the app is gone.
        let _ = self.sender.send(Box::new(apply));
        if let Some(wake) = &*self.waker.lock().unwrap_or_else(PoisonError::into_inner) {
            wake();
        }
    }
}

pub struct App {
    pub computers: Computers,
    /// Runs `dungeon` on the chosen computer. None when this one does not have it.
    pub cli: Option<Cli>,
    /// The user's folder on this computer.
    pub home: PathBuf,
    pub screen: Screen,
    /// The chosen computer's dungeons, from the last read that worked.
    pub list: Vec<Dungeon>,
    /// The list was read at least once.
    pub ready: bool,
    /// Why the last read failed.
    pub unreadable: Option<Problem>,
    pub jobs: Jobs,
    pub confirm: Option<Confirm>,
    /// The question that shows, and since when on the window's clock.
    asked: Option<(String, f64)>,
    /// Something this app could not do, until the user closes it.
    pub problem: Option<String>,

    // Each screen's own.
    pub dungeons: dungeons::State,
    pub create: create::State,
    pub updates: updates::State,
    pub adding: computers::State,
    pub settings: settings::State,

    /// The file this app was started from. None in tests.
    pub program: Option<PathBuf>,

    ui: Ui,
    received: Receiver<Apply>,
    reading: bool,
    /// A terminal was opened since the window had the focus.
    left: bool,
    /// When to read the list again, on the window's clock.
    next_read: f64,
    /// Counts changes of the computer: an answer from the one before is dropped.
    turn: u32,
    sidebar: PaneState,
    /// The sidebar's width in a wider window, while this one is [`NARROW`].
    wide: Option<f32>,
    switcher: SelectState,
    /// Terminals that would have opened.
    #[cfg(any(test, feature = "tooling"))]
    launched: Vec<Launch>,
}

impl App {
    pub fn new(computers: Computers) -> Self {
        let (sender, received) = sync_channel(QUEUE);
        let waker = Arc::default();
        let [least, most] = SIDEBAR_WIDTHS;
        Self {
            cli: computers.cli(),
            computers,
            home: std::env::home_dir().unwrap_or_default(),
            screen: Screen::Dungeons,
            list: Vec::new(),
            ready: false,
            unreadable: None,
            jobs: Jobs::default(),
            confirm: None,
            asked: None,
            problem: None,
            dungeons: dungeons::State::default(),
            create: create::State::default(),
            updates: updates::State::default(),
            program: None,
            adding: computers::State::default(),
            settings: settings::State::default(),
            ui: Ui { sender, waker },
            received,
            reading: false,
            left: false,
            next_read: 0.0,
            turn: 0,
            sidebar: PaneState::new(260.0).range(least, most),
            wide: None,
            switcher: SelectState::default(),
            #[cfg(any(test, feature = "tooling"))]
            launched: Vec::new(),
        }
    }

    pub fn ui(&self) -> Ui {
        self.ui.clone()
    }

    /// What is at work, in words: closing this app would break it off.
    pub fn working(&self) -> Option<&str> {
        self.jobs.working().or(self.settings.working())
    }

    /// Names the question to show. This app's own comes first: closing the window comes
    /// before what a command asks.
    fn asks(&self) -> Option<String> {
        match &self.confirm {
            Some(confirm) => Some(format!("confirm-{}", confirm.title)),
            None => self
                .jobs
                .asking()
                .map(|number| format!("question-{number}")),
        }
    }

    /// Whether an answer is for the question that shows, and a yes does not come too soon.
    pub fn may_answer(&self, id: &str, yes: bool, now: f64) -> bool {
        let since = self.asked.as_ref().filter(|(asked, _)| asked == id);
        self.asks().as_deref() == Some(id)
            && (!yes || since.is_some_and(|(_, since)| now - since >= LOOK_FIRST))
    }

    /// Read JSON with a command that changes nothing, then `done`. An answer that comes after
    /// the user has chosen another computer is dropped.
    pub fn read<T: serde::de::DeserializeOwned + Send + 'static>(
        &self,
        args: &[&str],
        done: impl FnOnce(&mut App, Result<T, Problem>, &mut Tx) + Send + 'static,
    ) {
        self.ask(args, Cli::read, done);
    }

    /// The same for a command that prints text.
    pub fn print(
        &self,
        args: &[&str],
        done: impl FnOnce(&mut App, Result<Printed, Problem>, &mut Tx) + Send + 'static,
    ) {
        self.ask(args, Cli::print, done);
    }

    fn ask<T: Send + 'static>(
        &self,
        args: &[&str],
        run: fn(&Cli, &[&str]) -> Result<T, Problem>,
        done: impl FnOnce(&mut App, Result<T, Problem>, &mut Tx) + Send + 'static,
    ) {
        let Some(cli) = self.cli.clone() else {
            return;
        };
        let (ui, turn) = (self.ui(), self.turn);
        #[cfg(any(test, feature = "tooling"))]
        let at_once = matches!(cli, Cli::Fake(_));
        #[cfg(not(any(test, feature = "tooling")))]
        let at_once = false;
        let args: Vec<String> = args.iter().map(ToString::to_string).collect();
        let work = move || {
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            let result = run(&cli, &args);
            ui.send(move |app, tx| {
                if app.turn == turn {
                    done(app, result, tx);
                }
            });
        };
        // A picture is taken on a clock that does not wait for threads.
        if at_once {
            work();
        } else {
            std::thread::spawn(work);
        }
    }

    /// Show `screen`, and let it read what it needs.
    pub fn open(&mut self, screen: Screen) {
        self.screen = screen;
        screen.load(self);
    }

    /// The window has this width now.
    fn resized(&mut self, width: f32) {
        if width >= NARROW {
            if let Some(wide) = self.wide.take() {
                self.sidebar.set_width(wide);
            }
        } else if self.wide.is_none() {
            self.wide = Some(self.sidebar.width());
            self.sidebar.set_width(SIDEBAR_WIDTHS[0]);
        }
    }

    /// The window has the focus again. What was done in a terminal meanwhile is not reported.
    pub fn came_back(&mut self) {
        if std::mem::take(&mut self.left) {
            self.changed();
        }
    }

    /// A command has ended: everything may have changed.
    pub fn changed(&mut self) {
        self.refresh();
        self.screen.changed(self);
    }

    /// Read the list as soon as possible.
    pub fn refresh(&mut self) {
        self.next_read = 0.0;
    }

    /// After a problem that the user may have solved.
    pub fn try_again(&mut self) {
        self.computers.look_again();
        #[cfg(any(test, feature = "tooling"))]
        if matches!(self.cli, Some(Cli::Fake(_))) {
            self.refresh();
            return self.screen.load(self);
        }
        self.cli = self.computers.cli();
        self.refresh();
        self.screen.load(self);
    }

    /// Show the dungeons of the computer that is chosen now.
    pub fn computer_changed(&mut self) {
        self.turn += 1;
        #[cfg(any(test, feature = "tooling"))]
        let is_fake = matches!(self.cli, Some(Cli::Fake(_)));
        #[cfg(not(any(test, feature = "tooling")))]
        let is_fake = false;
        if !is_fake {
            self.cli = self.computers.cli();
        }
        (self.list, self.ready, self.unreadable) = (Vec::new(), false, None);
        self.dungeons = dungeons::State::default();
        self.create = create::State::default();
        self.settings.computer_changed();
        self.updates = updates::State::default();
        self.reading = false;
        self.refresh();
        self.open(Screen::Dungeons);
    }

    /// Show the dungeons of another computer.
    pub fn choose(&mut self, computer: Computer) {
        self.problem = self.computers.choose(computer).err();
        self.computer_changed();
    }

    /// Seconds from one list to the next.
    pub fn reads_every(remote: bool) -> f64 {
        EVERY[usize::from(remote)]
    }

    pub fn is_remote(&self) -> bool {
        matches!(self.computers.chosen(), Some(Computer::Other(_)))
    }

    /// A path on the chosen computer, short if it is in the user's home here or was typed so for
    /// another one: see [`App::typed_folder`].
    pub fn tilde(&self, path: &Path) -> String {
        if self.is_remote() {
            let path = path.to_string_lossy();
            return match path.strip_prefix("./") {
                Some(below) => format!("~/{below}"),
                None => path.into_owned(),
            };
        }
        crate::dungeon::tilde(path, &self.home)
    }

    /// What was typed in a `ui::folder_field`, as an argument for `dungeon`.
    pub fn typed_folder(&self, typed: &str) -> Result<String, String> {
        let typed = typed.trim();
        // A command starts in the home on another computer.
        let below = typed.strip_prefix("~/").or((typed == "~").then_some("."));
        match below {
            Some(below) if self.is_remote() => Ok(format!("./{below}")),
            Some(below) => Ok(self.home.join(below).to_string_lossy().into_owned()),
            None if typed.is_empty() => Err("Choose a folder.".into()),
            None if typed.starts_with('/') || Path::new(typed).is_absolute() => Ok(typed.into()),
            None => Err("Write the whole folder, starting with / or ~/.".into()),
        }
    }

    /// The system's dialog, for a folder on this computer.
    pub fn choose_folder(
        &mut self,
        access: impl Fn(&mut App) -> &mut TextEdit + 'static,
        tx: &mut Tx,
    ) {
        tx.open_folder(rune::FileDialogOptions::default(), chosen(access));
    }

    /// The same for a file whose name ends with `.` and `ending`.
    pub fn choose_file(
        &mut self,
        ending: &str,
        access: impl Fn(&mut App) -> &mut TextEdit + 'static,
        tx: &mut Tx,
    ) {
        let options = rune::FileDialogOptions {
            filters: vec![(format!("*.{ending}"), vec![ending.to_owned()])],
            ..rune::FileDialogOptions::default()
        };
        tx.open_file(options, chosen(access));
    }

    /// Run `dungeon` with `args` in a terminal window, in `folder` or else the home.
    pub fn terminal(&mut self, args: &[String], folder: Option<&Path>) {
        if let Some(cli) = &self.cli {
            let launch = cli.in_terminal(args, folder);
            self.launch(launch);
        }
    }

    /// [`App::terminal`] for what may only print something and end: the window stays.
    pub fn terminal_to_read(&mut self, args: &[String], folder: Option<&Path>) {
        if let Some(cli) = &self.cli {
            let launch = cli.in_terminal(args, folder);
            self.launch(Launch {
                stays: true,
                ..launch
            });
        }
    }

    /// Sign in on another computer by hand, to accept its key.
    pub fn connect_once(&mut self, host: &Host) {
        let launch = Launch {
            program: "ssh".into(),
            // Also if the user's SSH settings say never or always: here they can decide.
            args: ["-o", "StrictHostKeyChecking=ask", "--", host.as_str()]
                .map(Into::into)
                .into(),
            folder: self.home.clone(),
            stays: false,
        };
        self.launch(launch);
    }

    fn launch(&mut self, launch: Launch) {
        self.left = true;
        // Tests and made-up dungeons never open a terminal.
        #[cfg(any(test, feature = "tooling"))]
        if cfg!(test) || matches!(self.cli, Some(Cli::Fake(_))) {
            return self.launched.push(launch);
        }
        self.problem = None;
        // Whether a terminal opens is known only after a moment.
        let ui = self.ui();
        std::thread::spawn(move || {
            if let Err(problem) = crate::terminal::open(&launch) {
                ui.send(move |app, _| app.problem = Some(problem));
            }
        });
    }

    /// Take in what the made-up `dungeon` has answered so far, without a frame.
    #[cfg(feature = "tooling")]
    pub fn catch_up(&mut self) {
        while let Ok(apply) = self.received.try_recv() {
            apply(self, &mut Tx::default());
        }
    }

    #[cfg(test)]
    pub fn fake(&self) -> &crate::fake::Fake {
        match &self.cli {
            Some(Cli::Fake(fake)) => fake,
            _ => panic!("a test runs a real dungeon"),
        }
    }

    fn listed(&mut self, result: Result<Vec<Dungeon>, Problem>, now: f64) {
        self.reading = false;
        // Unless a job has ended meanwhile.
        if self.next_read == f64::INFINITY {
            self.next_read = now + Self::reads_every(self.is_remote());
        }
        match result {
            Ok(list) => {
                self.dungeons.listed(&list, !self.ready);
                if let Some(computer) = self.computers.chosen() {
                    self.jobs.listed(computer, &list);
                }
                (self.list, self.ready, self.unreadable) = (list, true, None);
                if self.screen == Screen::Dungeons {
                    dungeons::list_read(self);
                }
            }
            Err(problem) => {
                // Logins that fail again and again can lock the user out there.
                if self.is_remote() {
                    self.next_read = f64::INFINITY;
                }
                self.unreadable = Some(problem);
            }
        }
        // They can change in an editor or another window too.
        if self.screen == Screen::Settings {
            settings::load(self);
        }
    }
}

/// Takes the answer of a system dialog into a field.
fn chosen(
    access: impl Fn(&mut App) -> &mut TextEdit + 'static,
) -> impl FnOnce(&mut App, rune::FileDialogResult, &mut Tx) {
    move |app, answer, _| match answer {
        Ok(Some(path)) => *access(app) = TextEdit::new(path.to_string_lossy()),
        Ok(None) => {}
        Err(e) => {
            let text = format!("The dialog did not open: {e}. You can type it instead.");
            app.problem = Some(text);
        }
    }
}

/// Runs at the start of each frame, and when something wakes the window.
fn poll(app: &mut App, clock: f64, tx: &mut Tx) -> bool {
    let due = !app.reading && app.cli.is_some() && clock >= app.next_read;
    // Each change of the window's visibility wakes this once.
    if due && tx.window_visible() {
        (app.reading, app.next_read) = (true, f64::INFINITY);
        app.read(&["list", "--json"], |app, result, tx| {
            app.listed(result, tx.clock());
        });
    }
    let (mut count, until) = (0, Instant::now() + AT_ONCE.1);
    while let Ok(apply) = app.received.try_recv() {
        apply(app, tx);
        count += 1;
        if count >= AT_ONCE.0 && Instant::now() > until {
            // The rest comes with the next frame.
            tx.wake_at(clock);
            break;
        }
    }
    let changed = count > 0;
    let asks = app.asks();
    if app.asked.as_ref().map(|(asked, _)| asked) != asks.as_ref() {
        app.asked = asks.map(|asks| (asks, clock));
    }
    let working = app.jobs.working().is_some();
    if tx.window_visible() {
        if working {
            // For the time it has taken.
            tx.wake_at(clock + 1.0);
        }
        if !app.reading && app.cli.is_some() && app.next_read.is_finite() {
            tx.wake_at(app.next_read.max(clock));
        }
    }
    changed || working
}

/// Closing the window while a command works would break it off half-way.
fn may_close(app: &mut App) -> bool {
    let Some(doing) = app.working() else {
        return true;
    };
    app.confirm = Some(Confirm {
        title: "Dungeon is still at work".into(),
        about: format!(
            "{doing} has not finished. If you close this window now, it can stop half-way."
        ),
        action: "Close anyway".into(),
        refuse: "Keep open",
        run: Rc::new(|app, tx| {
            app.jobs = Jobs::default();
            app.settings = settings::State::default();
            tx.quit();
        }),
    });
    false
}

fn sidebar(app: &App, k: &Kit, layer: &mut Vec<El>) -> El {
    let link = |screen: Screen, label: &str, icon: &'static rune::Icon| {
        let has_news = screen == Screen::Updates && app.updates.has_news();
        let mut row = SidebarRow::new(label)
            .icon(icon)
            .height(k.text_size(SIDEBAR_ROW))
            .selected(app.screen == screen)
            .on_select(move |app: &mut App, _: &mut Tx| app.open(screen));
        let key = format!("screen-{screen:?}").to_lowercase();
        let mut name = label.to_owned();
        if has_news {
            // In red: a dungeon that runs has a dot as the words are.
            let dot = el().size(7.0, 7.0).radius(3.5).fill(k.c.icon_accent);
            row = row.status(RowStatus::Other(dot));
            name.push_str(", new versions found");
        }
        k.focus_ring(row.build(k), 2.0, -2.0).label(name).key(key)
    };
    let mut sidebar = Sidebar::new()
        .label("Dungeons")
        .row_gap(HAIR)
        .header_padding(0.0, INSET)
        .header(match app.computers.all().is_empty() {
            true => link(Screen::Computers, "Add a computer", &glyphs::PLUS),
            false => switcher(app, k, layer),
        });
    if app.cli.is_some() {
        // Above the list, so that a long one does not push it away.
        sidebar = sidebar.header(link(Screen::Create, "New dungeon", &glyphs::PLUS));
        for row in dungeons::sidebar(app, k) {
            sidebar = sidebar.child(row);
        }
        sidebar = sidebar
            .footer(link(Screen::Updates, "Updates", &icons::UPDATES))
            .footer(link(Screen::Settings, "Settings", &icons::SETTINGS));
    }
    sidebar.build(k)
}

/// Whose dungeons these are, and the way to the list of computers.
fn switcher(app: &App, k: &Kit, layer: &mut Vec<El>) -> El {
    let id = |computer: &Computer| match computer {
        Computer::Here => String::new(),
        Computer::Other(host) => host.to_string(),
    };
    let all = app.computers.all();
    let mut options: Vec<SelectOption> = all
        .iter()
        .map(|computer| SelectOption::new(id(computer), computer.to_string()))
        .collect();
    options.push(SelectOption::new(COMPUTERS, "Add or remove computers…"));
    let current = app.computers.chosen().map(id);
    Select::options("computer", options)
        .label("Computer")
        .placeholder("Choose a computer")
        .icon(&icons::COMPUTER)
        .current(current.as_deref())
        .fill()
        .open_state(&app.switcher, |app: &mut App| &mut app.switcher)
        .on_choose(move |app: &mut App, chosen, _: &mut Tx| {
            if chosen == COMPUTERS {
                app.open(Screen::Computers);
            } else if let Some(computer) = all.iter().find(|computer| id(computer) == chosen) {
                app.choose(computer.clone());
            }
        })
        .build(k, layer)
}

/// Shortcuts of the whole window; `gui/README.md` lists them.
fn on_key(app: &mut App, key: &KeyEvent, _: &mut Tx) -> bool {
    // A question waits for its answer.
    if app.asks().is_some() {
        return false;
    }
    if is_sidebar_toggle(key) {
        app.sidebar.toggle();
        return true;
    }
    if key.mods.shift || key.mods.alt {
        return false;
    }
    let screen = match key {
        key if key.key == Key::Function(5) || key.is_command('r') => {
            app.try_again();
            return true;
        }
        // As the sidebar has nothing but computers then.
        _ if app.cli.is_none() => return false,
        key if key.is_command('n') => Screen::Create,
        key if key.is_command(',') => Screen::Settings,
        _ => return false,
    };
    app.open(screen);
    true
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    // Enter presses what has the focus, as Space does.
    cx.press_on_return();
    let k = &look::kit(cx.system_dark()).with_text_scale(cx.system_text_scale());
    let mut layer = Vec::new();
    let title = app.screen.title(app);
    let heading = text(title.clone()).role("heading").font(k.ty.body_medium);
    let heading = heading.color(k.c.text_base).truncate();
    // In line with the page below.
    let heading = row().min_w(0.0).pl(EDGE - INSET + HAIR).child(heading);
    let toolbar = Toolbar::new().label(title).leading(heading);
    let toolbar = app.screen.toolbar(app, k, toolbar);
    // Its own edge is half as wide as that of the page, and there is a gap before this.
    let toolbar = toolbar.trailing(el().w(EDGE - 2.0 * NEAR).a11y_hidden());
    let mut main = col().w_full().h_full().min_h(0.0);
    if let Some(problem) = &app.problem {
        let close = ui::button("Close", ui::Look::Plain);
        let close = close.on_press(|app: &mut App, _: &mut Tx| app.problem = None);
        let close = close.build(k).key("problem-close");
        let banner = ui::banner(k, "That did not work", problem, [close]);
        main = main.child(col().w_full().padding(INSET).child(banner.key("problem")));
    }
    let content = app.screen.view(app, k, &mut layer);
    let sidebar = sidebar(app, k, &mut layer);
    match (app.asks(), &app.confirm) {
        (Some(id), Some(confirm)) => ui::confirm(k, &id, confirm, &mut layer),
        (Some(id), None) => job::dialog(app, k, &id, &mut layer),
        _ => {}
    }
    // Room for a Mac's window buttons. Pictures and tests would have it everywhere.
    let inset = if cfg!(target_os = "macos") {
        cx.titlebar_inset()
    } else {
        0.0
    };
    let shell = SplitView::new(main.child(content))
        .sidebar(&app.sidebar, |app: &mut App| &mut app.sidebar, sidebar)
        .toolbar(toolbar)
        .titlebar_inset(inset)
        .main_min_width(420.0)
        .flat_main(true)
        .reduced_motion(cx.is_reduced_motion())
        .build(k);
    let root = rune_kit::root(shell, layer);
    let root = root.on_layout(|app: &mut App, [_, _, width, _]| app.resized(width));
    root.on_window_focus(|app: &mut App, focused, _: &mut Tx| {
        if focused {
            app.came_back();
        }
    })
}

fn spec() -> AppSpec<App> {
    AppSpec {
        min_size: Some((720.0, 480.0)),
        poll: Some(poll),
        on_key: Some(on_key),
        #[cfg(feature = "tooling")]
        scenes: crate::screens::SCENES,
        setup: Some(|app, waker| {
            *app.ui.waker.lock().unwrap_or_else(PoisonError::into_inner) = Some(waker);
        }),
        ..AppSpec::without_init("Dungeon", (1000.0, 700.0), view)
    }
}

pub fn run() {
    // A Mac takes it from the app's bundle. Without an icon the app still works.
    #[cfg(not(target_os = "macos"))]
    let _ = rune::set_app_icon(include_bytes!("../assets/icon-256.png").as_slice());
    let init = || {
        let can_run = !cfg!(target_os = "macos");
        let computers = Computers::new(Prefs::open(APP_ID), crate::cli::locate(), can_run);
        let mut app = App::new(computers);
        // Before an update replaces the file: Linux then gives its path another name.
        app.program = std::env::current_exe().ok();
        app
    };
    spec()
        .with_init(init)
        .app_id(APP_ID)
        .chrome(Chrome {
            full_size_content: true,
            traffic_lights: Some((16.0, 18.0)),
            drag_regions: true,
        })
        .on_close_request(|app, _| match may_close(app) {
            true => CloseResponse::Close,
            false => CloseResponse::Defer,
        })
        .on_quit_request(|app, _| match may_close(app) {
            true => QuitResponse::Quit,
            false => QuitResponse::Defer,
        })
        .run();
}

/// The app without a window, for the tests of every screen.
#[cfg(test)]
pub mod testing {
    use rune::{Env, Runtime};

    use super::*;
    use crate::fake::{self, Fake};

    pub fn app(fake: Fake) -> App {
        let mut app = App::new(Computers::new(Prefs::memory(), None, true));
        fake::show(&mut app, fake);
        app
    }

    /// Drawn once the list has been read.
    pub fn runtime(app: App) -> Runtime<App> {
        tall(app, 1000.0)
    }

    /// [`runtime`] for a long page: a click needs its target in sight.
    pub fn tall(app: App, height: f32) -> Runtime<App> {
        let env = Env::new(true, 1.0);
        let mut runtime = spec()
            .with_state(app)
            .headless_runtime((1000.0, height), env);
        settle(&mut runtime);
        runtime
    }

    pub fn show(runtime: &mut Runtime<App>, screen: Screen) {
        runtime.update(|app, _| app.open(screen));
        settle(runtime);
    }

    /// Long enough for answers of the fake to arrive and for motion to end.
    pub fn settle(runtime: &mut Runtime<App>) {
        for _ in 0..8 {
            runtime.frame(0.1);
        }
    }

    /// Every text in the window.
    pub fn says(runtime: &Runtime<App>) -> String {
        let elements = runtime.elements();
        let texts = elements.iter().filter(|element| !element.exiting);
        let texts: Vec<String> = texts.filter_map(|element| element.text.clone()).collect();
        texts.join(" | ")
    }

    pub fn key_of_focus(runtime: &Runtime<App>) -> Option<String> {
        let elements = runtime.elements();
        elements.iter().find(|element| element.focused)?.key.clone()
    }

    pub fn launched(runtime: &Runtime<App>) -> &[Launch] {
        &runtime.state.launched
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{app, runtime, says, settle, show};
    use super::*;
    use crate::fake::{Fake, LIST, Reply};

    fn reads(runtime: &rune::Runtime<App>) -> usize {
        runtime.state.fake().count("list --json")
    }

    #[test]
    fn the_list_is_read_again_every_few_seconds() {
        let mut runtime = runtime(app(Fake::new()));
        assert_eq!(reads(&runtime), 1);
        for _ in 0..12 {
            runtime.frame(1.0);
        }
        assert_eq!(reads(&runtime), 3);
    }

    #[test]
    fn an_answer_from_the_computer_before_is_dropped() {
        let mut app = app(Fake::new());
        let tx = &mut Tx::default();
        app.read::<Vec<Dungeon>>(&["list", "--json"], |app, list, _| {
            app.list = list.unwrap();
        });
        app.computer_changed();
        while let Ok(apply) = app.received.try_recv() {
            apply(&mut app, tx);
        }
        assert!(app.list.is_empty());
    }

    #[test]
    fn the_window_stays_open_while_dungeon_is_at_work() {
        let mut runtime = runtime(app(Fake::new().on("start", vec![Reply::Hang], 0)));
        assert!(may_close(&mut runtime.state));
        runtime.click("dungeon-scratch");
        settle(&mut runtime);
        runtime.click("start");
        runtime.update(|app, _| assert!(!may_close(app)));
        settle(&mut runtime);
        assert!(says(&runtime).contains("Starting scratch has not finished"));
        runtime.click("question-refuse");
        settle(&mut runtime);
        assert!(runtime.state.jobs.working().is_some());
    }

    #[test]
    fn the_sidebar_has_words_for_what_needs_the_user() {
        let runtime = runtime(app(Fake::new()));
        let row = |name: &str| {
            let elements = runtime.elements();
            let key = format!("dungeon-{name}");
            let row = elements.iter().find(|e| e.key.as_ref() == Some(&key));
            let row = row.unwrap();
            let inside = elements.iter().filter(|e| e.path.starts_with(&row.path));
            let words: Vec<String> = inside.filter_map(|e| e.text.clone()).collect();
            (words.join(" "), row.accessible_name.clone().unwrap())
        };
        for (name, words, read) in [
            ("work", "work Restart needed", "work, Restart needed"),
            ("scratch", "scratch", "scratch, Stopped"),
            ("broken", "broken Not usable", "broken, Not usable"),
        ] {
            assert_eq!(row(name), (words.into(), read.into()));
        }
    }

    #[test]
    fn a_narrow_window_has_a_narrow_sidebar_until_it_is_wide_again() {
        let mut app = app(Fake::new());
        app.sidebar.set_width(300.0);
        for (window, wanted) in [
            (1000.0, 300.0),
            (720.0, 200.0),
            (700.0, 200.0),
            (900.0, 300.0),
        ] {
            app.resized(window);
            assert_eq!(app.sidebar.width(), wanted, "{window}");
        }
    }

    #[test]
    fn shortcuts_work_but_not_past_a_question() {
        let mut runtime = runtime(app(Fake::new()));
        let command = |c| {
            let cmd = rune::Mods {
                cmd: true,
                ..rune::Mods::default()
            };
            KeyEvent {
                key: Key::Command(c),
                mods: cmd,
            }
        };
        runtime.key(command('n'));
        settle(&mut runtime);
        assert_eq!(runtime.state.screen, Screen::Create);
        // Also while a field has the focus.
        runtime.update(|_, tx| tx.focus("create-name", true));
        settle(&mut runtime);
        runtime.key(command(','));
        settle(&mut runtime);
        assert_eq!(runtime.state.screen, Screen::Settings);
        let before = reads(&runtime);
        for key in [command('r'), Key::Function(5).into()] {
            runtime.key(key);
            settle(&mut runtime);
        }
        assert_eq!(reads(&runtime), before + 2);
        let mut hide = command('b');
        hide.mods.shift = true;
        runtime.key(hide);
        settle(&mut runtime);
        assert!(!runtime.state.sidebar.is_open());

        runtime.update(|app, _| {
            app.confirm = Some(Confirm {
                title: "Sure?".into(),
                about: String::new(),
                action: "Yes".into(),
                refuse: "No",
                run: Rc::new(|_, _| {}),
            });
        });
        settle(&mut runtime);
        runtime.key(command('n'));
        settle(&mut runtime);
        assert_eq!(runtime.state.screen, Screen::Settings);
    }

    #[test]
    fn a_flood_neither_fills_the_memory_nor_stops_the_window() {
        let mut runtime = runtime(app(Fake::new()));
        let ui = runtime.state.ui();
        let sent = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = Arc::clone(&sent);
        let sent = move || sent.load(std::sync::atomic::Ordering::Relaxed);
        std::thread::spawn(move || {
            for _ in 0..3000 {
                ui.send(|app, _| {
                    app.turn += 1;
                    std::thread::sleep(Duration::from_millis(1));
                });
                counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
        });
        while sent() < QUEUE {
            std::thread::yield_now();
        }
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(sent(), QUEUE, "who sends more has to wait");
        runtime.frame(0.1);
        let done = runtime.state.turn as usize;
        assert!((AT_ONCE.0..QUEUE).contains(&done), "{done} before a frame");
    }

    #[test]
    fn folders_are_whole_paths_here_and_elsewhere() {
        let mut app = app(Fake::new());
        #[cfg(unix)]
        assert_eq!(app.typed_folder(" ~/a b ").unwrap(), "/home/me/a b");
        assert!(app.typed_folder("").is_err() && app.typed_folder("src").is_err());
        app.computers.add(Host::new("box").unwrap()).unwrap();
        assert_eq!(app.typed_folder("~/a b").unwrap(), "./a b");
        assert_eq!(app.tilde("./a b".as_ref()), "~/a b");
        assert_eq!(app.typed_folder("/srv/x").unwrap(), "/srv/x");
        assert_eq!(app.tilde("/home/me/x".as_ref()), "/home/me/x");
    }

    #[test]
    fn every_control_has_a_name_and_no_text_misleads() {
        let hostile = LIST.replace("trial", "tr\\u202eial\\u0007");
        let mut runtime = runtime(app(Fake::new().lists(Ok(&hostile))));
        for screen in [
            Screen::Dungeons,
            Screen::Create,
            Screen::Updates,
            Screen::Settings,
            Screen::Computers,
        ] {
            show(&mut runtime, screen);
            let elements = runtime.elements();
            let name = |element: &rune::ElementInfo| {
                let names = [&element.accessible_name, &element.label, &element.text];
                names
                    .into_iter()
                    .flatten()
                    .find(|name| !name.is_empty())
                    .cloned()
            };
            for element in &elements {
                let control = ["button", "textbox", "combobox", "switch", "radio"];
                if control.contains(&element.role) {
                    // The box around a field's text is a "textbox" too; the text has the name.
                    let mut inside = elements
                        .iter()
                        .filter(|e| e.path.starts_with(&element.path));
                    let named = inside.any(|element| name(element).is_some());
                    assert!(named, "{screen:?}: {} {}", element.role, element.path);
                }
                let name = name(element);
                let name = name.unwrap_or_default();
                let bad = |c: char| ui::misleads(c) || (c.is_control() && c != '\n');
                assert!(!name.contains(bad), "{screen:?}: {name:?}");
            }
        }
    }
}
