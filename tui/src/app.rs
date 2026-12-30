//! Interface state: what is selected and what can be done with it. No terminal
//! or process access, so it is testable.

use crate::dungeon::{Dungeon, Folder};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::widgets::ListState;
use std::path::{Path, PathBuf};

/// A key and the `dungeon` command it runs. The screen lists exactly these.
#[derive(Debug, Clone, PartialEq)]
pub struct Action {
    pub key: KeyCode,
    pub label: String,
    pub args: Vec<String>,
    /// The folder to run in, when not the current one.
    pub dir: Option<PathBuf>,
    /// Ask here first, because the command itself does not.
    pub ask: bool,
}

#[derive(Debug, PartialEq)]
pub enum Request {
    Quit,
    Run(Action),
}

/// A dungeon, or one of its folders.
pub type Row<'a> = (&'a Dungeon, Option<&'a Folder>);

#[derive(Default)]
pub struct App {
    pub dungeons: Vec<Dungeon>,
    pub list: ListState,
    /// Whether the list is current: set by a good one, until a command runs.
    pub ready: bool,
    /// Why the last refresh failed; the previous list stays on screen.
    pub error: Option<String>,
    pub confirm: Option<Action>,
    pub cwd: PathBuf,
    pub home: PathBuf,
}

impl App {
    /// Each dungeon, then its folders.
    pub fn rows(&self) -> Vec<Row<'_>> {
        let mut rows = Vec::new();
        for dungeon in &self.dungeons {
            rows.push((dungeon, None));
            rows.extend(dungeon.folders.iter().map(|f| (dungeon, Some(f))));
        }
        rows
    }

    pub fn selected(&self) -> Option<Row<'_>> {
        self.rows().get(self.list.selected()?).copied()
    }

    /// Take a refreshed list and keep the same row selected, or its dungeon. The
    /// first time, prefer the folder this program was started in.
    pub fn update(&mut self, result: Result<Vec<Dungeon>, String>) {
        let dungeons = match result {
            Ok(dungeons) => dungeons,
            Err(e) => return self.error = Some(e),
        };
        let folder = |row: Row| row.1.map(|f| f.name.clone());
        let kept = self.selected().map(|row| (row.0.name.clone(), folder(row)));
        self.dungeons = dungeons;
        self.error = None;
        self.ready = true;
        let score = |row: Row| match &kept {
            Some((name, kept)) => (row.0.name == *name, folder(row) == *kept),
            None => (row.1.is_some_and(|f| self.cwd.starts_with(&f.path)), false),
        };
        let rows = self.rows();
        // A key must not act on another dungeon than the one that was selected.
        if let Some((name, _)) = &kept
            && !rows.iter().any(|row| row.0.name == *name)
        {
            return self.list.select(None);
        }
        // Reversed because the last of equal rows wins.
        let best = (0..rows.len()).rev().max_by_key(|&i| score(rows[i]));
        self.list.select(best);
    }

    /// A path with `~` for the home, as Dungeon shows it.
    pub fn tilde(&self, path: &Path) -> String {
        match path.strip_prefix(&self.home) {
            Ok(below) if below.as_os_str().is_empty() => "~".into(),
            Ok(below) => format!("~/{}", below.display()),
            Err(_) => path.display().to_string(),
        }
    }

    /// What the selected row offers now.
    pub fn actions(&self) -> Vec<Action> {
        let action = |key, label: String, args: &[&str]| Action {
            key,
            label,
            args: args.iter().map(|a| a.to_string()).collect(),
            dir: None,
            ask: false,
        };
        if !self.ready {
            return vec![];
        }
        if self.dungeons.is_empty() {
            let create = "create a dungeon and open your agent".to_string();
            return vec![action(KeyCode::Enter, create, &[])];
        }
        let Some((dungeon, folder)) = self.selected() else {
            return vec![];
        };
        // Without a state, every command would only repeat the error.
        let Some(state) = dungeon.state.as_deref() else {
            return vec![];
        };
        let name = dungeon.name.as_str();
        let key = KeyCode::Char;
        // A folder can be shared and copied; `--safe` means its copy.
        let safe = ["-d", name, "--safe"];
        let open = match folder {
            Some(folder) => Action {
                dir: Some(folder.path.clone()),
                ..action(
                    KeyCode::Enter,
                    if folder.is_copy() {
                        format!(
                            "open your agent in the safe copy of {}",
                            self.tilde(&folder.path)
                        )
                    } else {
                        format!("open your agent in {}", self.tilde(&folder.path))
                    },
                    &safe[..if folder.is_copy() { 3 } else { 2 }],
                )
            },
            None => action(KeyCode::Enter, "open your agent".into(), &["-d", name]),
        };
        let mut actions = vec![open];
        let mut real = dungeon.folders.iter().filter(|f| !f.is_copy());
        // Dungeon refuses to share the home and what is above it.
        if !self.home.starts_with(&self.cwd) && !real.any(|f| self.cwd.starts_with(&f.path)) {
            let label = format!("share {}", self.tilde(&self.cwd));
            actions.push(action(key('a'), label, &["-d", name, "share", "."]));
        }
        let waiting = dungeon.restart_needed == Some(true);
        if waiting {
            let label = "restart to apply changes".into();
            actions.push(action(key('r'), label, &["-d", name, "reload"]));
        }
        if state == "running" {
            actions.push(Action {
                ask: true,
                ..action(key('s'), "stop".into(), &["-d", name, "stop"])
            });
        } else if !waiting {
            // With changes waiting, Dungeon only starts it through `reload`.
            actions.push(action(key('s'), "start".into(), &["-d", name, "start"]));
        }
        actions.push(action(key('d'), "delete".into(), &["-d", name, "destroy"]));
        actions
    }

    pub fn key(&mut self, key: KeyEvent) -> Option<Request> {
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return (key.code == KeyCode::Char('c')).then_some(Request::Quit);
        }
        if let Some(action) = self.confirm.take() {
            return (key.code == KeyCode::Char('y')).then_some(Request::Run(action));
        }
        let at = self.list.selected();
        let last = self.rows().len().checked_sub(1);
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => return Some(Request::Quit),
            KeyCode::Down | KeyCode::Char('j') => {
                self.list
                    .select(last.map(|last| at.map_or(0, |i| last.min(i + 1))));
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.list
                    .select(last.map(|last| at.map_or(last, |i| i.saturating_sub(1))));
            }
            code => {
                let action = self.actions().into_iter().find(|a| a.key == code)?;
                if !action.ask {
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
      {"name":"default","engine":"podman","state":"running","restart_needed":true,"folders":[
        {"path":"/home/me/src/app","name":"app","mode":"live"},
        {"path":"/home/me/src/app","name":"trial","mode":"copy"},
        {"path":"/home/me/src/docs","name":"docs","mode":"readonly"}],
        "agents":["opencode","codex"],"ssh_port":42022,"error":null},
      {"name":"scratch","engine":"docker","state":"not started yet","restart_needed":false,
        "folders":[],"agents":[],"ssh_port":42023,"error":null},
      {"name":"broken","engine":null,"state":null,"restart_needed":null,"folders":[],"agents":[],
        "ssh_port":null,"error":"EOF while parsing\u001b[2J"}
    ]"#;

    pub fn app(cwd: &str, list: &str) -> App {
        let mut app = App {
            cwd: cwd.into(),
            home: "/home/me".into(),
            ..App::default()
        };
        app.update(Ok(serde_json::from_str(list).unwrap()));
        app
    }

    /// The command a key runs, with the folder it runs in.
    fn press(app: &mut App, code: KeyCode) -> Option<String> {
        match app.key(KeyEvent::from(code))? {
            Request::Run(Action { args, dir, .. }) => Some(match dir {
                Some(dir) => format!("{} in {}", args.join(" "), dir.display()),
                None => args.join(" "),
            }),
            Request::Quit => Some("quit".into()),
        }
    }

    fn keys(app: &App) -> String {
        let shown = app.actions().into_iter().map(|a| match a.key {
            KeyCode::Char(c) => c,
            _ => '+',
        });
        shown.collect()
    }

    #[test]
    fn a_folder_opens_there_and_a_safe_copy_as_a_copy() {
        let mut app = app("/home/me", LIST);
        for expected in [
            "-d default",
            "-d default in /home/me/src/app",
            "-d default --safe in /home/me/src/app",
            "-d default in /home/me/src/docs",
            "-d scratch",
        ] {
            assert_eq!(press(&mut app, KeyCode::Enter).unwrap(), expected);
            press(&mut app, KeyCode::Down);
        }
        // The last row stays selected.
        press(&mut app, KeyCode::Down);
        assert_eq!(app.selected().unwrap().0.name, "broken");
        press(&mut app, KeyCode::Up);
        assert_eq!(app.selected().unwrap().0.name, "scratch");
    }

    #[test]
    fn the_current_folder_is_selected_or_offered_for_sharing() {
        let inside = app("/home/me/src/docs/guide", LIST);
        assert_eq!(inside.selected().unwrap().1.unwrap().name, "docs");
        assert_eq!(keys(&inside), "+rsd");
        // Never the home or what is above it.
        assert_eq!(keys(&app("/home/me", LIST)), "+rsd");
        assert_eq!(keys(&app("/", LIST)), "+rsd");
        let mut new = app("/home/me/src/new", LIST);
        press(&mut new, KeyCode::Down);
        let share = press(&mut new, KeyCode::Char('a'));
        assert_eq!(share.unwrap(), "-d default share .");
    }

    #[test]
    fn stopping_asks_here_and_anything_but_y_cancels() {
        let mut app = app("/home/me", LIST);
        for (answer, runs) in [
            (KeyCode::Enter, None),
            (KeyCode::Char('q'), None),
            (KeyCode::Char('y'), Some("-d default stop".to_string())),
        ] {
            assert_eq!(press(&mut app, KeyCode::Char('s')), None);
            assert!(app.confirm.is_some());
            assert_eq!(press(&mut app, answer), runs);
            assert!(app.confirm.is_none());
        }
    }

    #[test]
    fn only_what_applies_is_offered_and_nothing_is_approved_for_the_user() {
        let mut app = app("/home/me/src/new", LIST);
        for row in 0..6 {
            app.list.select(Some(row));
            let expected = ["+arsd", "+asd", ""][row.saturating_sub(3)];
            assert_eq!(keys(&app), expected, "row {row}");
            let args = app.actions().into_iter().flat_map(|a| a.args);
            assert!(!args.into_iter().any(|a| a == "--yes" || a == "-y"));
        }
        app.list.select(Some(4));
        let start = press(&mut app, KeyCode::Char('s'));
        assert_eq!(start.unwrap(), "-d scratch start");
        let delete = press(&mut app, KeyCode::Char('d'));
        assert_eq!(delete.unwrap(), "-d scratch destroy");
        // Dungeon would refuse to start this one.
        app.dungeons[1].restart_needed = Some(true);
        assert_eq!(keys(&app), "+ard");
        assert_eq!(press(&mut app, KeyCode::Esc).unwrap(), "quit");
    }

    #[test]
    fn without_dungeons_one_can_be_created_but_only_after_a_good_list() {
        let mut new = App::default();
        assert_eq!(press(&mut new, KeyCode::Enter), None);
        new.update(Err("no dungeon".into()));
        assert_eq!(press(&mut new, KeyCode::Enter), None);
        assert_eq!(keys(&app("/home/me/src/new", "[]")), "+");
        let created = press(&mut app("/home/me/src/new", "[]"), KeyCode::Enter);
        assert_eq!(created.unwrap(), "");
    }

    #[test]
    fn refresh_keeps_the_selection_and_a_failure_keeps_the_list() {
        let mut app = app("/home/me", LIST);
        app.list.select(Some(4));
        let mut fewer: Vec<Dungeon> = serde_json::from_str(LIST).unwrap();
        fewer.remove(0);
        app.update(Ok(fewer));
        assert_eq!(app.selected().unwrap().0.name, "scratch");
        app.update(Err("config.toml has a mistake".into()));
        assert_eq!(app.dungeons.len(), 2);
        // Deleted elsewhere: nothing is selected, so no key acts on another one.
        let mut other = app.dungeons.clone();
        other.remove(0);
        app.update(Ok(other));
        assert!(app.selected().is_none() && keys(&app).is_empty());
        press(&mut app, KeyCode::Down);
        assert_eq!(app.selected().unwrap().0.name, "broken");
        app.update(Ok(vec![]));
        assert!(app.selected().is_none() && keys(&app) == "+");
    }

    #[test]
    fn after_a_command_no_key_acts_on_the_old_list() {
        let mut app = app("/home/me", LIST);
        app.ready = false;
        assert_eq!(press(&mut app, KeyCode::Char('r')), None);
        app.update(Ok(serde_json::from_str(LIST).unwrap()));
        assert_eq!(
            press(&mut app, KeyCode::Char('r')).unwrap(),
            "-d default reload"
        );
    }
}
