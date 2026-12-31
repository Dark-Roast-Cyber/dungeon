//! Drawing. Colors are the terminal's own palette and never the only signal. No yellow:
//! it fades on white.
//! Ratatui drops control characters from text, so names cannot move the cursor.

use crate::app::App;
use crate::dungeon::Dungeon;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout};
use ratatui::style::{Color, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, Paragraph, Wrap};

pub fn draw(frame: &mut Frame, app: &mut App) {
    let (title, details) = details(app);
    let keys = keys(app);
    let rows = rows(app);
    // Room for the whole text, as a long error ends with its reason.
    let width = frame.area().width.max(1) as usize;
    let text: usize = details.iter().map(|l| l.width() / width + 1).sum();
    let about = text.max(3) as u16 + 1;
    // The list gets what it needs, or what is left; it scrolls.
    let (needed, below) = (rows.len() as u16 + 2, about + keys.len() as u16);
    let left = frame.area().height.saturating_sub(below).max(4);
    let [list, info, under] = Layout::vertical([
        Constraint::Length(if rows.is_empty() { 0 } else { needed.min(left) }),
        Constraint::Length(about),
        Constraint::Min(0),
    ])
    .areas(frame.area());

    let rows = List::new(rows)
        .block(titled("Dungeons"))
        .highlight_symbol("> ")
        .highlight_style(Style::new().reversed());
    frame.render_stateful_widget(rows, list, &mut app.list);
    let details = Paragraph::new(details).wrap(Wrap { trim: true });
    frame.render_widget(details.block(titled(&title)), info);
    frame.render_widget(Paragraph::new(keys), under);
}

fn titled(title: &str) -> Block<'static> {
    Block::new()
        .borders(Borders::TOP)
        .title(format!(" {title} ").bold())
}

/// The same words as `dungeon list`, with a line for each folder.
fn rows(app: &App) -> Vec<Line<'static>> {
    let width = app.dungeons.iter().map(|d| d.name.len()).max().unwrap_or(0);
    let row = |(dungeon, folder): crate::app::Row| {
        let Some(folder) = folder else {
            let (state, color) = state(dungeon);
            let waiting = match dungeon.restart_needed {
                Some(true) => ", changes waiting",
                _ => "",
            };
            return Line::from(vec![
                Span::raw(format!("{:width$}  ", dungeon.name)),
                state.to_string().fg(color),
                waiting.bold(),
            ]);
        };
        let path = app.tilde(&folder.path);
        let named = folder.path.file_name().is_some_and(|f| *f == *folder.name);
        let alias = if named {
            String::new()
        } else {
            format!(" as {}", folder.name)
        };
        // The access comes first: a narrow window cuts off the end.
        Line::from(format!("  {:<10}  {path}{alias}", folder.access()))
    };
    app.rows().into_iter().map(row).collect()
}

fn state(dungeon: &Dungeon) -> (&str, Color) {
    match dungeon.state.as_deref() {
        Some("running") => ("running", Color::Green),
        Some(other) => (other, Color::Reset),
        None => ("not usable", Color::Red),
    }
}

/// About the selected dungeon, or the question to answer.
fn details(app: &App) -> (String, Vec<Line<'static>>) {
    if let Some(action) = &app.confirm {
        let text = "Agents and shells in it end. Logins, sessions and files are kept.";
        // From the command: a refresh may have moved the selection.
        let title = format!("Stop dungeon {}?", action.args[1]);
        return (title, vec![text.into()]);
    }
    let selected = app.selected().map(|(dungeon, _)| dungeon);
    if let Some(error) = &app.error {
        let lines = error.lines().map(|line| line.to_string().red().into());
        return ("Cannot read your dungeons".into(), lines.collect());
    }
    let Some(dungeon) = selected else {
        let (title, text) = if !app.dungeons.is_empty() {
            ("None selected", "Select a dungeon or folder.")
        } else if app.ready {
            (
                "No dungeons yet",
                "A dungeon is a container for your coding agents. They see only the folders you share.",
            )
        } else {
            ("One moment", "Looking for your dungeons.")
        };
        return (title.into(), vec![text.into()]);
    };
    let mut lines: Vec<Line> = Vec::new();
    if let Some(error) = &dungeon.error {
        lines.extend(error.lines().map(|line| line.to_string().red().into()));
    }
    if dungeon.restart_needed == Some(true) {
        lines.push("Some changes are waiting for a restart.".bold().into());
    }
    if dungeon.state.is_some() {
        lines.push(match dungeon.agents.as_slice() {
            [] => "Agents: none yet".into(),
            some => format!("Agents: {}", some.join(", ")).into(),
        });
        if dungeon.folders.is_empty() {
            lines.push("It shares none of your folders.".into());
        }
    }
    (dungeon.name.clone(), lines)
}

fn keys(app: &App) -> Vec<Line<'static>> {
    let line = |key: &str, label: &str| {
        Line::from(vec![format!("{key:<7}").bold(), label.to_string().into()])
    };
    if app.confirm.is_some() {
        return vec![line("y", "stop it"), line("other", "cancel")];
    }
    let actions = app.actions().into_iter();
    let mut keys: Vec<Line> = actions
        .map(|a| line(&a.key.to_string(), &a.label))
        .collect();
    if !app.dungeons.is_empty() {
        keys.push(line("\u{2191} \u{2193}", "select"));
    }
    keys.push(line("q", "quit"));
    keys
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{LIST, app};
    use ratatui::crossterm::event::{KeyCode, KeyEvent};
    use ratatui::{Terminal, backend::TestBackend};

    fn screen(app: &mut App, width: u16, height: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| draw(frame, app)).unwrap();
        terminal.backend().to_string()
    }

    fn assert_shows(text: &str, expected: &[&str]) {
        for expected in expected {
            assert!(text.contains(expected), "{expected}\n{text}");
        }
    }

    #[test]
    fn shows_states_folders_and_the_keys_that_apply() {
        let mut app = app("/home/me/src/docs", LIST);
        let expected = [
            "default  running, changes waiting",
            "  read/write  ~/src/app",
            "  safe copy   ~/src/app as trial",
            ">   read-only   ~/src/docs",
            "scratch  not started yet",
            "broken   not usable",
            "Some changes are waiting for a restart.",
            "Agents: opencode, codex",
            "Enter  open your agent in ~/src/docs",
            "restart to apply changes",
        ];
        assert_shows(&screen(&mut app, 80, 24), &expected);
        app.key(KeyEvent::from(KeyCode::Char('s')));
        let text = screen(&mut app, 80, 24);
        assert_shows(&text, &["Stop dungeon default?", "y      stop it"]);
        assert!(!text.contains("delete"), "{text}");
    }

    #[test]
    fn errors_are_shown_without_control_characters() {
        let mut app = app("/home/me", LIST);
        app.list.select(Some(5));
        let text = screen(&mut app, 80, 24);
        assert_shows(&text, &["EOF while parsing"]);
        assert!(!text.contains('\u{1b}'), "{text}");
        app.update(Err("config.toml has a mistake".into()));
        assert_shows(&screen(&mut app, 80, 24), &["config.toml has a mistake"]);
        let long = "advice\nline 3\n  |\n3 | agnet = 1\n  | ^^^^^\nunknown setting";
        app.update(Err(long.into()));
        assert_shows(&screen(&mut app, 80, 24), &["agnet", "unknown setting"]);
    }

    #[test]
    fn empty_narrow_and_tiny_terminals_draw() {
        let text = screen(&mut app("/home/me/new", "[]"), 40, 20);
        assert_shows(&text, &["No dungeons yet", "create a dungeon", "q "]);
        for size in [(1, 1), (5, 3), (20, 4)] {
            let mut app = app("/home/me/src/app", LIST);
            screen(&mut app, size.0, size.1);
            app.key(KeyEvent::from(KeyCode::Char('s')));
            screen(&mut app, size.0, size.1);
        }
    }
}
