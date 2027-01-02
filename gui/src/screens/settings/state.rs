//! What the settings are and how they change: what `config --json` said, and the changes
//! that wait for their turn. A change shows at once. They run one after the other, so that
//! the last one wins, and then `config --json` has the last word.

use std::collections::{BTreeMap, VecDeque};
use std::path::Path;

use rune::TextEdit;
use rune_kit::SelectState;
use serde::Deserialize;
use serde_json::Value;

use crate::app::App;
use crate::cli::{Cli, Event, Problem, Running};
use crate::computers::Computer;
use crate::kept::Kept;
use crate::ui;

/// `dungeon config --json`, described in docs/architecture.md.
#[derive(Debug, Clone, Deserialize)]
pub struct Shown {
    pub file: String,
    pub error: Option<String>,
    pub settings: Vec<Setting>,
    pub dungeons: Vec<Dungeon>,
    pub folders: Vec<Folder>,
    pub boot: Boot,
    /// The file cannot be read: the values are those from before, or none.
    #[serde(skip)]
    pub broken: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Setting {
    pub key: String,
    #[serde(rename = "type")]
    pub kind: Kind,
    pub choices: Option<Vec<String>>,
    scopes: Vec<String>,
    default: Value,
    value: Option<Value>,
    pub effective: Value,
    pub applies: String,
    pub title: String,
    pub help: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Bool,
    Choice,
    Choices,
    Number,
    Text,
    Addresses,
    /// From a newer Dungeon.
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Dungeon {
    pub name: String,
    pub exists: bool,
    settings: Vec<Own>,
}

#[derive(Debug, Clone, Deserialize)]
struct Own {
    key: String,
    own: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Folder {
    /// As the file has it, such as "~/src/api".
    key: String,
    pub path: String,
    pub own: BTreeMap<String, Option<Value>>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Boot {
    pub on: Option<bool>,
}

/// Whom a setting is for.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Of {
    #[default]
    Every,
    Dungeon(String),
    Folder(String),
}

/// What a command that is about no dungeon was started for here.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum General {
    Boot,
    Completion,
}

/// One setting of one of them, on one computer.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Place {
    computer: Computer,
    pub of: Of,
    pub key: String,
}

pub struct Field {
    pub edit: TextEdit,
    /// The text that came from Dungeon or goes to it. One that differs is being typed, and
    /// stays. None: it was refused, and waits to be corrected.
    from: Option<String>,
}

pub struct Refusal {
    pub text: String,
    /// What was typed, so that leaving the field does not try the same again.
    tried: Option<String>,
}

struct Change {
    place: Place,
    cli: Cli,
    args: Vec<String>,
    /// What will be there, or None to follow the general setting or the default.
    want: Option<Value>,
}

#[derive(Default)]
pub struct State {
    pub shown: Option<Shown>,
    /// Why the last read failed.
    pub trouble: Option<Problem>,
    pub of: Of,
    /// The first one runs.
    queue: VecDeque<Change>,
    running: Option<Running>,
    /// What the running one printed.
    printed: Kept,
    /// Why it will fail, in Dungeon's words.
    error: Option<String>,
    /// What changes left behind, until `config --json` has been read again.
    saved: BTreeMap<Place, Option<Value>>,
    /// Changed since the app started.
    changed: Vec<Place>,
    pub refused: BTreeMap<Place, Refusal>,
    pub fields: BTreeMap<Place, Field>,
    pub menus: BTreeMap<String, SelectState>,
    /// Counts reads and changes: an answer from before the last one is old.
    asked: u64,
    /// Something changed that takes a restart.
    pub restart: bool,
    /// Dungeons whose restart was started here.
    pub restarted: Vec<String>,
    /// "Turn on" was pressed for starting at boot.
    pub general: Option<General>,
    /// The list that is getting an address.
    pub adding: Option<Place>,
    pub folder: NewFolder,
}

/// The form for a folder that has no settings of its own yet.
#[derive(Default)]
pub struct NewFolder {
    pub open: bool,
    pub typed: TextEdit,
    pub wrong: Option<String>,
}

impl State {
    /// Changes that wait still go to the computer they were made for.
    pub fn computer_changed(&mut self) {
        let old = std::mem::take(self);
        *self = Self {
            queue: old.queue,
            running: old.running,
            printed: old.printed,
            error: old.error,
            refused: old.refused,
            asked: old.asked + 1,
            ..Self::default()
        };
    }

    /// For the question before the window closes.
    pub fn working(&self) -> Option<&str> {
        (!self.queue.is_empty()).then_some("Saving your settings")
    }

    pub fn setting(&self, key: &str) -> Option<&Setting> {
        let mut settings = self.shown.as_ref()?.settings.iter();
        settings.find(|setting| setting.key == general_key(key))
    }

    /// The settings that the chosen scope has.
    pub fn settings(&self) -> impl Iterator<Item = &Setting> {
        let scope = match self.of {
            Of::Every => "general",
            Of::Dungeon(_) => "dungeon",
            Of::Folder(_) => "folder",
        };
        let all = self.shown.iter().flat_map(|shown| &shown.settings);
        all.filter(move |setting| setting.scopes.iter().any(|s| s == scope))
    }

    /// What is set at this very place, or will be after the changes that wait.
    pub fn own(&self, place: &Place) -> Option<Value> {
        let mut waiting = self.queue.iter().rev();
        if let Some(change) = waiting.find(|change| change.place == *place) {
            return change.want.clone();
        }
        if let Some(saved) = self.saved.get(place) {
            return saved.clone();
        }
        let shown = self.shown.as_ref()?;
        match &place.of {
            Of::Every => self.setting(&place.key)?.value.clone(),
            Of::Dungeon(name) => {
                let mut dungeons = shown.dungeons.iter();
                let dungeon = dungeons.find(|dungeon| dungeon.name == *name)?;
                let mut settings = dungeon.settings.iter();
                settings.find(|own| own.key == place.key)?.own.clone()
            }
            Of::Folder(path) => {
                let mut folders = shown.folders.iter();
                let folder = folders.find(|folder| folder.path == *path)?;
                folder.own.get(&place.key)?.clone()
            }
        }
    }

    /// What holds there without a setting of its own.
    pub fn inherited(&self, place: &Place) -> Value {
        let default = || {
            let setting = self.setting(&place.key);
            setting.map_or(Value::Null, |setting| setting.default.clone())
        };
        match place.of {
            Of::Every => default(),
            _ => self.own(&place.general()).unwrap_or_else(default),
        }
    }

    /// What holds there. Lists of one dungeon come on top of the general ones: see `list`.
    pub fn value(&self, place: &Place) -> Value {
        self.own(place).unwrap_or_else(|| self.inherited(place))
    }

    /// The chosen dungeon is not there any more. What the user does next must not go to
    /// every dungeon instead, so they choose again.
    pub fn is_gone(&self) -> bool {
        let (Of::Dungeon(name), Some(shown)) = (&self.of, &self.shown) else {
            return false;
        };
        !shown.broken && !shown.dungeons.iter().any(|dungeon| dungeon.name == *name)
    }

    /// The one with settings that was typed, in another spelling perhaps. `path` is what
    /// [`App::typed_folder`] makes of it.
    pub fn folder(&self, typed: &str, path: &str) -> Option<&Folder> {
        // Paths are equal whatever slashes they have.
        let is = |one: &str| {
            [typed.trim(), path]
                .map(Path::new)
                .contains(&Path::new(one))
        };
        let mut folders = self.shown.iter().flat_map(|shown| &shown.folders);
        folders.find(|folder| is(&folder.key) || is(&folder.path))
    }

    /// The folder whose settings were just written and that Dungeon calls by another name: it
    /// resolves links, and `~` on another computer.
    fn follow(&mut self, before: &[Folder]) {
        let (Of::Folder(path), Some(shown)) = (&self.of, &self.shown) else {
            return;
        };
        let set = self.saved.iter().filter(|(place, _)| place.of == self.of);
        let set: Vec<(&str, &Value)> = set
            .filter_map(|(place, want)| Some((place.key.as_str(), want.as_ref()?)))
            .collect();
        if set.is_empty() || shown.folders.iter().any(|folder| folder.path == *path) {
            return;
        }
        // It was written, so it is one of these, and most likely one that has changed.
        let fits = |folder: &&Folder| {
            let own = |key| folder.own.get(key).and_then(Option::as_ref);
            set.iter().all(|(key, want)| holds(own(*key), want))
        };
        let fits: Vec<&Folder> = shown.folders.iter().filter(fits).collect();
        let new = fits.iter().filter(|folder| !before.contains(folder));
        let new: Vec<&Folder> = new.copied().collect();
        if let ([folder], _) | (_, [folder]) = (&new[..], &fits[..]) {
            self.of = Of::Folder(folder.path.clone());
        }
    }

    pub fn is_waiting(&self, of: &Of) -> bool {
        self.queue.iter().any(|change| change.place.of == *of)
    }

    pub fn was_changed(&self, place: &Place) -> bool {
        self.changed.contains(place) && !self.refused.contains_key(place)
    }

    /// Give each field of the chosen scope its text, except where the user is typing.
    fn fill(&mut self, computer: &Computer) {
        let text = |kind| matches!(kind, Kind::Number | Kind::Text | Kind::Addresses);
        let places: Vec<(Place, bool)> = self
            .settings()
            .filter(|setting| text(setting.kind))
            .map(|setting| {
                let (computer, of) = (computer.clone(), self.of.clone());
                let key = key_of(&of, &setting.key);
                (Place { computer, of, key }, setting.kind == Kind::Addresses)
            })
            .collect();
        for (place, adds) in places {
            // The field below a list is for the next address.
            let text = match adds {
                true => String::new(),
                false => plain(self.own(&place).as_ref()),
            };
            let field = self.fields.entry(place).or_insert_with(|| Field {
                edit: TextEdit::new(""),
                from: Some(String::new()),
            });
            if field.from.as_ref() == Some(&field.edit.text) {
                if field.edit.text != text {
                    field.edit = TextEdit::new(&text);
                }
                field.from = Some(text);
            }
        }
    }
}

impl Place {
    /// None only without a computer, and then there are no settings to show.
    pub fn new(app: &App, of: Of, key: &str) -> Option<Self> {
        let computer = app.computers.chosen()?.clone();
        let key = key_of(&of, key);
        Some(Self { computer, of, key })
    }

    fn general(&self) -> Self {
        Self {
            of: Of::Every,
            key: general_key(&self.key).to_owned(),
            computer: self.computer.clone(),
        }
    }
}

/// The usual dungeon has another key in a folder.
pub const USUAL: &str = "default_dungeon";
const IN_FOLDER: &str = "dungeon";

fn key_of(of: &Of, key: &str) -> String {
    match of {
        Of::Folder(_) if key == USUAL => IN_FOLDER.into(),
        _ => key.into(),
    }
}

fn general_key(key: &str) -> &str {
    if key == IN_FOLDER { USUAL } else { key }
}

/// A value as it is typed.
pub fn plain(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Bool(on)) => if *on { "on" } else { "off" }.into(),
        Some(Value::Array(list)) => {
            let list: Vec<String> = list.iter().map(|entry| plain(Some(entry))).collect();
            list.join(", ")
        }
        Some(other) => other.to_string(),
    }
}

pub fn entries(value: Option<&Value>) -> Vec<String> {
    let list = value.and_then(Value::as_array).into_iter().flatten();
    list.map(|entry| plain(Some(entry))).collect()
}

/// Whether `want` was written there. A list can have had other entries.
fn holds(own: Option<&Value>, want: &Value) -> bool {
    match want {
        Value::Array(_) => {
            let own = entries(own);
            entries(Some(want)).iter().all(|entry| own.contains(entry))
        }
        _ => plain(own) == plain(Some(want)),
    }
}

pub fn choose(app: &mut App, of: Of) {
    app.settings.of = of;
    (app.settings.adding, app.settings.folder) = (None, NewFolder::default());
    fill(app);
}

fn fill(app: &mut App) {
    if let Some(computer) = app.computers.chosen() {
        app.settings.fill(computer);
    }
}

fn waits_here(app: &App) -> bool {
    let here = app.computers.chosen();
    let mut queue = app.settings.queue.iter();
    queue.any(|change| Some(&change.place.computer) == here)
}

/// Read them again. While changes wait, the last of them does this.
pub fn load(app: &mut App) {
    if waits_here(app) {
        return;
    }
    app.settings.asked += 1;
    let asked = app.settings.asked;
    app.read(&["config", "--json"], move |app, result, _| {
        if app.settings.asked == asked {
            read(app, result);
        }
    });
}

fn read(app: &mut App, result: Result<Shown, Problem>) {
    let computer = super::elsewhere(app);
    let state = &mut app.settings;
    let mut shown = match result {
        Ok(shown) => shown,
        Err(problem) => {
            state.trouble = Some(problem);
            return;
        }
    };
    state.trouble = None;
    // Dungeon means the computer it runs on.
    if let Some(name) = computer {
        for setting in &mut shown.settings {
            for words in [&mut setting.title, &mut setting.help] {
                *words = words.replace("this computer", &name);
            }
        }
    }
    // Also an unreadable folder of dungeons is an error, but then there are values.
    let unknown = |setting: &Setting| setting.effective.is_null();
    shown.broken = shown.error.is_some() && shown.settings.iter().all(unknown);
    let before = state.shown.take();
    let folders = before.as_ref().map(|before| before.folders.clone());
    if shown.broken
        && let Some(before) = before
    {
        let (file, error, broken) = (shown.file, shown.error, true);
        shown = Shown {
            file,
            error,
            broken,
            ..before
        };
    }
    state.shown = Some(shown);
    state.follow(&folders.unwrap_or_default());
    let here = app.computers.chosen();
    state.saved.retain(|place, _| Some(&place.computer) != here);
    fill(app);
}

/// Write one setting. `words` come after `dungeon config`.
fn change(app: &mut App, place: Place, words: Vec<String>, want: Option<Value>) {
    let Some(cli) = app.cli.clone() else {
        return;
    };
    let mut args = Vec::new();
    if let Of::Dungeon(name) = &place.of {
        args.push(format!("--dungeon={name}"));
    }
    args.push("config".into());
    args.extend(words);
    if let Of::Folder(path) = &place.of {
        // After "config set" and before a `--`.
        args.insert(2, format!("--folder={path}"));
    }
    let state = &mut app.settings;
    state.refused.remove(&place);
    state.asked += 1;
    state.queue.push_back(Change {
        place,
        cli,
        args,
        want,
    });
    if state.queue.len() == 1 {
        run(app);
    }
}

/// `value` is text that may have been typed: it never becomes an option.
pub fn set(app: &mut App, place: Place, value: &str, want: Value) {
    let words = ["set", &place.key, "--", value].map(ToString::to_string);
    change(app, place, words.into(), Some(want));
}

pub fn unset(app: &mut App, place: Place) {
    app.settings.fields.remove(&place);
    let words = vec!["unset".into(), place.key.clone()];
    change(app, place, words, None);
    fill(app);
}

pub fn flip(app: &mut App, place: Place) {
    // What it is now, not when it was drawn: a second press can come before the next frame.
    let on = app.settings.value(&place) != Value::Bool(true);
    let words = ["set", &place.key, if on { "on" } else { "off" }];
    let words = words.map(ToString::to_string).into();
    change(app, place, words, Some(on.into()));
}

/// Change a list and leave its other entries alone.
pub fn edit(app: &mut App, place: Place, add: &[String], remove: &[String]) {
    let mut list = entries(app.settings.own(&place).as_ref());
    list.retain(|entry| !remove.contains(entry));
    list.extend(add.iter().cloned());
    let mut words = vec!["set".into(), place.key.clone()];
    words.extend(remove.iter().map(|entry| format!("--remove={entry}")));
    words.extend(add.iter().map(|entry| format!("--add={entry}")));
    let want = (!list.is_empty()).then(|| list.into());
    change(app, place, words, want);
}

/// Save what was typed, when the user leaves the field or presses Enter (`again`: also what
/// was refused already).
pub fn save(app: &mut App, place: &Place, again: bool) {
    let state = &mut app.settings;
    let Some(field) = state.fields.get(place) else {
        return;
    };
    let text = field.edit.text.trim().to_owned();
    let refusal = state.refused.get(place);
    if !again && refusal.is_some_and(|refusal| refusal.tried.as_ref() == Some(&text)) {
        return;
    }
    let same = text == plain(state.own(place).as_ref());
    if let Some(field) = state.fields.get_mut(place) {
        field.from = Some(field.edit.text.clone());
    }
    if same {
        state.refused.remove(place);
    } else if text.is_empty() {
        unset(app, place.clone());
    } else {
        let number = text.parse::<u64>().ok().map(Value::from);
        let want = number.unwrap_or_else(|| text.clone().into());
        set(app, place.clone(), &text, want);
    }
}

/// Take out everything that one dungeon or folder has of its own among `places`.
pub fn unset_all(app: &mut App, places: &[Place]) {
    for place in places {
        if app.settings.own(place).is_some() {
            unset(app, place.clone());
        }
    }
}

/// Close the field below a list, with what is in it.
pub fn leave(app: &mut App, place: &Place) {
    app.settings.adding = None;
    app.settings.refused.remove(place);
    app.settings.fields.remove(place);
    fill(app);
}

/// Add the addresses that were typed below a list.
pub fn add(app: &mut App, place: &Place) {
    let own = entries(app.settings.own(place).as_ref());
    let Some(field) = app.settings.fields.get_mut(place) else {
        return;
    };
    let typed = field.edit.text.split([',', ' ']).map(str::trim);
    let typed: Vec<String> = typed
        .filter(|text| !text.is_empty() && !own.iter().any(|own| own == text))
        .map(Into::into)
        .collect();
    // It is emptied when this has worked, and kept when it is refused.
    field.from = Some(field.edit.text.clone());
    app.settings.adding = None;
    if typed.is_empty() {
        app.settings.refused.remove(place);
        fill(app);
    } else {
        edit(app, place.clone(), &typed, &[]);
    }
}

fn run(app: &mut App) {
    let ui = app.ui();
    let state = &mut app.settings;
    (state.printed, state.error) = (Kept::default(), None);
    let Some(next) = state.queue.front() else {
        return;
    };
    let report = move |event| ui.send(move |app, _| receive(app, event));
    match next.cli.start(&next.args, report) {
        Ok(running) => state.running = Some(running),
        Err(problem) => ended(app, Err(problem)),
    }
}

pub fn receive(app: &mut App, event: Event) {
    let state = &mut app.settings;
    match event {
        Event::Line(line) | Event::Output(line) => state.printed.push(line),
        Event::Error(error) => state.error = Some(error),
        // These commands have none today, and this screen has no place for one.
        Event::Question(question) => {
            if let Some(running) = &state.running {
                running.answer(&question, false);
            }
        }
        Event::Ended(end) => {
            let result = match end.success() {
                true => Ok(()),
                false => Err(end.failure(state.error.as_deref(), &state.printed.text())),
            };
            ended(app, result);
        }
    }
}

fn ended(app: &mut App, result: Result<(), Problem>) {
    let state = &mut app.settings;
    state.running = None;
    let Some(change) = state.queue.pop_front() else {
        return;
    };
    let place = change.place;
    let here = app.computers.chosen() == Some(&place.computer);
    match result {
        Ok(()) => {
            let setting = state.setting(&place.key);
            if here && setting.is_some_and(|setting| setting.applies == "restart") {
                state.restart = true;
                app.refresh();
            }
            let state = &mut app.settings;
            if here && !state.changed.contains(&place) {
                state.changed.push(place.clone());
            }
            state.saved.insert(place, change.want);
        }
        // What the user wants by now may be something else.
        Err(_) if state.queue.iter().any(|later| later.place == place) => {}
        Err(problem) => {
            let field = state.fields.get_mut(&place);
            let tried = field.map(|field| {
                field.from = None;
                field.edit.text.trim().to_owned()
            });
            let mut text = crate::job::told(&problem);
            if problem == Problem::Silent {
                text = format!("{text}\n\nOutput:\n{}", state.printed.text());
            }
            let text = ui::clean(&text);
            state.refused.insert(place, Refusal { text, tried });
        }
    }
    run(app);
    if here {
        load(app);
    }
}
