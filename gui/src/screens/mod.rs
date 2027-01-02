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
use rune_kit::shell::Toolbar;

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

    /// Read what it shows besides the list of dungeons, with `App::read`, when it is opened.
    pub fn load(self, app: &mut App) {
        match self {
            Self::Dungeons => dungeons::load(app),
            Self::Create => create::load(app),
            Self::Updates => updates::load(app),
            Self::Settings => settings::load(app),
            Self::Computers => {}
        }
    }

    /// A command has ended, or the user comes back from a terminal.
    pub fn changed(self, app: &mut App) {
        match self {
            Self::Updates => updates::changed(app),
            other => other.load(app),
        }
    }

    /// What is beside the title: how it is, and what can be done with all of it.
    pub fn toolbar(self, app: &App, k: &Kit, toolbar: Toolbar) -> Toolbar {
        match self {
            Self::Dungeons => dungeons::toolbar(app, k, toolbar),
            Self::Updates => updates::toolbar(app, k, toolbar),
            _ => toolbar,
        }
    }

    /// Dialogs and menus go on `layer`.
    pub fn view(self, app: &App, k: &Kit, layer: &mut Vec<El>) -> El {
        match self {
            Self::Dungeons => dungeons::view(app, k, layer),
            Self::Create => create::view(app, k),
            Self::Updates => updates::view(app, k, layer),
            Self::Settings => settings::view(app, k, layer),
            Self::Computers => computers::view(app, k, layer),
        }
    }
}

#[cfg(feature = "tooling")]
type Scene = (&'static str, fn(&mut App));

/// States to take pictures of, with `--scene NAME`. Each starts with `fake::show`.
#[cfg(feature = "tooling")]
pub const SCENES: &[Scene] = &[
    ("dungeons", |app| {
        dungeons::scene(app, dungeons::Scene::Usual)
    }),
    ("dungeon", |app| dungeons::scene(app, dungeons::Scene::Calm)),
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
    ("question-long", |app| {
        dungeons::scene(app, dungeons::Scene::LongQuestion)
    }),
    ("failed", |app| {
        dungeons::scene(app, dungeons::Scene::Failed)
    }),
    ("failed-elsewhere", |app| {
        dungeons::scene(app, dungeons::Scene::Elsewhere)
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
    ("dungeon-run", |app| {
        dungeons::scene(app, dungeons::Scene::Run)
    }),
    ("dungeon-preview", |app| {
        dungeons::scene(app, dungeons::Scene::Preview)
    }),
    ("dungeon-previewing", |app| {
        dungeons::scene(app, dungeons::Scene::Previewing)
    }),
    ("dungeon-agents", |app| {
        dungeons::scene(app, dungeons::Scene::Agents)
    }),
    ("dungeon-agent-menu", |app| {
        dungeons::scene(app, dungeons::Scene::AgentMenu)
    }),
    ("dungeon-opencode", |app| {
        dungeons::scene(app, dungeons::Scene::OpenCode)
    }),
    ("dungeon-ssh", |app| {
        dungeons::scene(app, dungeons::Scene::Ssh)
    }),
    ("dungeon-ssh-elsewhere", |app| {
        dungeons::scene(app, dungeons::Scene::SshElsewhere)
    }),
    ("dungeon-key-remove", |app| {
        dungeons::scene(app, dungeons::Scene::KeyRemove)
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
    ("dungeon-stopped-folders", |app| {
        dungeons::scene(app, dungeons::Scene::StoppedFolders)
    }),
    ("dungeon-wrong", |app| {
        dungeons::scene(app, dungeons::Scene::Wrong)
    }),
    ("dungeon-limits", |app| {
        dungeons::scene(app, dungeons::Scene::Limits)
    }),
    ("dungeon-unmeasured", |app| {
        dungeons::scene(app, dungeons::Scene::Unmeasured)
    }),
    ("create", |app| on(app, Screen::Create)),
    ("create-more", |app| create::scene(app, create::Scene::More)),
    ("create-first", |app| {
        fake::show(app, Fake::new().lists(Ok("[]")));
        app.open(Screen::Create);
    }),
    ("create-copy", |app| create::scene(app, create::Scene::Copy)),
    ("create-wrong", |app| {
        create::scene(app, create::Scene::Wrong)
    }),
    ("create-question", |app| {
        create::scene(app, create::Scene::Question)
    }),
    ("creating", |app| create::scene(app, create::Scene::Working)),
    ("create-stopped", |app| {
        create::scene(app, create::Scene::Stopped)
    }),
    ("created", |app| create::scene(app, create::Scene::Done)),
    ("updates", |app| on(app, Screen::Updates)),
    ("updates-none", |app| {
        updates::scene(app, updates::Scene::Nothing)
    }),
    ("updates-errors", |app| {
        updates::scene(app, updates::Scene::Errors)
    }),
    ("updates-menu", |app| {
        updates::scene(app, updates::Scene::Menu)
    }),
    ("updates-question", |app| {
        updates::scene(app, updates::Scene::Question)
    }),
    ("updates-working", |app| {
        updates::scene(app, updates::Scene::Working)
    }),
    ("updates-restart", |app| {
        updates::scene(app, updates::Scene::OldApp)
    }),
    ("settings", |app| {
        settings::scene(app, settings::Scene::Every)
    }),
    ("settings-dungeon", |app| {
        settings::scene(app, settings::Scene::Dungeon)
    }),
    ("settings-gone", |app| {
        settings::scene(app, settings::Scene::Gone)
    }),
    ("settings-refused", |app| {
        settings::scene(app, settings::Scene::Refused)
    }),
    ("settings-restart", |app| {
        settings::scene(app, settings::Scene::Restart)
    }),
    ("settings-broken", |app| {
        settings::scene(app, settings::Scene::Broken)
    }),
    ("settings-folder", |app| {
        settings::scene(app, settings::Scene::Folder)
    }),
    ("settings-forms", |app| {
        settings::scene(app, settings::Scene::Forms)
    }),
    ("settings-old", |app| {
        settings::scene(app, settings::Scene::TooOld)
    }),
    ("computers", |app| on(app, Screen::Computers)),
    ("computers-several", computers::several),
    ("no-computer", |app| {
        fake::show(app, Fake::new());
        app.cli = None;
        let prefs = rune::prefs::Prefs::memory();
        app.computers = crate::computers::Computers::new(prefs, None, false);
    }),
];

#[cfg(feature = "tooling")]
fn on(app: &mut App, screen: Screen) {
    fake::show(app, Fake::new());
    app.open(screen);
}
