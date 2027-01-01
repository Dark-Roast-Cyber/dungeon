//! Which screens there are. To add one: a file here with `title` and `view`, a `State` in
//! `App` if it has any, and a line in each of the lists below. A screen starts commands with
//! `job::start`, reads JSON with `App::read` and opens terminals with `App::terminal`; on
//! which computer is not its concern.

pub mod computers;
pub mod create;
pub mod dungeons;
pub mod settings;
pub mod updates;

use rune::El;
use rune_kit::Kit;

use crate::app::App;
#[cfg(feature = "tooling")]
use crate::fake::{self, Fake};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Dungeons,
    Create,
    Updates,
    Settings,
    Computers,
}

impl Screen {
    pub fn title(self, app: &App) -> String {
        match self {
            Self::Dungeons => dungeons::title(app),
            Self::Create => create::TITLE.into(),
            Self::Updates => updates::TITLE.into(),
            Self::Settings => settings::TITLE.into(),
            Self::Computers => computers::TITLE.into(),
        }
    }

    /// Read what it shows besides the list of dungeons, with `App::read`. This runs when it
    /// is opened and after each command.
    pub fn load(self, app: &mut App) {
        match self {
            Self::Dungeons => dungeons::load(app),
            Self::Create | Self::Updates | Self::Settings | Self::Computers => {}
        }
    }

    /// Dialogs and menus go on `layer`.
    pub fn view(self, app: &App, k: &Kit, layer: &mut Vec<El>) -> El {
        match self {
            Self::Dungeons => dungeons::view(app, k, layer),
            Self::Create => create::view(app, k),
            Self::Updates => updates::view(app, k),
            Self::Settings => settings::view(app, k),
            Self::Computers => computers::view(app, k),
        }
    }
}

#[cfg(feature = "tooling")]
type Scene = (&'static str, fn(&mut App));

/// States to take pictures of, with `--scene NAME`. Each starts with `fake::show`.
#[cfg(feature = "tooling")]
pub const SCENES: &[Scene] = &[
    ("dungeons", |app| fake::show(app, Fake::new())),
    ("dungeons-error", |app| {
        fake::show(app, Fake::new());
        app.dungeons.selected = Some("broken".into());
    }),
    ("first-dungeon", |app| {
        fake::show(app, Fake::new().lists(Ok("[]")))
    }),
    ("not-installed", |app| {
        fake::show(app, Fake::new());
        app.cli = None;
    }),
    ("new-computer", |app| {
        computers::scene(app, crate::cli::Problem::NewHost)
    }),
    ("no-login", |app| {
        computers::scene(app, crate::cli::Problem::NoLogin)
    }),
    ("working", |app| {
        dungeons::scene(app, dungeons::Scene::Working)
    }),
    ("question", |app| {
        dungeons::scene(app, dungeons::Scene::Question)
    }),
    ("failed", |app| {
        dungeons::scene(app, dungeons::Scene::Failed)
    }),
    ("older-dungeon", |app| {
        dungeons::scene(app, dungeons::Scene::Older)
    }),
    ("dungeon-menu", |app| {
        dungeons::scene(app, dungeons::Scene::Menu)
    }),
    ("dungeon-share", |app| {
        dungeons::scene(app, dungeons::Scene::Share)
    }),
    ("dungeon-changes", |app| {
        dungeons::scene(app, dungeons::Scene::Changes)
    }),
    ("dungeon-agents", |app| {
        dungeons::scene(app, dungeons::Scene::Agents)
    }),
    ("dungeon-connect", |app| {
        dungeons::scene(app, dungeons::Scene::Connect)
    }),
    ("dungeon-connect-remote", |app| {
        dungeons::scene(app, dungeons::Scene::ConnectRemote)
    }),
    ("dungeon-details", |app| {
        dungeons::scene(app, dungeons::Scene::Details)
    }),
    ("dungeon-stopped", |app| {
        dungeons::scene(app, dungeons::Scene::Stopped)
    }),
    ("dungeon-wrong", |app| {
        dungeons::scene(app, dungeons::Scene::Wrong)
    }),
    ("create", |app| on(app, Screen::Create)),
    ("updates", |app| on(app, Screen::Updates)),
    ("settings", |app| on(app, Screen::Settings)),
    ("computers", |app| on(app, Screen::Computers)),
];

#[cfg(feature = "tooling")]
fn on(app: &mut App, screen: Screen) {
    fake::show(app, Fake::new());
    app.open(screen);
}
