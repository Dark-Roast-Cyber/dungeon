//! Drawing. Colors are the terminal's own palette and never the only signal.
//! Ratatui drops control characters from text, so names cannot move the cursor.

use crate::app::{ACTIONS, App};
use crate::dungeon::Dungeon;
use ratatui::Frame;
use ratatui::crossterm::event::KeyCode;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, List, ListState, Paragraph, Wrap};

pub fn draw(frame: &mut Frame, app: &App) {
    let footer = footer(app);
    // One line, or room to wrap when it does not fit.
    let fits = footer.width() <= frame.area().width as usize;
    let rows = Layout::vertical([
        Constraint::Min(3),
        Constraint::Length(if fits { 1 } else { 3 }),
    ])
    .split(frame.area());
    let (direction, list) = if frame.area().width < 70 {
        let height = app.dungeons.len().clamp(1, 6) as u16 + 2;
        (Direction::Vertical, Constraint::Length(height))
    } else {
        (Direction::Horizontal, Constraint::Percentage(35))
    };
    let body = Layout::new(direction, [list, Constraint::Min(3)]).split(rows[0]);
    draw_list(frame, app, body[0]);
    let detail = Paragraph::new(detail(app)).wrap(Wrap { trim: false });
    let title = app
        .current()
        .map_or(String::new(), |d| format!(" {} ", d.name));
    frame.render_widget(detail.block(Block::bordered().title(title)), body[1]);
    frame.render_widget(Paragraph::new(footer).wrap(Wrap { trim: true }), rows[1]);
}

fn draw_list(frame: &mut Frame, app: &App, area: Rect) {
    let title = if app.loading {
        " dungeons (refreshing) "
    } else {
        " dungeons "
    };
    let width = app.dungeons.iter().map(|d| d.name.len()).max().unwrap_or(0);
    let items = app.dungeons.iter().map(|d| {
        let (text, color) = state(d);
        let mark = if d.needs_recreate { " *" } else { "" };
        Line::from(vec![
            Span::raw(format!("{:width$}  ", d.name)),
            Span::from(text.to_string()).fg(color),
            mark.yellow(),
        ])
    });
    let list = List::new(items)
        .block(Block::bordered().title(title))
        .highlight_symbol("> ");
    let mut state = ListState::default().with_selected(Some(app.selected));
    frame.render_stateful_widget(list, area, &mut state);
}

fn state(dungeon: &Dungeon) -> (&str, Color) {
    match dungeon.state.as_deref() {
        Some("running") => ("running", Color::Green),
        Some("absent") => ("not created", Color::Reset),
        Some(other) => (other, Color::Reset),
        None => ("error", Color::Red),
    }
}

fn detail(app: &App) -> Vec<Line<'_>> {
    let mut lines = Vec::new();
    if let Some(error) = &app.error {
        lines.extend([Line::from(error.as_str()).red(), Line::default()]);
    }
    let Some(dungeon) = app.current() else {
        if app.error.is_none() && !app.loading {
            lines.push("No dungeons yet.".into());
            lines.push("Press Enter to create one and open a harness, like `dungeon`.".into());
        }
        return lines;
    };
    let field =
        |name: &str, value: String| Line::from(vec![format!("{name:<11}").dim(), value.into()]);
    if let Some(error) = &dungeon.error {
        lines.push(Line::from(error.as_str()).red());
    }
    lines.push(field("State", state(dungeon).0.into()));
    if dungeon.needs_recreate {
        lines.push(
            "* Configuration changed: r applies it, home is kept"
                .yellow()
                .into(),
        );
    }
    let Some(config) = &dungeon.config else {
        return lines;
    };
    lines.push(field("Engine", config.engine.clone()));
    let image = config.image.as_deref().unwrap_or("built in");
    lines.push(field("Image", image.into()));
    lines.push(field("SSH", format!("127.0.0.1:{}", config.ssh_port)));
    let harnesses = match config.harnesses.as_slice() {
        [] => "none yet".into(),
        some => some.join(", "),
    };
    lines.push(field("Harnesses", harnesses));
    if config.git_guard {
        lines.push(field("Git guard", "on".into()));
    }
    if let Some(limit) = config.pids_limit {
        lines.push(field("Processes", format!("at most {limit}")));
    }
    lines.push(Line::default());
    if config.projects.is_empty() {
        lines.push(field("Projects", "none shared".into()));
    } else {
        lines.push(Line::from("Projects shared with the guest").dim());
    }
    for p in &config.projects {
        lines.push(format!("{} ({}) {}", p.name, p.mode, p.path).into());
    }
    lines
}

fn footer(app: &App) -> Line<'static> {
    if let Some(question) = app.question() {
        return question.yellow().bold().into();
    }
    let mut spans = Vec::new();
    let mut hint = |key: String, label: &str| {
        // Joined by a no-break space so wrapping keeps a key with its label.
        spans.push(key.bold());
        spans.push(format!("\u{a0}{label}  ").into());
    };
    for action in ACTIONS {
        if app.current().is_none() && action.key != KeyCode::Enter {
            continue;
        }
        hint(action.key.to_string(), action.label);
    }
    hint("g".into(), "refresh");
    hint("q".into(), "quit");
    Line::from(spans)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::app;
    use ratatui::{Terminal, backend::TestBackend};

    fn screen(app: &App, width: u16, height: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| draw(frame, app)).unwrap();
        terminal.backend().to_string()
    }

    #[test]
    fn shows_state_shared_paths_and_hardening() {
        let text = screen(&app(), 100, 20);
        for expected in [
            "> default  running *",
            "not created",
            "app (live) /home/me/src/app",
            "docs (readonly) /home/me/src/docs",
            "Git guard  on",
            "at most 4096",
            "r applies it",
            "destroy",
        ] {
            assert!(text.contains(expected), "{expected}\n{text}");
        }
    }

    #[test]
    fn errors_are_shown_without_control_characters() {
        let mut app = app();
        app.selected = 2;
        let text = screen(&app, 100, 20);
        assert!(text.contains("EOF while parsing"), "{text}");
        assert!(!text.contains('\u{1b}'), "{text}");
    }

    #[test]
    fn narrow_empty_and_tiny_terminals_draw() {
        let text = screen(&app(), 50, 24);
        assert!(
            text.contains("quit") && text.contains("app (live)"),
            "{text}"
        );
        assert!(screen(&App::default(), 80, 10).contains("No dungeons yet"));
        for size in [(1, 1), (5, 3), (20, 4)] {
            screen(&app(), size.0, size.1);
        }
    }
}
