//! Interface state and keys. No terminal or process access, so it is testable.

use crate::dungeon::Dungeon;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// A key and the `dungeon` command it runs on the selected dungeon.
#[derive(Debug, PartialEq)]
pub struct Action {
    pub key: KeyCode,
    pub label: &'static str,
    args: &'static [&'static str],
    /// A session takes over the terminal; coming back from it needs no pause.
    session: bool,
    /// Asked first, whatever the list says: it may be out of date. `destroy`
    /// asks for itself.
    warning: Option<&'static str>,
}

const fn action(key: KeyCode, label: &'static str, args: &'static [&'static str]) -> Action {
    Action {
        key,
        label,
        args,
        session: false,
        warning: None,
    }
}

pub const ACTIONS: &[Action] = &[
    Action {
        session: true,
        ..action(KeyCode::Enter, "open", &[])
    },
    Action {
        session: true,
        ..action(KeyCode::Char('s'), "shell", &["shell"])
    },
    action(KeyCode::Char('i'), "status", &["status"]),
    action(KeyCode::Char('c'), "connect", &["connect"]),
    action(KeyCode::Char('u'), "up", &["up"]),
    Action {
        warning: Some("Stop"),
        ..action(KeyCode::Char('d'), "down", &["down"])
    },
    Action {
        warning: Some("Recreate"),
        ..action(KeyCode::Char('r'), "recreate", &["recreate"])
    },
    action(KeyCode::Char('x'), "destroy", &["destroy"]),
];

/// What the main loop should do after a key.
#[derive(Debug, PartialEq)]
pub enum Request {
    Quit,
    Refresh,
    Run { args: Vec<String>, session: bool },
}

#[derive(Default)]
pub struct App {
    pub dungeons: Vec<Dungeon>,
    pub selected: usize,
    /// Why the last refresh failed; the previous list stays on screen.
    pub error: Option<String>,
    pub loading: bool,
    pub confirm: Option<&'static Action>,
}

impl App {
    pub fn current(&self) -> Option<&Dungeon> {
        self.dungeons.get(self.selected)
    }

    /// Take a refreshed list, keeping the same dungeon selected.
    pub fn update(&mut self, result: Result<Vec<Dungeon>, String>) {
        self.loading = false;
        match result {
            Ok(dungeons) => {
                let name = self.current().map(|d| d.name.clone());
                self.selected = dungeons
                    .iter()
                    .position(|d| Some(&d.name) == name.as_ref())
                    .unwrap_or(self.selected.min(dungeons.len().saturating_sub(1)));
                self.dungeons = dungeons;
                self.error = None;
            }
            Err(e) => self.error = Some(e),
        }
        // The dungeon a question was about may have changed or gone.
        self.confirm = None;
    }

    pub fn key(&mut self, key: KeyEvent) -> Option<Request> {
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return (key.code == KeyCode::Char('c')).then_some(Request::Quit);
        }
        if let Some(action) = self.confirm.take() {
            return (key.code == KeyCode::Char('y')).then(|| self.request(action));
        }
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => Some(Request::Quit),
            KeyCode::Char('g') => Some(Request::Refresh),
            KeyCode::Down | KeyCode::Char('j') => {
                self.selected = (self.selected + 1).min(self.dungeons.len().saturating_sub(1));
                None
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.selected = self.selected.saturating_sub(1);
                None
            }
            code => {
                let action = ACTIONS.iter().find(|a| a.key == code)?;
                match self.current() {
                    // Without a dungeon only `open` applies: it creates the default one.
                    None if !action.args.is_empty() || self.loading || self.error.is_some() => None,
                    Some(_) if action.warning.is_some() => {
                        self.confirm = Some(action);
                        None
                    }
                    _ => Some(self.request(action)),
                }
            }
        }
    }

    pub fn question(&self) -> Option<String> {
        let verb = self.confirm?.warning?;
        let name = &self.current()?.name;
        Some(format!("{verb} {name}? Anything running in it ends. y/n"))
    }

    fn request(&self, action: &Action) -> Request {
        let mut args = Vec::new();
        if let Some(dungeon) = self.current() {
            args.extend(["-d".to_string(), dungeon.name.clone()]);
        }
        args.extend(action.args.iter().map(|a| a.to_string()));
        Request::Run {
            args,
            session: action.session,
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub const LIST: &str = r#"[
      {"name":"default","state":"running","needs_recreate":true,"config":{"schema":3,"engine":"podman",
        "ssh_port":42022,"harnesses":["opencode","codex"],"git_guard":true,"pids_limit":4096,"projects":[
        {"path":"/home/me/src/app","name":"app","mode":"live"},
        {"path":"/home/me/src/docs","name":"docs","mode":"readonly"}]}},
      {"name":"scratch","state":"absent","needs_recreate":false,"config":{"schema":3,"engine":"docker",
        "ssh_port":42023,"projects":[],"opencode_import":[]}},
      {"name":"broken","error":"EOF while parsing\u001b[2J"}
    ]"#;

    pub fn app() -> App {
        let mut app = App::default();
        app.update(Ok(serde_json::from_str(LIST).unwrap()));
        app
    }

    fn press(app: &mut App, code: KeyCode) -> Option<Request> {
        app.key(KeyEvent::from(code))
    }

    fn run(args: &[&str], session: bool) -> Option<Request> {
        Some(Request::Run {
            args: args.iter().map(|a| a.to_string()).collect(),
            session,
        })
    }

    #[test]
    fn keys_run_dungeon_commands_on_the_selected_dungeon() {
        let mut app = app();
        assert_eq!(
            press(&mut app, KeyCode::Enter),
            run(&["-d", "default"], true)
        );
        press(&mut app, KeyCode::Down);
        assert_eq!(
            press(&mut app, KeyCode::Char('u')),
            run(&["-d", "scratch", "up"], false)
        );
        for _ in 0..9 {
            press(&mut app, KeyCode::Down);
        }
        assert_eq!(app.current().unwrap().name, "broken");
        assert_eq!(press(&mut app, KeyCode::Char('z')), None);
        assert_eq!(press(&mut app, KeyCode::Esc), Some(Request::Quit));
    }

    #[test]
    fn stopping_a_guest_asks_first_and_anything_but_y_cancels() {
        let mut app = app();
        assert_eq!(press(&mut app, KeyCode::Char('d')), None);
        assert!(app.question().unwrap().starts_with("Stop default?"));
        assert_eq!(press(&mut app, KeyCode::Enter), None);
        assert!(app.question().is_none());
        press(&mut app, KeyCode::Char('r'));
        assert_eq!(
            press(&mut app, KeyCode::Char('y')),
            run(&["-d", "default", "recreate"], false)
        );
    }

    #[test]
    fn destroy_is_never_pre_approved() {
        let mut app = app();
        assert_eq!(
            press(&mut app, KeyCode::Char('x')),
            run(&["-d", "default", "destroy"], false)
        );
        let args = ACTIONS.iter().flat_map(|a| a.args);
        assert!(args.into_iter().all(|a| *a != "--yes"));
    }

    #[test]
    fn without_dungeons_only_open_works_and_only_after_a_good_list() {
        let mut app = App {
            loading: true,
            ..App::default()
        };
        assert_eq!(press(&mut app, KeyCode::Enter), None);
        app.update(Err("no dungeon".into()));
        assert_eq!(press(&mut app, KeyCode::Enter), None);
        app.update(Ok(vec![]));
        assert_eq!(press(&mut app, KeyCode::Char('x')), None);
        assert_eq!(press(&mut app, KeyCode::Enter), run(&[], true));
    }

    #[test]
    fn refresh_keeps_the_selection_and_a_failure_keeps_the_list() {
        let mut app = app();
        press(&mut app, KeyCode::Down);
        let mut fewer: Vec<Dungeon> = serde_json::from_str(LIST).unwrap();
        fewer.remove(0);
        app.update(Ok(fewer));
        assert_eq!(app.current().unwrap().name, "scratch");
        app.update(Err("engine command timed out".into()));
        assert_eq!(app.dungeons.len(), 2);
        app.update(Ok(vec![]));
        assert!(app.current().is_none());
    }
}
