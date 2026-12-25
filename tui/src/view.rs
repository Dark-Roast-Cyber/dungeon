//! Drawing. Colors are the terminal's own palette and never the only signal.
//! Ratatui drops control characters from text, so names cannot move the cursor.

use crate::app::{Action, App};
use crate::dungeon::Dungeon;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, List, Paragraph, Wrap};

pub fn draw(frame: &mut Frame, app: &mut App) {
    let actions = app.actions();
    let under = Constraint::Length(match actions.len() {
        0 => 0,
        some => some as u16 + 2,
    });
    let area = frame.area();
    let [list, info, keys] = if area.width < 70 {
        let rows = app.rows().len().clamp(1, 6) as u16 + 2;
        Layout::vertical([Constraint::Length(rows), Constraint::Min(3), under]).areas(area)
    } else {
        let halves = [Constraint::Percentage(35), Constraint::Min(3)];
        let [left, right] = Layout::horizontal(halves).areas(area);
        let [info, keys] = Layout::vertical([Constraint::Min(3), under]).areas(right);
        [left, info, keys]
    };
    draw_list(frame, app, list);
    let title = app.selected().map_or("Dungeon", |(d, _)| &d.name);
    let text = Paragraph::new(info_lines(app)).wrap(Wrap { trim: false });
    frame.render_widget(text.block(titled(title)), info);
    frame.render_widget(
        List::new(actions.iter().map(hint)).block(titled("Keys")),
        keys,
    );
    if let Some((title, text)) = app.confirm.as_ref().and_then(|a| a.question.as_ref()) {
        let popup = area.centered(Constraint::Length(56), Constraint::Length(5));
        let block = titled(title).title_bottom(" y: yes   any other key: no ");
        let text = Paragraph::new(*text).wrap(Wrap { trim: true });
        frame.render_widget(Clear, popup);
        frame.render_widget(text.block(block.yellow()), popup);
    }
}

fn titled(title: &str) -> Block<'static> {
    Block::bordered().title(format!(" {title} "))
}

fn hint(action: &Action) -> Line<'_> {
    let key = format!("{:<7}", action.key.to_string()).bold();
    Line::from(vec![key, action.label.as_str().into()])
}

fn draw_list(frame: &mut Frame, app: &mut App, area: Rect) {
    let width = app.dungeons.iter().map(|d| d.name.len()).max();
    let width = width.unwrap_or(0);
    let rows = app.rows().into_iter().map(|(dungeon, project)| {
        if let Some(project) = project {
            return Line::from(format!(" \u{2514} {}", project.name));
        }
        let (state, color) = state(dungeon);
        let changed = if dungeon.needs_recreate {
            " (changed)"
        } else {
            ""
        };
        Line::from(vec![
            Span::raw(format!("{:width$}  ", dungeon.name)),
            Span::from(state.to_string()).fg(color),
            changed.yellow(),
        ])
    });
    let list = List::new(rows)
        .block(titled("Dungeons").title_bottom(" \u{2191}\u{2193} select   q quit "))
        .highlight_symbol("> ")
        .highlight_style(Style::new().reversed());
    frame.render_stateful_widget(list, area, &mut app.list);
}

fn state(dungeon: &Dungeon) -> (&str, Color) {
    match dungeon.state.as_deref() {
        Some("running") => ("running", Color::Green),
        Some("absent") => ("not created", Color::Reset),
        Some(other) => (other, Color::Reset),
        None => ("error", Color::Red),
    }
}

fn info_lines(app: &App) -> Vec<Line<'_>> {
    let mut lines = Vec::new();
    let selected = app.selected().map(|(dungeon, _)| dungeon);
    let errors = [&app.error, &selected.and_then(|d| d.error.clone())];
    for text in errors.into_iter().flatten().flat_map(|e| e.lines()) {
        lines.push(Line::from(text.to_string()).red());
    }
    let Some(dungeon) = selected else {
        lines.push(match (app.ready, &app.error) {
            (true, _) => "No dungeons yet. A dungeon is a container your coding agent runs in; of your files, it sees only what you share.".into(),
            (false, None) => "Looking for dungeons...".into(),
            (false, Some(_)) => Line::default(),
        });
        return lines;
    };
    let Some(config) = &dungeon.config else {
        return lines;
    };
    let mut field = |name: &str, value: String| {
        lines.push(Line::from(vec![format!("{name:<11}").dim(), value.into()]));
    };
    field("State", state(dungeon).0.into());
    let harnesses = match config.harnesses.as_slice() {
        [] => "none yet".into(),
        some => some.join(", "),
    };
    field("Harnesses", harnesses);
    field("Engine", config.engine.clone());
    if let Some(image) = &config.image {
        field("Image", image.clone());
    }
    field("SSH", format!("127.0.0.1:{}", config.ssh_port));
    if config.git_guard {
        field("Git guard", "on".into());
    }
    if let Some(limit) = config.pids_limit {
        field("Processes", format!("at most {limit}"));
    }
    if config.projects.is_empty() {
        field("Projects", "none shared".into());
        return lines;
    }
    lines.extend([
        Line::default(),
        "Projects shared with the guest".dim().into(),
    ]);
    for p in &config.projects {
        lines.push(format!("{} ({}) {}", p.name, p.mode, p.path.display()).into());
    }
    lines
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
    fn shows_state_shared_paths_hardening_and_the_keys_that_apply() {
        let mut app = app("/home/me/src/app", LIST);
        let expected = [
            "default  running (changed)",
            ">  \u{2514} app",
            "scratch  not created",
            "app (live) /home/me/src/app",
            "trial (copy) /home/me/src/app",
            "docs (readonly) /home/me/src/docs",
            "Git guard  on",
            "at most 4096",
            "Enter  Open your agent in app",
            "Apply configuration changes",
            "Stop",
        ];
        assert_shows(&screen(&mut app, 100, 24), &expected);
        app.key(KeyEvent::from(KeyCode::Char('d')));
        assert_shows(&screen(&mut app, 100, 24), &["Stop default?", "y: yes"]);
    }

    #[test]
    fn errors_are_shown_without_control_characters() {
        let mut app = app("/home/me", LIST);
        app.list.select_last();
        let text = screen(&mut app, 100, 20);
        assert_shows(&text, &["EOF while parsing"]);
        assert!(!text.contains('\u{1b}'), "{text}");
    }

    #[test]
    fn narrow_empty_and_tiny_terminals_draw() {
        let text = screen(&mut app("/home/me/src/app", LIST), 50, 30);
        assert_shows(&text, &["q quit", "app (live)", "Delete"]);
        let text = screen(&mut app("/home/me/new", "[]"), 90, 12);
        assert_shows(
            &text,
            &["No dungeons yet", "Create a dungeon", "Share ~/new"],
        );
        for size in [(1, 1), (5, 3), (20, 4)] {
            let mut app = app("/home/me/src/app", LIST);
            app.key(KeyEvent::from(KeyCode::Char('d')));
            screen(&mut app, size.0, size.1);
        }
    }
}
