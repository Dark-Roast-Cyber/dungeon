//! Pieces the screens share. Use these before building anything new, so that screens stay
//! alike. Wording follows "Messages" in CONTRIBUTING.md.

use std::rc::Rc;

use rune::{El, ScrollSpec, Span, TextEdit, Tx, col, el, rich, row, text};
use rune_kit::{
    Button, ButtonVariant, Callout, CopyButton, Dialog, IconButton, IconButtonVariant, Kit, Loader,
    ScrollBar, Switch, TextInput, glyphs,
};

use crate::app::App;
use crate::cli::Printed;
use crate::dungeon::Dungeon;
use crate::icons;
use crate::look::{EDGE, GAP, HAIR, INSET, NEAR, READABLE, ROW, TIGHT};

/// The width of a label beside its value.
const VALUE_LABEL: f32 = 112.0;
/// Lines of a [`copyable`] that show before it scrolls.
const LINES: usize = 6;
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
    let mut parts = value.split('\u{1b}');
    let mut value = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        match sequence(part) {
            0 => value.push_str(&format!("?{part}")),
            end => value.push_str(&part[end..]),
        }
    }
    let value = value.replace("\r\n", "\n").replace('\t', "    ");
    let clean = |c| match c {
        '\n' => c,
        c if c.is_control() || misleads(c) => '?',
        c => c,
    };
    value.chars().map(clean).collect()
}

/// The length of the color or cursor sequence of a terminal that `text` starts with, after its
/// escape character. Without an end it is none: nothing else may go missing with it.
fn sequence(text: &str) -> usize {
    let parameters = text.strip_prefix('[').unwrap_or_default();
    let end = parameters.find(|c| !matches!(c, ' '..='?'));
    let end = end.filter(|end| matches!(parameters.as_bytes()[*end], b'@'..=b'~'));
    end.map_or(0, |end| end + 2)
}

/// Characters without a shape, and those that change the order of the text around them.
pub fn misleads(c: char) -> bool {
    matches!(u32::from(c),
        0xAD | 0x34F | 0x61C | 0x115F..=0x1160 | 0x17B4..=0x17B5 | 0x180B..=0x180F
        | 0x200B..=0x200F | 0x2028..=0x202E | 0x2060..=0x206F | 0x3164 | 0xFEFF | 0xFFA0
        | 0xFFF0..=0xFFFB | 0xE0000..=0xE0FFF)
}

/// "1 line", "1200 lines".
pub fn count(number: usize, what: &str) -> String {
    match number {
        1 => format!("1 {what}"),
        _ => format!("{number} {what}s"),
    }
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

/// What the `help` of a setting says besides its `title`, which it starts with where the settings
/// file needs that.
pub fn caption(title: &str, help: &str) -> String {
    let rest = help.strip_prefix(title);
    let rest = rest.and_then(|rest| rest.strip_prefix([':', '.']));
    sentence(rest.unwrap_or(help).trim())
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
        .child(col().w_full().padding(EDGE).child(column))
        .scroll_bar(k)
}

/// Rows below a title, unless that is empty.
pub fn section(k: &Kit, title: &str, rows: impl IntoIterator<Item = El>) -> El {
    section_with(k, title, el(), rows)
}

/// A [`section`] with a `control` for all its rows beside the title.
pub fn section_with(k: &Kit, title: &str, control: El, rows: impl IntoIterator<Item = El>) -> El {
    let mut section = col().w_full().gap(NEAR);
    if !title.is_empty() {
        let title = text(title.to_owned()).role("heading").font(k.ty.ui_medium);
        let title = title.color(k.c.text_base).truncate();
        let title = row().grow(1.0).min_w(0.0).child(title);
        let head = row()
            .w_full()
            .gap(GAP)
            .center_y()
            .child(title)
            .child(control);
        section = section.child(head);
    }
    section.child(self::rows(k, true, rows))
}

/// The rows of a page that is a single [`section`]: its title says what they are.
pub fn list(k: &Kit, rows: impl IntoIterator<Item = El>) -> El {
    // Like the page's other edges, its top is close to the first row's words.
    self::rows(k, false, rows).mt(-NEAR)
}

/// Rows with a line above each; above the first only if it is `apart` from a title.
fn rows(k: &Kit, apart: bool, rows: impl IntoIterator<Item = El>) -> El {
    let mut all = col().w_full();
    for (at, row) in rows.into_iter().enumerate() {
        let line = el().w_full().h(1.0).fill(k.c.border_weak).a11y_hidden();
        if at > 0 || apart {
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
        .py(NEAR)
        .gap(GAP)
        .center_y()
        .child(words)
        .child(control)
}

/// The width of a label in a [`form_row`], and the least its control needs beside it.
const LABEL: f32 = 128.0;
const CONTROL: f32 = 360.0;

/// A row of a form in a [`section`]: a label with a line about it, and `parts` beside them, or
/// below where the window is narrow.
pub fn form_row(k: &Kit, label: &str, about: &str, parts: impl IntoIterator<Item = El>) -> El {
    let mut words = col().w(k.text_size(LABEL)).gap(HAIR);
    if !label.is_empty() {
        let label = text(label.to_owned()).font(k.ty.ui_medium);
        // In line with the words in a field beside it.
        let label = label.color(k.c.text_base).wrap().pt(TIGHT);
        words = words.child(label);
    }
    if !about.is_empty() {
        words = words.child(note(k, about));
    }
    let parts = col().gap(NEAR).children(parts);
    let parts = parts.grow(1.0).flex_basis(CONTROL).min_w(0.0);
    let row = row().w_full().flex_wrap().items_start().gap(NEAR);
    let row = row.py(INSET).child(words).child(parts);
    match label {
        "" => row,
        label => row.key(format!("form-{label}")),
    }
}

/// What is wrong with what was typed, below the field.
pub fn mistake(k: &Kit, wrong: &str) -> El {
    wrong_note(k, clean(wrong)).role("alert").key("mistake")
}

/// A [`note`] about what went wrong, with a sign: color alone says nothing.
pub fn wrong_note(k: &Kit, words: impl Into<String>) -> El {
    let sign = rune::icon(&glyphs::CIRCLE_X, 14.0).color(k.c.danger.icon);
    let words = note(k, words).color(k.c.text_base);
    let words = words.wrap_anywhere().grow(1.0).min_w(0.0);
    let row = row().w_full().gap(TIGHT).items_start();
    row.child(el().pt(1.0).child(sign).a11y_hidden())
        .child(words)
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
    let block = col().w_full().py(INSET).gap(NEAR);
    block.children(parts)
}

/// Smaller words about what is above or beside them.
pub fn note(k: &Kit, words: impl Into<String>) -> El {
    let words = text(words.into()).font(note_font(k));
    words.color(k.c.text_faint).wrap()
}

/// The font of a [`note`].
pub fn note_font(k: &Kit) -> rune::TextStyle {
    rune::TextStyle {
        line_height: k.ty.small.size * 1.4,
        ..k.ty.small
    }
}

/// A [`note`] with `code` in backticks, as Dungeon's explanations have it.
pub fn words(k: &Kit, words: &str) -> El {
    coded(k, words, note_font(k), k.c.text_faint)
}

/// Text with `code` in backticks.
pub fn coded(k: &Kit, words: &str, font: rune::TextStyle, color: rune::Color) -> El {
    let (mut shown, mut code) = (String::new(), Vec::new());
    for (at, part) in words.split('`').enumerate() {
        let start = shown.len();
        shown.push_str(part);
        if at % 2 == 1 {
            code.push(Span::new(start, shown.len()).mono().color(k.c.text_muted));
        }
    }
    rich(shown, code).font(font).color(color)
}

/// A page with nothing to show: what this is, and what to do.
pub fn empty(k: &Kit, title: &str, about: &str, actions: impl IntoIterator<Item = El>) -> El {
    let title = text(title.to_owned())
        .role("heading")
        .font(k.ty.body_medium);
    let words = col()
        .w_full()
        .gap(NEAR)
        .child(title.color(k.c.text_base).wrap())
        .child(prose(k, about));
    let content = col().w_full().max_w(460.0).gap(GAP).items_start();
    page(k, "empty", [content.child(words).children(actions)])
}

pub fn loading(k: &Kit, words: &str) -> El {
    let spinner = Loader::new().build(k);
    let page = col().w_full().grow(1.0).gap(NEAR).center().role("status");
    page.child(spinner).child(note(k, words))
}

// Controls

#[derive(Clone, Copy, PartialEq)]
pub enum Look {
    /// The one thing most people want here.
    Main,
    Plain,
    /// Deletes something or stops work. An outline with a sign: [`Look::Main`] is as red.
    Danger,
}

/// Add `.disabled(..)`, `.on_press(..)`, `.build(k)` and `.key(..)`. All are flat.
pub fn button(label: impl Into<String>, look: Look) -> Button {
    let button = Button::new(label);
    match look {
        Look::Main => button
            .variant(ButtonVariant::Contrast)
            .skin_with(|skin| skin.sheen(None).shadows(Vec::new())),
        Look::Plain => button.variant(ButtonVariant::Outline).skin_with(|skin| {
            let edge = skin.ink.alpha(0.4);
            skin.ring(Some((1.0, edge)))
        }),
        Look::Danger => button
            .variant(ButtonVariant::Danger)
            .leading_with(|ink| rune::icon(&glyphs::WARNING, 14.0).color(ink))
            .skin_with(|skin| {
                let edge = skin.ink;
                let skin = skin.fill(rune::Color::TRANSPARENT).shadows(Vec::new());
                skin.ring(Some((1.0, edge)))
            }),
    }
}

/// The button of a menu with what is done seldom: three dots.
pub fn more_button(k: &Kit, label: String) -> El {
    let button = IconButton::new(&icons::MORE).variant(IconButtonVariant::Ghost);
    button.help(label.clone()).build(k).label(label)
}

/// The room beside the words of a [`quiet`] button.
const QUIET: f32 = 11.0;

/// A quiet [`button`] for what few people need.
pub fn quiet(k: &Kit, label: &str, off: bool, press: impl Fn(&mut App, &mut Tx) + 'static) -> El {
    let button = Button::new(label).variant(ButtonVariant::GhostMuted);
    let button = button.disabled(off);
    // Its box shows only under the pointer: line its words up with what is above.
    button.on_press(press).build(k).mr(-QUIET)
}

/// A [`quiet`] button that shows and hides what is below it.
pub fn disclosure(
    k: &Kit,
    label: &str,
    open: bool,
    press: impl Fn(&mut App, &mut Tx) + 'static,
) -> El {
    let arrow = if open {
        &glyphs::CHEVRON_DOWN
    } else {
        &glyphs::CHEVRON_RIGHT
    };
    let button = Button::new(label).variant(ButtonVariant::GhostMuted);
    let button = button.icon(arrow).on_press(press).build(k).expanded(open);
    // Its box shows only under the pointer: line the arrow up with what is above.
    button.ml(-GAP)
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
    field_with(k, key, label, hint, typed, access, |input| input)
}

/// A [`field`] with what `more` adds, such as `on_submit`, for Enter.
pub fn field_with(
    k: &Kit,
    key: &str,
    label: &str,
    hint: &str,
    typed: &TextEdit,
    access: impl Fn(&mut App) -> &mut TextEdit + 'static,
    more: impl FnOnce(TextInput) -> TextInput,
) -> El {
    let input = TextInput::new(typed).label(label).placeholder(hint);
    let input = more(input.width(None).on_edit(access)).build(k);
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
    with_dialog(app, k, key, field, move |app, tx| {
        app.choose_folder(access.clone(), tx);
    })
}

/// [`folder_field`] for a file whose name ends with `.` and `ending`.
pub fn file_field(
    app: &App,
    k: &Kit,
    key: &str,
    [label, hint]: [&str; 2],
    ending: &'static str,
    typed: &TextEdit,
    access: impl Fn(&mut App) -> &mut TextEdit + Clone + 'static,
) -> El {
    let field = field(k, key, label, hint, typed, access.clone());
    with_dialog(app, k, key, field, move |app, tx| {
        app.choose_file(ending, access.clone(), tx);
    })
}

/// A path's `field`, with a button for the system's dialog where there is one.
fn with_dialog(
    app: &App,
    k: &Kit,
    key: &str,
    field: El,
    choose: impl Fn(&mut App, &mut Tx) + 'static,
) -> El {
    let mut line = row().w_full().gap(NEAR).center_y().child(field);
    if !app.is_remote() {
        let choose = button("Choose…", Look::Plain).on_press(choose);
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
    let lines = value.lines().count();
    if lines > LINES {
        shown = col()
            .key(format!("{key}-text"))
            .grow(1.0)
            .min_w(0.0)
            // Whole lines, and what is around them.
            .h(LINES as f32 * k.ty.mono.line_height + 2.0 * TIGHT)
            .scroll(ScrollSpec::default())
            .child(shown.grow(0.0))
            .scroll_bar(k);
    }
    let shown = row()
        .w_full()
        .gap(NEAR)
        .pl(INSET)
        .pr(TIGHT)
        .py(TIGHT)
        .radius(k.radius.md)
        .fill(k.c.bg_deep)
        .border(1.0, k.c.border_weak)
        .child(shown.py(TIGHT))
        .child(copy.build(k).key(key.to_owned()));
    let more =
        (lines > LINES).then(|| note(k, format!("{}. Scroll to see all.", count(lines, "line"))));
    col().w_full().gap(TIGHT).child(shown).children(more)
}

/// Short values to copy below each other: a key, a label and the value of each. One that
/// cannot be shown as it is has no button.
pub fn values<'a>(k: &Kit, values: impl IntoIterator<Item = (&'a str, &'a str, &'a str)>) -> El {
    let rows = values.into_iter().map(|(key, label, value)| {
        let name = text(label.to_owned()).font(k.ty.ui).color(k.c.text_muted);
        let shown = line(value);
        let is_whole = shown == value;
        let shown = text(shown).font(k.ty.mono).color(k.c.text_base);
        let shown = shown.wrap_anywhere().selectable(true).grow(1.0).min_w(0.0);
        let line = row()
            .w_full()
            .min_h(k.text_size(crate::look::SIDEBAR_ROW))
            .gap(GAP)
            .center_y()
            .child(row().w(k.text_size(VALUE_LABEL)).child(name.truncate()))
            .child(shown);
        if !is_whole {
            return line;
        }
        let what = format!("Copy: {label}");
        let copy = CopyButton::new(value).label(what.clone()).help(what);
        line.child(copy.build(k).key(key.to_owned()))
    });
    col().w_full().children(rows)
}

/// Most of a list that is shown, of dungeons or folders. Another computer says how many.
pub const MOST: usize = 200;

/// Says that a list goes on after the first [`MOST`].
pub fn more(k: &Kit, all: usize, what: &str) -> Option<El> {
    let more = all.checked_sub(MOST).filter(|more| *more > 0)?;
    let words = format!("{} not shown here.", count(more, &format!("more {what}")));
    Some(note(k, words).color(k.c.warning.fg).key("more-not-shown"))
}

/// Text of a command that only reads, made ready once to be drawn often. Nothing is left out
/// without a mark.
#[derive(Debug, PartialEq)]
pub struct Output {
    text: String,
    marks: Vec<(usize, usize, Mark)>,
}

/// What stands out in an [`Output`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mark {
    Good,
    Bad,
    /// A heading.
    Title,
    /// Something is not shown.
    Cut,
}

impl Output {
    const LINES: usize = 5000;
    const BYTES: usize = 512 * 1024;
    /// Longer lines are no text that someone reads, such as a minified file.
    const LINE: usize = 2000;

    /// `mark` is for whole lines.
    pub fn new(printed: &Printed, mark: impl Fn(&str) -> Option<Mark>) -> Self {
        let all = format!("{}\n{}", printed.out.trim_end(), printed.err.trim_end());
        let (mut text, mut marks) = (String::new(), Vec::new());
        let mut lines = all.trim_matches('\n').split('\n').enumerate();
        let mut add = |line: &str, mark: Option<Mark>| {
            let start = text.len();
            text.push_str(line);
            marks.extend(mark.map(|mark| (start, text.len(), mark)));
            text.len()
        };
        let mut gone = 0;
        for (at, line) in lines.by_ref() {
            if at > 0 {
                add("\n", None);
            }
            let (shown, rest) = match line.char_indices().nth(Self::LINE) {
                Some((end, _)) => line.split_at(end),
                None => (line, ""),
            };
            let size = add(&clean(shown), mark(line));
            if !rest.is_empty() {
                let more = count(rest.chars().count(), "more character");
                add(&format!(" \u{2026} {more} not shown"), Some(Mark::Cut));
            }
            if at + 1 == Self::LINES || size > Self::BYTES {
                gone = lines.count();
                break;
            }
        }
        if gone > 0 {
            let more = count(gone, "more line");
            add(&format!("\n\n\u{2026} {more} not shown"), Some(Mark::Cut));
        }
        if printed.cut {
            let words = "\n\n\u{2026} This is not all: it was too long to read to its end.";
            add(words, Some(Mark::Cut));
        }
        Self { text, marks }
    }

    #[cfg(test)]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// In a box that scrolls.
    pub fn view(&self, k: &Kit, key: &str) -> El {
        let marks = self.marks.iter().map(|(start, end, mark)| {
            Span::new(*start, *end).color(match mark {
                Mark::Good => k.c.success.fg,
                Mark::Bad => k.c.danger.fg,
                Mark::Title => k.c.text_base,
                Mark::Cut => k.c.warning.fg,
            })
        });
        let words = text(self.text.clone()).spans(marks.collect::<Vec<_>>());
        printed(k, key, words, 320.0, false)
    }
}

/// The box of an [`Output`], up to `height`. `follows`: it stays at the end when lines are added.
pub fn printed(k: &Kit, key: &str, words: El, height: f32, follows: bool) -> El {
    let words = words.font(k.ty.mono).color(k.c.text_muted);
    col()
        .key(key.to_owned())
        .w_full()
        .max_h(height)
        .radius(k.radius.md)
        .fill(k.c.bg_deep)
        .border(1.0, k.c.border_weak)
        .scroll(ScrollSpec {
            stick_bottom: follows,
        })
        .child(words.wrap_anywhere().selectable(true).px(INSET).py(NEAR))
        .scroll_bar(k)
}

/// Build a `callout` so that only its icon has the color of its tone: its title is to be read.
pub fn notice(k: &Kit, callout: Callout) -> El {
    let mut k = k.clone();
    for tone in [&mut k.c.warning, &mut k.c.danger, &mut k.c.success] {
        tone.fg = k.c.text_base;
    }
    callout.build(&k)
}

/// Something went wrong: what, why and what to do about it.
pub fn banner(k: &Kit, title: &str, about: &str, actions: impl IntoIterator<Item = El>) -> El {
    let callout = Callout::danger().title(title).description(clean(about));
    let callout = callout.wrap_anywhere().role("alert");
    notice(k, actions.into_iter().fold(callout, Callout::action))
}

/// Whether it runs, as a dot that is hollow when it does not. Put [`Dungeon::status`] beside it
/// or in its label: color alone says nothing.
pub fn dot(k: &Kit, dungeon: &Dungeon) -> El {
    let dot = el().size(8.0, 8.0).radius(4.0).a11y_hidden();
    let dot = match dungeon.state.as_deref() {
        Some("running") => dot.fill(k.c.success.icon),
        Some(_) => dot.border(1.5, k.c.icon_muted),
        None => rune::icon(&glyphs::CLOSE, 14.0).color(k.c.danger.icon),
    };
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

/// `id` is from [`App::asks`].
pub fn confirm(k: &Kit, id: &str, confirm: &Confirm, layer: &mut Vec<El>) {
    let run = Rc::clone(&confirm.run);
    let question = Ask {
        id,
        title: &confirm.title,
        about: &confirm.about,
        cut: None,
        action: &confirm.action,
        refuse: confirm.refuse,
        danger: true,
    };
    question.build(k, layer, move |app, yes, tx| {
        app.confirm = None;
        if yes {
            run(app, tx);
        }
    });
}

/// The dialog of every question. Escape and the first button, which has the focus, refuse.
pub struct Ask<'a> {
    /// From [`App::asks`]. Another question is another dialog: its safe button gets the focus.
    pub id: &'a str,
    /// Also whose question it is: the dungeon and the computer.
    pub title: &'a str,
    pub about: &'a str,
    /// Says that `about` is not whole.
    pub cut: Option<&'a str>,
    pub action: &'a str,
    pub refuse: &'a str,
    pub danger: bool,
}

impl Ask<'_> {
    /// `answer` is called only for this question, while it is the one that shows.
    pub fn build(
        self,
        k: &Kit,
        layer: &mut Vec<El>,
        answer: impl Fn(&mut App, bool, &mut Tx) + 'static,
    ) {
        let look = if self.danger {
            Look::Danger
        } else {
            Look::Main
        };
        let (id, answer) = (self.id.to_owned(), Rc::new(answer));
        let press = move |yes: bool| {
            let (id, answer) = (id.clone(), Rc::clone(&answer));
            move |app: &mut App, tx: &mut Tx| {
                if app.may_answer(&id, yes, tx.clock()) {
                    answer(app, yes, tx);
                }
            }
        };
        let agree = button(self.action, look).on_press(press(true)).build(k);
        let cancel = button(self.refuse, Look::Plain).on_press(press(false));
        let buttons = row().w_full().justify_end().gap(NEAR);
        let buttons = buttons
            .child(cancel.build(k).key("question-refuse").autofocus())
            .child(agree.key("question-agree"));
        let mut body = col().w_full().gap(NEAR);
        if let Some(cut) = self.cut {
            let cut = text(cut.to_owned()).font(k.ty.ui_medium);
            body = body.child(cut.color(k.c.danger.fg).wrap().key("question-cut"));
        }
        let about = prose(k, clean(self.about)).wrap_anywhere();
        // Not cut: what comes last in it says where this happens.
        let title = clean(self.title).replace('\n', " ");
        Dialog::alert(self.id.to_owned(), title)
            .open(true)
            // Dungeon breaks its lines for a terminal of 80 columns.
            .width(580.0)
            .fit()
            .body_padded(true)
            .body_scrollable(true)
            .child(body.child(about.selectable(true).key("question-about")))
            .footer(buttons)
            .on_close_tx(press(false))
            .build(k, layer);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_and_reordering_characters_are_not_shown() {
        assert_eq!(line("a\u{1b}[31m\u{202e}b\u{200b}c\nd"), "a?b?c d");
        // A sequence goes as a whole, if it is one.
        assert_eq!(clean("\u{1b}[1;32mok\u{1b}[0m \u{1b}[2J\u{1b}[?25l"), "ok ");
        assert_eq!(clean("a\u{1b}[31\nb\u{1b}[é\u{1b}"), "a?[31\nb?[é?");
        assert_eq!(clean("a\r\nb\tc\u{9b}"), "a\nb    c?");
        assert_eq!(line("naïve 日本語 مرحبا"), "naïve 日本語 مرحبا");
        assert_eq!(line(&"x".repeat(1000)).chars().count(), MAX_LINE + 1);
        assert_eq!(count(1, "line") + &count(2, "line"), "1 line2 lines");
        assert_eq!(sentence("élan"), "Élan");
        assert_eq!(caption("The net", "The net: all of it."), "All of it.");
        assert_eq!(caption("The net", "The network."), "The network.");
        assert_eq!(sentence("pids_limit is 1"), "pids_limit is 1");
    }

    fn shown(out: &str, cut: bool) -> (String, Vec<(String, Mark)>) {
        let (out, err) = (out.to_owned(), String::new());
        let printed = Printed { out, err, cut };
        let added = |line: &str| line.starts_with('+').then_some(Mark::Good);
        let Output { text, marks } = Output::new(&printed, added);
        let marks = marks.iter();
        let marks = marks.map(|(start, end, mark)| (text[*start..*end].trim().to_owned(), *mark));
        (text.clone(), marks.collect())
    }

    #[test]
    fn output_is_never_cut_without_saying_so() {
        let good = |text: &str| (text.to_owned(), Mark::Good);
        let (text, marks) = shown("  a\n+b\u{1b}\n\nc\n", false);
        assert_eq!(text, "  a\n+b?\n\nc");
        assert_eq!(marks, [good("+b?")]);
        // Long enough for a line of code.
        let long = format!("+{}", "é".repeat(1999));
        assert_eq!(shown(&long, false).1, [good(&long)]);
        let (text, marks) = shown(&format!("{long}hidden"), false);
        assert!(!text.contains("hidden"));
        let told = "\u{2026} 6 more characters not shown";
        assert_eq!(marks, [good(&long), (told.into(), Mark::Cut)]);
        let (_, marks) = shown(&"x\n".repeat(6000), false);
        assert_eq!(marks[0].0, "\u{2026} 1000 more lines not shown");
        let (text, marks) = shown(&format!("{}\n", "y".repeat(1900)).repeat(4000), true);
        assert!(text.len() < 600_000 && marks.len() == 2);
        assert!(marks[1].0.contains("This is not all"));
    }
}
