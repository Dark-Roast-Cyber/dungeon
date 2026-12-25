//! Interface state: what is selected and what can be done with it. No terminal
//! or process access, so it is testable.

use crate::dungeon::{Dungeon, Project};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::widgets::ListState;
use std::path::PathBuf;

/// A key and the `dungeon` command it runs. The screen lists exactly these.
#[derive(Debug, Clone, PartialEq)]
pub struct Action {
    pub key: KeyCode,
    pub label: String,
    pub args: Vec<String>,
    /// The host directory to run in, when not the current one.
    pub dir: Option<PathBuf>,
    /// Its output is the point, so wait before drawing over it.
    pub pause: bool,
    /// Title and text to confirm first. Sharing and deleting ask for themselves.
    pub question: Option<(String, &'static str)>,
}

impl Action {
    fn pause(self) -> Self {
        Self {
            pause: true,
            ..self
        }
    }

    fn ask(self, title: String, text: &'static str) -> Self {
        Self {
            question: Some((title, text)),
            ..self
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum Request {
    Quit,
    Run(Action),
}

/// A dungeon, or one of its projects.
pub type Row<'a> = (&'a Dungeon, Option<&'a Project>);

#[derive(Default)]
pub struct App {
    pub dungeons: Vec<Dungeon>,
    pub list: ListState,
    /// Set by the first good list.
    pub ready: bool,
    /// Why the last refresh failed; the previous list stays on screen.
    pub error: Option<String>,
    pub confirm: Option<Action>,
    /// What plain `dungeon` would use: its dungeon and the current directory.
    pub default: String,
    pub cwd: PathBuf,
    pub home: PathBuf,
}

impl App {
    /// Each dungeon, then its projects. A copy gets no row: Dungeon cannot open
    /// one by its host directory.
    pub fn rows(&self) -> Vec<Row<'_>> {
        let mut rows = Vec::new();
        for dungeon in &self.dungeons {
            rows.push((dungeon, None));
            let projects = dungeon.config.iter().flat_map(|c| &c.projects);
            let shared = projects.filter(|p| p.mode != "copy");
            rows.extend(shared.map(|p| (dungeon, Some(p))));
        }
        rows
    }

    pub fn selected(&self) -> Option<Row<'_>> {
        self.rows().get(self.list.selected()?).copied()
    }

    /// Take a refreshed list and keep the same row selected, or its dungeon. The
    /// first time, prefer the current directory's project, then the default dungeon.
    pub fn update(&mut self, result: Result<Vec<Dungeon>, String>) {
        let dungeons = match result {
            Ok(dungeons) => dungeons,
            Err(e) => return self.error = Some(e),
        };
        let project = |row: Row| row.1.map(|p| p.name.clone());
        let kept = self
            .selected()
            .map(|row| (row.0.name.clone(), project(row)));
        self.dungeons = dungeons;
        self.error = None;
        self.ready = true;
        let score = |row: Row| match &kept {
            Some((name, kept)) => (row.0.name == *name, project(row) == *kept),
            None => (self.here(row.1), row.0.name == self.default),
        };
        let rows = self.rows();
        // Reversed because the last of equal rows wins.
        let best = (0..rows.len()).rev().max_by_key(|&i| score(rows[i]));
        self.list.select(best);
    }

    /// Whether the current directory is in one of these projects.
    fn here<'a>(&self, projects: impl IntoIterator<Item = &'a Project>) -> bool {
        let mut projects = projects.into_iter();
        projects.any(|p| self.cwd.starts_with(&p.path))
    }

    /// What the selected row offers now.
    pub fn actions(&self) -> Vec<Action> {
        let (dungeon, project) = self.selected().unzip();
        let project = project.flatten();
        let config = dungeon.and_then(|d| d.config.as_ref());
        let state = dungeon.and_then(|d| d.state.as_deref());
        // After an error every command would only repeat it.
        if !self.ready || dungeon.is_some() && (config.is_none() || state.is_none()) {
            return vec![];
        }
        let target = dungeon.map_or(vec![], |d| vec!["-d".to_string(), d.name.clone()]);
        let action = |key, label: &str, command: &[&str]| Action {
            key,
            label: label.into(),
            args: (target.iter().cloned())
                .chain(command.iter().map(|a| a.to_string()))
                .collect(),
            dir: project.map(|p| p.path.clone()),
            pause: false,
            question: None,
        };
        let key = KeyCode::Char;
        let place = project.map_or(String::new(), |p| format!(" in {}", p.name));
        let mut actions = Vec::new();
        if dungeon.is_none() {
            let create = "Create a dungeon and open your agent";
            actions.push(action(KeyCode::Enter, create, &[]));
        } else {
            let connect = "Connect an editor or SSH client";
            actions.extend([
                action(KeyCode::Enter, &format!("Open your agent{place}"), &[]),
                action(key('s'), &format!("Open a shell{place}"), &["shell"]),
                action(key('c'), connect, &["connect"]).pause(),
            ]);
        }
        // Dungeon refuses the home directory and those above it.
        if !self.home.starts_with(&self.cwd) && !self.here(config.iter().flat_map(|c| &c.projects))
        {
            let cwd = match self.cwd.strip_prefix(&self.home) {
                Ok(below) => PathBuf::from("~").join(below),
                Err(_) => self.cwd.clone(),
            };
            let label = format!("Share {} and open it (asks first)", cwd.display());
            actions.push(Action {
                dir: None,
                ..action(key('a'), &label, &["."])
            });
        }
        let Some(dungeon) = dungeon else {
            return actions;
        };
        if dungeon.needs_recreate {
            let label = "Apply configuration changes (recreate)";
            actions.push(action(key('r'), label, &["recreate"]).ask(
                format!("Recreate {}?", dungeon.name),
                "Its agents and shells end. The home, logins and harnesses are kept; other guest changes are lost.",
            ));
        }
        actions.push(match state {
            Some("absent" | "stopped") => action(key('u'), "Start", &["up"]),
            _ => action(key('d'), "Stop", &["down"]).ask(
                format!("Stop {}?", dungeon.name),
                "Its agents and shells end. The home, logins and files are kept.",
            ),
        });
        actions.push(action(key('i'), "Full status and login help", &["status"]).pause());
        actions.push(action(key('x'), "Delete (asks first)", &["destroy"]));
        actions
    }

    pub fn key(&mut self, key: KeyEvent) -> Option<Request> {
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return (key.code == KeyCode::Char('c')).then_some(Request::Quit);
        }
        if let Some(action) = self.confirm.take() {
            return (key.code == KeyCode::Char('y')).then_some(Request::Run(action));
        }
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => return Some(Request::Quit),
            // Drawing keeps the selection inside the list.
            KeyCode::Down | KeyCode::Char('j') => self.list.select_next(),
            KeyCode::Up | KeyCode::Char('k') => self.list.select_previous(),
            code => {
                let action = self.actions().into_iter().find(|a| a.key == code)?;
                if action.question.is_none() {
                    return Some(Request::Run(action));
                }
                self.confirm = Some(action);
            }
        }
        None
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub const LIST: &str = r#"[
      {"name":"default","state":"running","needs_recreate":true,"config":{"schema":3,"engine":"podman",
        "ssh_port":42022,"harnesses":["opencode","codex"],"git_guard":true,"pids_limit":4096,"projects":[
        {"path":"/home/me/src/app","name":"app","mode":"live"},
        {"path":"/home/me/src/app","name":"trial","mode":"copy"},
        {"path":"/home/me/src/docs","name":"docs","mode":"readonly"}]}},
      {"name":"scratch","state":"absent","needs_recreate":false,"config":{"schema":3,"engine":"docker",
        "ssh_port":42023,"projects":[],"opencode_import":[]}},
      {"name":"broken","config":null,"state":null,"needs_recreate":false,"error":"EOF while parsing\u001b[2J"}
    ]"#;

    pub fn app(cwd: &str, list: &str) -> App {
        let mut app = App {
            default: "scratch".into(),
            cwd: cwd.into(),
            home: "/home/me".into(),
            ..App::default()
        };
        app.update(Ok(serde_json::from_str(list).unwrap()));
        app
    }

    /// The command and directory a key runs, or None.
    fn press(app: &mut App, code: KeyCode) -> Option<(String, Option<PathBuf>)> {
        match app.key(KeyEvent::from(code))? {
            Request::Run(action) => Some((action.args.join(" "), action.dir)),
            Request::Quit => Some(("quit".into(), None)),
        }
    }

    fn ran(command: &str, dir: Option<&str>) -> Option<(String, Option<PathBuf>)> {
        Some((command.into(), dir.map(PathBuf::from)))
    }

    #[test]
    fn a_project_row_runs_dungeon_in_that_project() {
        let mut app = app("/home/me", LIST);
        app.list.select_first();
        assert_eq!(press(&mut app, KeyCode::Enter), ran("-d default", None));
        press(&mut app, KeyCode::Down);
        let dir = Some("/home/me/src/app");
        assert_eq!(press(&mut app, KeyCode::Enter), ran("-d default", dir));
        assert_eq!(
            press(&mut app, KeyCode::Char('s')),
            ran("-d default shell", dir)
        );
        // The copy has no row: the next one is docs.
        press(&mut app, KeyCode::Down);
        assert_eq!(app.selected().unwrap().1.unwrap().name, "docs");
    }

    #[test]
    fn the_current_directory_selects_its_project_or_is_offered_for_sharing() {
        let inside = app("/home/me/src/docs/guide", LIST);
        assert_eq!(inside.selected().unwrap().1.unwrap().name, "docs");
        let offers = |app: &App| app.actions().iter().any(|a| a.key == KeyCode::Char('a'));
        assert!(!offers(&inside));
        assert!(!offers(&app("/home/me", LIST)) && !offers(&app("/", LIST)));

        // A new directory starts at the default dungeon, and is shared as itself
        // even from another project's row.
        let mut new = app("/home/me/src/new", LIST);
        assert_eq!(new.selected().unwrap().0.name, "scratch");
        press(&mut new, KeyCode::Up);
        assert_eq!(
            press(&mut new, KeyCode::Char('a')),
            ran("-d default .", None)
        );
    }

    #[test]
    fn stopping_and_recreating_ask_first_and_anything_but_y_cancels() {
        let mut app = app("/home/me", LIST);
        app.list.select_first();
        assert_eq!(press(&mut app, KeyCode::Char('d')), None);
        assert!(app.confirm.is_some());
        assert_eq!(press(&mut app, KeyCode::Enter), None);
        assert!(app.confirm.is_none());
        press(&mut app, KeyCode::Char('r'));
        assert_eq!(
            press(&mut app, KeyCode::Char('y')),
            ran("-d default recreate", None)
        );
    }

    #[test]
    fn only_what_applies_is_offered_and_nothing_is_pre_approved() {
        let mut app = app("/home/me/src/new", LIST);
        app.list.select_first();
        assert_eq!(press(&mut app, KeyCode::Char('u')), None);
        app.list.select(Some(3));
        assert_eq!(app.selected().unwrap().0.name, "scratch");
        for key in ['d', 'r'] {
            assert_eq!(press(&mut app, KeyCode::Char(key)), None);
            assert!(app.confirm.is_none());
        }
        assert_eq!(
            press(&mut app, KeyCode::Char('u')),
            ran("-d scratch up", None)
        );
        assert_eq!(
            press(&mut app, KeyCode::Char('x')),
            ran("-d scratch destroy", None)
        );
        for row in 0..5 {
            app.list.select(Some(row));
            let actions = app.actions();
            assert_eq!(actions.is_empty(), row == 4, "row {row}");
            assert!(actions.iter().flat_map(|a| &a.args).all(|a| a != "--yes"));
        }
        assert_eq!(press(&mut app, KeyCode::Esc), ran("quit", None));
    }

    #[test]
    fn without_dungeons_one_can_be_created_but_only_after_a_good_list() {
        let mut new = App::default();
        assert_eq!(press(&mut new, KeyCode::Enter), None);
        new.update(Err("no dungeon".into()));
        assert_eq!(press(&mut new, KeyCode::Enter), None);
        let mut new = app("/home/me/src/new", "[]");
        assert_eq!(press(&mut new, KeyCode::Enter), ran("", None));
        assert_eq!(press(&mut new, KeyCode::Char('a')), ran(".", None));
        assert_eq!(press(&mut new, KeyCode::Char('x')), None);
    }

    #[test]
    fn refresh_keeps_the_selection_and_a_failure_keeps_the_list() {
        let mut app = app("/home/me", LIST);
        app.list.select(Some(3));
        let mut fewer: Vec<Dungeon> = serde_json::from_str(LIST).unwrap();
        fewer.remove(0);
        app.update(Ok(fewer));
        assert_eq!(app.selected().unwrap().0.name, "scratch");
        app.update(Err("engine command timed out".into()));
        assert_eq!(app.dungeons.len(), 2);
        app.list.select(Some(1));
        app.update(Ok(vec![]));
        assert!(app.selected().is_none());
    }
}
