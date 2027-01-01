//! Pieces the screens share. Use these before building anything new, so that screens stay
//! alike. Wording follows "Messages" in CONTRIBUTING.md.

use std::rc::Rc;

use rune::{Color, El, ScrollSpec, Span, TextEdit, Tx, col, el, rich, row, text};
use rune_kit::{
    Button, ButtonVariant, Callout, ControlSize, CopyButton, Dialog, Kit, ScrollBar, Spinner,
    Switch, TextInput,
};

use crate::app::App;
use crate::dungeon::Dungeon;
use crate::look::{EDGE, GAP, HAIR, INSET, NEAR, READABLE, ROW, TIGHT};

/// Longest name or path that is shown.
const MAX_LINE: usize = 300;

// Text from Dungeon, which can repeat names and output that are not to be trusted.

/// `value` on one line, without characters that hide or reorder text.
pub fn line(value: &str) -> String {
    let shown: String = clean(value).replace('\n', " ");
    match shown.char_indices().nth(MAX_LINE) {
        Some((end, _)) => format!("{}…", &shown[..end]),
        None => shown,
    }
}

/// [`line`] for text that may have several.
pub fn clean(value: &str) -> String {
    let value = value.replace("\r\n", "\n").replace('\t', "    ");
    let clean = |c| match c {
        '\n' => c,
        c if c.is_control() || misleads(c) => '?',
        c => c,
    };
    value.chars().map(clean).collect()
}

/// Characters without a shape, and those that change the order of the text around them.
pub fn misleads(c: char) -> bool {
    matches!(u32::from(c),
        0xAD | 0x34F | 0x61C | 0x115F..=0x1160 | 0x17B4..=0x17B5 | 0x180B..=0x180F
        | 0x200B..=0x200F | 0x2028..=0x202E | 0x2060..=0x206F | 0x3164 | 0xFEFF | 0xFFA0
        | 0xFFF0..=0xFFFB | 0xE0000..=0xE0FFF)
}

/// With a capital first letter, unless it starts with the name of a setting.
pub fn sentence(text: &str) -> String {
    let first = text.split_whitespace().next();
    if first.is_some_and(|word| word.contains('_')) {
        return text.into();
    }
    let mut letters = text.chars();
    let first = letters.next().into_iter().flat_map(char::to_uppercase);
    first.chain(letters).collect()
}

// Pages

/// A scrolling page of `parts` in one column. `key` keeps its scroll position.
pub fn page(k: &Kit, key: &str, parts: impl IntoIterator<Item = El>) -> El {
    let column = col().w_full().max_w(READABLE).gap(EDGE).children(parts);
    col()
        .key(key.to_owned())
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(col().w_full().items_center().padding(EDGE).child(column))
        .scroll_bar(k)
}

/// Rows in one rounded card, below a title unless that is empty.
pub fn section(k: &Kit, title: &str, rows: impl IntoIterator<Item = El>) -> El {
    let card = self::rows(k, rows)
        .radius(k.radius.lg)
        .fill(k.c.layer_01)
        .border(1.0, k.c.border_weak);
    let mut section = col().w_full().gap(NEAR);
    if !title.is_empty() {
        let title = text(title.to_owned()).role("heading").font(k.ty.ui_medium);
        section = section.child(title.color(k.c.text_base));
    }
    section.child(card)
}

/// Rows with a line between them, for a card.
pub fn rows(k: &Kit, rows: impl IntoIterator<Item = El>) -> El {
    let mut all = col().w_full();
    for (at, row) in rows.into_iter().enumerate() {
        if at > 0 {
            let line = el().w_full().h(1.0).fill(k.c.border_weak).a11y_hidden();
            all = all.child(line.key(format!("line-{at}")));
        }
        // A row with a key of its own is a new one when another was there.
        let row = col().w_full().child(row);
        all = all.child(row.key(format!("row-{at}")));
    }
    all
}

/// A row of a [`section`]: what it is, a line about it, and a control or `el()`.
pub fn item(k: &Kit, label: &str, about: &str, control: El) -> El {
    let mut words = col().grow(1.0).min_w(0.0).gap(HAIR);
    let label = text(line(label)).font(k.ty.ui_medium).color(k.c.text_base);
    words = words.child(label.truncate());
    if !about.is_empty() {
        words = words.child(note(k, about));
    }
    row()
        .w_full()
        .min_h(k.text_size(ROW))
        .px(INSET)
        .py(NEAR)
        .gap(GAP)
        .center_y()
        .child(words)
        .child(control)
}

/// Words in a page.
pub fn prose(k: &Kit, words: impl Into<String>) -> El {
    text(words.into())
        .font(k.ty.ui)
        .color(k.c.text_muted)
        .wrap()
        .w_full()
}

/// A row of a [`section`] with parts below each other.
pub fn block(parts: impl IntoIterator<Item = El>) -> El {
    let block = col().w_full().px(INSET).py(INSET).gap(NEAR);
    block.children(parts)
}

/// Smaller words about what is above or beside them.
pub fn note(k: &Kit, words: impl Into<String>) -> El {
    let words = text(words.into()).font(note_font(k));
    words.color(k.c.text_faint).wrap()
}

fn note_font(k: &Kit) -> rune::TextStyle {
    rune::TextStyle {
        line_height: k.ty.small.size * 1.4,
        ..k.ty.small
    }
}

/// A [`note`] with `code` in backticks, as Dungeon's explanations have it.
pub fn words(k: &Kit, words: &str) -> El {
    let (mut shown, mut code) = (String::new(), Vec::new());
    for (at, part) in words.split('`').enumerate() {
        let start = shown.len();
        shown.push_str(part);
        if at % 2 == 1 {
            code.push(Span::new(start, shown.len()).mono().color(k.c.text_muted));
        }
    }
    rich(shown, code).font(note_font(k)).color(k.c.text_faint)
}

/// A page with nothing to show: what this is, and what to do.
pub fn empty(k: &Kit, title: &str, about: &str, actions: impl IntoIterator<Item = El>) -> El {
    let title = text(title.to_owned())
        .role("heading")
        .font(k.ty.body_medium);
    let about = text(about.to_owned()).font(k.ty.ui).color(k.c.text_muted);
    let content = col()
        .w_full()
        .max_w(440.0)
        .gap(GAP)
        .items_center()
        .child(title.color(k.c.text_base))
        .child(about.align(rune::Align::Center).wrap().max_w_full())
        .children(actions);
    let page = col().w_full().grow(1.0).min_h(0.0).padding(EDGE).center();
    page.child(content)
}

pub fn loading(k: &Kit, words: &str) -> El {
    let spinner = Spinner::new().size(18.0).color(k.c.icon_muted).build(k);
    let page = col().w_full().grow(1.0).gap(NEAR).center().role("status");
    page.child(spinner).child(note(k, words))
}

// Controls

#[derive(Clone, Copy, PartialEq)]
pub enum Look {
    /// The one thing most people want here.
    Main,
    Plain,
    /// Deletes something or stops work.
    Danger,
}

/// Add `.disabled(..)`, `.on_press(..)`, `.build(k)` and `.key(..)`.
pub fn button(label: impl Into<String>, look: Look) -> Button {
    Button::new(label).variant(match look {
        Look::Main => ButtonVariant::Contrast,
        Look::Plain => ButtonVariant::Neutral,
        Look::Danger => ButtonVariant::Danger,
    })
}

/// A quiet [`button`] for what few people need.
pub fn quiet(k: &Kit, label: &str, off: bool, press: impl Fn(&mut App, &mut Tx) + 'static) -> El {
    let button = Button::new(label).variant(ButtonVariant::GhostMuted);
    let button = button.control_size(ControlSize::Small).disabled(off);
    // Its box shows only under the pointer: line its words up with what is above.
    button.on_press(press).build(k).mr(-NEAR)
}

/// A switch for an [`item`], whose label it repeats for screen readers. `off`: not usable now.
pub fn toggle(
    k: &Kit,
    key: &str,
    label: &str,
    on: bool,
    off: bool,
    flip: impl Fn(&mut App) + 'static,
) -> El {
    let switch = Switch::new(on).key(key).label(label).hide_label();
    switch.disabled(off).on_toggle(flip).build(k)
}

/// A field that grows: put it in a `row().w(look::FIELD)`. `label` is for screen readers.
pub fn field(
    k: &Kit,
    key: &str,
    label: &str,
    hint: &str,
    typed: &TextEdit,
    access: impl Fn(&mut App) -> &mut TextEdit + 'static,
) -> El {
    let input = TextInput::new(typed).label(label).placeholder(hint);
    let input = input.width(None).on_edit(access).build(k);
    col().grow(1.0).min_w(0.0).child(input.key(key.to_owned()))
}

/// A folder on the chosen computer: typed, or from the system's dialog if it is this one.
/// Read it with `App::typed_folder`.
pub fn folder_field(
    app: &App,
    k: &Kit,
    key: &str,
    typed: &TextEdit,
    access: impl Fn(&mut App) -> &mut TextEdit + Clone + 'static,
) -> El {
    let field = field(k, key, "Folder", "~/src/app", typed, access.clone());
    let mut line = row().w_full().gap(NEAR).center_y().child(field);
    if !app.is_remote() {
        let choose = button("Choose…", Look::Plain)
            .on_press(move |app: &mut App, tx: &mut Tx| app.choose_folder(access.clone(), tx));
        line = line.child(choose.build(k).key(format!("{key}-choose")));
    }
    line
}

/// A value to copy: a name, a command or a whole script. It is copied exactly as it is, and
/// not shown if it hides something: what is pasted must be what was seen.
pub fn copyable(k: &Kit, key: &str, what: &str, value: &str) -> El {
    let value = value.trim_end();
    let hides = |c: char| misleads(c) || (c.is_control() && !matches!(c, '\n' | '\t'));
    if value.chars().any(hides) {
        let about = "It has hidden characters, so it cannot be copied here.";
        return banner(k, &format!("Something is odd about {what}"), about, []);
    }
    let copy = CopyButton::new(value)
        .label(format!("Copy {what}"))
        .help(format!("Copy {what}"));
    let shown = text(value.to_owned()).font(k.ty.mono).color(k.c.text_base);
    let mut shown = col()
        .grow(1.0)
        .min_w(0.0)
        .child(shown.wrap_anywhere().selectable(true).w_full());
    if value.lines().count() > 6 {
        shown = col()
            .key(format!("{key}-text"))
            .grow(1.0)
            .min_w(0.0)
            .h(k.text_size(120.0))
            .scroll(ScrollSpec::default())
            .child(shown.grow(0.0))
            .scroll_bar(k);
    }
    row()
        .w_full()
        .gap(NEAR)
        .pl(INSET)
        .pr(TIGHT)
        .py(TIGHT)
        .radius(k.radius.md)
        .fill(k.c.bg_deep)
        .border(1.0, k.c.border_weak)
        .child(shown.py(TIGHT))
        .child(copy.build(k).key(key.to_owned()))
}

/// Longest text that [`output`] shows, in lines.
const MAX_OUTPUT: usize = 2000;

/// What a command printed, in a box that scrolls. `colors` has one for lines that stand out.
pub fn output(k: &Kit, key: &str, value: &str, color: impl Fn(&str) -> Option<Color>) -> El {
    let value = clean(value.trim_end());
    let mut shown = String::new();
    let mut spans = Vec::new();
    let mut lines = value.lines();
    for line in lines.by_ref().take(MAX_OUTPUT) {
        let start = shown.len();
        shown.extend(line.chars().take(MAX_LINE));
        if let Some(color) = color(line) {
            spans.push(Span::new(start, shown.len()).color(color));
        }
        shown.push('\n');
    }
    let more = lines.count();
    if more > 0 {
        shown.push_str(&format!("… and {more} more lines"));
    }
    let size = shown.lines().count() as f32 * k.ty.mono.size * 1.6 + 2.0 * NEAR;
    let words = text(shown.trim_end().to_owned()).spans(spans);
    printed(k, key, words, size.clamp(k.text_size(48.0), 320.0), false)
}

/// The box of [`output`]. `follows`: it stays at the end when lines are added.
pub fn printed(k: &Kit, key: &str, words: El, height: f32, follows: bool) -> El {
    let words = words.font(k.ty.mono).color(k.c.text_muted);
    col()
        .key(key.to_owned())
        .w_full()
        .h(height)
        .radius(k.radius.md)
        .fill(k.c.bg_deep)
        .border(1.0, k.c.border_weak)
        .scroll(ScrollSpec {
            stick_bottom: follows,
        })
        .child(words.wrap_anywhere().selectable(true).px(INSET).py(NEAR))
        .scroll_bar(k)
}

/// Something went wrong: what, why and what to do about it.
pub fn banner(k: &Kit, title: &str, about: &str, actions: impl IntoIterator<Item = El>) -> El {
    let callout = Callout::danger().title(title).description(clean(about));
    let callout = callout.wrap_anywhere().role("alert");
    actions.into_iter().fold(callout, Callout::action).build(k)
}

/// Whether it runs, as a dot. Put [`Dungeon::status`] beside it: color alone says nothing.
pub fn dot(k: &Kit, dungeon: &Dungeon) -> El {
    let color = match dungeon.state.as_deref() {
        Some("running") => k.c.success.icon,
        Some(_) => k.c.icon_faint,
        None => k.c.danger.icon,
    };
    let dot = el().size(8.0, 8.0).radius(4.0).fill(color).a11y_hidden();
    el().size(16.0, 16.0).center().child(dot)
}

// Questions

type Action = Rc<dyn Fn(&mut App, &mut Tx)>;

/// A question of this app, for what Dungeon does not ask about itself.
#[derive(Clone)]
pub struct Confirm {
    pub title: String,
    /// What changes, what is kept and what stops.
    pub about: String,
    /// The button that agrees, a verb: "Stop".
    pub action: String,
    pub refuse: &'static str,
    pub run: Action,
}

pub fn confirm(k: &Kit, confirm: &Confirm, layer: &mut Vec<El>) {
    let run = Rc::clone(&confirm.run);
    let question = Ask {
        title: &confirm.title,
        about: &confirm.about,
        action: &confirm.action,
        refuse: confirm.refuse,
        danger: true,
    };
    question.build(
        k,
        layer,
        move |app, tx| {
            app.confirm = None;
            run(app, tx);
        },
        |app, _| app.confirm = None,
    );
}

/// The dialog of every question. Escape and the first button, which has the focus, refuse.
pub struct Ask<'a> {
    pub title: &'a str,
    pub about: &'a str,
    pub action: &'a str,
    pub refuse: &'a str,
    pub danger: bool,
}

impl Ask<'_> {
    pub fn build(
        self,
        k: &Kit,
        layer: &mut Vec<El>,
        agree: impl Fn(&mut App, &mut Tx) + 'static,
        refuse: fn(&mut App, &mut Tx),
    ) {
        let look = if self.danger {
            Look::Danger
        } else {
            Look::Main
        };
        let agree = button(self.action, look).on_press(agree).build(k);
        let cancel = button(self.refuse, Look::Plain).on_press(refuse).build(k);
        let buttons = row().w_full().justify_end().gap(NEAR);
        let buttons = buttons
            .child(cancel.key("question-refuse").autofocus())
            .child(agree.key("question-agree"));
        Dialog::alert("question", line(self.title))
            .open(true)
            // Dungeon breaks its lines for a terminal of 80 columns.
            .width(580.0)
            .fit()
            .body_padded(true)
            .body_scrollable(true)
            .child(prose(k, clean(self.about)).selectable(true))
            .footer(buttons)
            .on_close_tx(refuse)
            .build(k, layer);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_and_reordering_characters_are_not_shown() {
        assert_eq!(line("a\u{1b}[31m\u{202e}b\u{200b}c\nd"), "a?[31m?b?c d");
        assert_eq!(clean("a\r\nb\tc\u{9b}"), "a\nb    c?");
        assert_eq!(line("naïve 日本語 مرحبا"), "naïve 日本語 مرحبا");
        assert_eq!(line(&"x".repeat(1000)).chars().count(), MAX_LINE + 1);
        assert_eq!(sentence("élan"), "Élan");
        assert_eq!(sentence("pids_limit is 1"), "pids_limit is 1");
    }
}
