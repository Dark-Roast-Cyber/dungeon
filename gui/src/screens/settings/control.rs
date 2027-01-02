//! One setting: what it does, and the control for its type.

use rune::{El, TextEdit, Tx, col, row, text};
use rune_kit::{Checkbox, Kit, Select, SelectAppearance, SelectOption, SelectState, TextInput};
use serde_json::Value;

use super::list;
use super::state::{self, Kind, Of, Place, Setting, USUAL, plain};
use crate::app::App;
use crate::dungeon;
use crate::look::{GAP, HAIR, NEAR, ROW, TIGHT};
use crate::ui;

const NUMBER: f32 = 110.0;
const CHOICE: f32 = 180.0;
/// The least room for the words. With less, the control goes below them.
const WORDS: f32 = 220.0;
/// Their title and their choices say it all.
const CLEAR: [&str; 2] = ["agent", "agents"];
/// What holds for this one without a number, or with 0.
const PROCESSES: &str = "limits.pids_limit";
const ENGINE: &str = "Engine's own";

pub fn view(app: &App, k: &Kit, setting: &Setting, layer: &mut Vec<El>) -> Option<El> {
    let state = &app.settings;
    let place = Place::new(app, state.of.clone(), &setting.key)?;
    let off = state.shown.as_ref().is_none_or(|shown| shown.broken);
    let (title, about) = words(app, setting, &place);
    let label = text(title.clone()).font(k.ty.ui_medium);
    let mut words = col().grow(1.0).flex_basis(WORDS).min_w(0.0).gap(HAIR);
    words = words.child(label.color(k.c.text_base).wrap());
    if !about.is_empty() {
        words = words.child(ui::words(k, &about));
    }
    let mut below = None;
    let control = match setting.kind {
        Kind::Bool => Some(toggle(app, k, setting, &place, off)),
        Kind::Choice => Some(choice(app, k, setting, &title, &place, off, layer)),
        Kind::Text if setting.key == USUAL => {
            Some(choice(app, k, setting, &title, &place, off, layer))
        }
        Kind::Number => Some(row().w(NUMBER).child(field(app, k, setting, &place, off))),
        Kind::Text => Some(row().w(CHOICE).child(field(app, k, setting, &place, off))),
        Kind::Choices => Some(checkboxes(app, k, setting, &place, off)),
        Kind::Addresses => {
            below = list::view(app, k, setting, &place, off);
            list::add_button(app, k, setting, &place, off)
        }
        Kind::Unknown => None,
    };
    let reset = reset(app, k, setting, &title, &place, off);
    // Alone at the end, its words line up with the edge of the page.
    let reset = reset.map(|reset| match control.is_some() {
        true => reset.mr(0.0),
        false => reset,
    });
    let beside = row().gap(NEAR).center_y();
    let beside = beside.children(reset).children(control);
    let head = row().w_full().flex_wrap().justify_end();
    let head = head.gap(NEAR).center_y();
    let mut all = col()
        .w_full()
        .min_h(k.text_size(ROW))
        .py(NEAR)
        .gap(NEAR)
        .justify_center()
        .child(head.child(words.key("words")).child(beside.key("beside")))
        .children(below.map(|below| below.key("below")));
    if let Some(refusal) = state.refused.get(&place) {
        let error = text(refusal.text.clone())
            .font(k.ty.ui)
            .color(k.c.danger.fg);
        let error = error.wrap_anywhere().w_full().role("alert");
        all = all.child(error.key(format!("error-{}", setting.key)));
    }
    Some(all)
}

/// Its title and the line below, which also says when a change counts, once there is one.
fn words(app: &App, setting: &Setting, place: &Place) -> (String, String) {
    let state = &app.settings;
    let title = ui::line(&setting.title);
    if setting.kind == Kind::Unknown {
        let about = "This app is older than this setting. Change it in the settings file.";
        return (title, about.into());
    }
    if matches!(place.of, Of::Folder(_)) && setting.key == USUAL {
        return ("Dungeon".into(), String::new());
    }
    if setting.key == "network.internet" && state.value(place) == Value::Bool(false) {
        let about = "While this is off, agents cannot reach their models or be installed.";
        return (title, about.into());
    }
    let mut about = match CLEAR.contains(&setting.key.as_str()) {
        true => String::new(),
        false => caption(&title, &ui::line(&setting.help)),
    };
    if setting.applies == "next_open" && state.was_changed(place) {
        about.push_str(" Your change counts from the next time you open an agent.");
    }
    (title, about.trim_start().into())
}

/// What `help` says besides the title. It starts with that where the settings file needs it.
fn caption(title: &str, help: &str) -> String {
    let rest = help.strip_prefix(title);
    let rest = rest.and_then(|rest| rest.strip_prefix([':', '.']));
    ui::sentence(rest.unwrap_or(help).trim())
}

/// The way back for what was set here. Its help says what holds then.
fn reset(
    app: &App,
    k: &Kit,
    setting: &Setting,
    title: &str,
    place: &Place,
    off: bool,
) -> Option<El> {
    let state = &app.settings;
    let own = state.own(place)?;
    let without = state.inherited(place);
    if place.of == Of::Every && own == without {
        return None;
    }
    let is_list = matches!(setting.kind, Kind::Addresses | Kind::Choices);
    let shown = match setting.kind {
        Kind::Choice => dungeon::agent(&plain(Some(&without))),
        _ if setting.key == PROCESSES && without.is_null() => ENGINE.into(),
        _ => ui::line(&plain(Some(&without))),
    };
    let about = match place.of {
        Of::Every if is_list || shown.is_empty() => "Back to the default, which is none".into(),
        Of::Every => format!("Back to the default: {shown}"),
        _ if is_list => "Only what is set for every dungeon".into(),
        _ if shown.is_empty() => "As for every dungeon: not set".into(),
        _ => format!("As for every dungeon: {shown}"),
    };
    let gone = place.clone();
    let reset = ui::quiet(k, "Reset", off, move |app: &mut App, _: &mut Tx| {
        state::unset(app, gone.clone());
    });
    let reset = reset.label(format!("Reset {title}. {about}")).help(about);
    Some(reset.key(format!("unset-{}", setting.key)))
}

fn toggle(app: &App, k: &Kit, setting: &Setting, place: &Place, off: bool) -> El {
    let on = app.settings.value(place) == Value::Bool(true);
    let key = format!("set-{}", setting.key);
    let place = place.clone();
    let flip = move |app: &mut App| state::flip(app, place.clone());
    ui::toggle(k, &key, &ui::line(&setting.title), on, off, flip)
}

/// One of the setting's choices, or one of the dungeons there are.
fn choice(
    app: &App,
    k: &Kit,
    setting: &Setting,
    title: &str,
    place: &Place,
    off: bool,
    layer: &mut Vec<El>,
) -> El {
    let state = &app.settings;
    let key = format!("set-{}", setting.key);
    let chosen = plain(state.own(place).as_ref());
    let mut ids: Vec<String> = match &setting.choices {
        Some(choices) => choices.clone(),
        None => {
            let dungeons = state.shown.iter().flat_map(|shown| &shown.dungeons);
            let dungeons = dungeons.filter(|dungeon| dungeon.exists);
            dungeons.map(|dungeon| dungeon.name.clone()).collect()
        }
    };
    // The file can name a dungeon that is gone.
    if !chosen.is_empty() && !ids.contains(&chosen) {
        ids.push(chosen.clone());
    }
    let empty = ids.is_empty();
    let label = |id: &String| match setting.choices {
        Some(_) => dungeon::agent(id),
        None => ui::line(id),
    };
    let options = ids
        .iter()
        .map(|id| SelectOption::new(id.clone(), label(id)));
    let options: Vec<SelectOption> = options.collect();
    let mut without = plain(Some(&state.inherited(place)));
    if without.is_empty() {
        // What Dungeon takes then, if it says so: the usual dungeon has a name.
        without = match state.own(place) {
            None => plain(Some(&setting.effective)),
            Some(_) => String::new(),
        };
    }
    let without = match without.as_str() {
        "" => "Not chosen yet".into(),
        other => label(&other.to_owned()),
    };
    let closed = SelectState::default();
    let (menu, place) = (setting.key.clone(), place.clone());
    let select = Select::options(key, options)
        .label(title)
        .placeholder(without)
        .current((!chosen.is_empty()).then_some(chosen.as_str()))
        .appearance(SelectAppearance::Field)
        .fill()
        .disabled(off || empty)
        .open_state(
            state.menus.get(&setting.key).unwrap_or(&closed),
            move |app: &mut App| app.settings.menus.entry(menu.clone()).or_default(),
        )
        .on_choose(move |app: &mut App, chosen: &str, _: &mut Tx| {
            if plain(app.settings.own(&place).as_ref()) != chosen {
                state::set(app, place.clone(), chosen, chosen.into());
            }
        });
    row().w(CHOICE).child(select.build(k, layer))
}

fn field(app: &App, k: &Kit, setting: &Setting, place: &Place, off: bool) -> El {
    let inherited = plain(Some(&app.settings.inherited(place)));
    let hint = match inherited.as_str() {
        "" | "0" if setting.key == PROCESSES => ENGINE,
        "" => "Not set",
        other => other,
    };
    let (enter, leave) = (place.clone(), place.clone());
    let key = format!("set-{}", setting.key);
    let input = input(
        app,
        k,
        &key,
        &ui::line(&setting.title),
        hint,
        place,
        off,
        |input| {
            input
                .on_submit(move |app: &mut App, _: &mut Tx| state::save(app, &enter, true))
                .on_blur(move |app: &mut App, _: &mut Tx| state::save(app, &leave, false))
        },
    );
    input.w_full()
}

/// A field whose text is kept for `place`.
#[allow(
    clippy::too_many_arguments,
    reason = "each says one thing about the field"
)]
pub fn input(
    app: &App,
    k: &Kit,
    key: &str,
    label: &str,
    hint: &str,
    place: &Place,
    off: bool,
    hooks: impl FnOnce(TextInput) -> TextInput,
) -> El {
    let empty = TextEdit::new("");
    let field = app.settings.fields.get(place);
    let typed = place.clone();
    let input = TextInput::new(field.map_or(&empty, |field| &field.edit))
        .label(label)
        .placeholder(ui::line(hint))
        .width(None)
        .invalid(app.settings.refused.contains_key(place))
        .disabled(off)
        .on_edit_opt(move |app: &mut App| {
            let field = app.settings.fields.get_mut(&typed);
            field.map(|field| &mut field.edit)
        });
    let input = hooks(input).build(k);
    col().grow(1.0).min_w(0.0).child(input.key(key.to_owned()))
}

/// Several of the choices. What the general list has cannot be taken out for one dungeon.
fn checkboxes(app: &App, k: &Kit, setting: &Setting, place: &Place, off: bool) -> El {
    let own = state::entries(app.settings.own(place).as_ref());
    let general = match place.of {
        Of::Every => vec![],
        _ => state::entries(Some(&app.settings.inherited(place))),
    };
    let mut boxes = row().flex_wrap().gap(GAP).py(TIGHT);
    for choice in setting.choices.iter().flatten() {
        let inherited = general.contains(choice);
        let (place, entry) = (place.clone(), choice.clone());
        let checkbox = Checkbox::new(inherited || own.contains(choice))
            .label(dungeon::agent(choice))
            .disabled(off || inherited)
            .on_toggle(move |app: &mut App| {
                let entry = [entry.clone()];
                let own = state::entries(app.settings.own(&place).as_ref());
                match own.contains(&entry[0]) {
                    true => state::edit(app, place.clone(), &[], &entry),
                    false => state::edit(app, place.clone(), &entry, &[]),
                }
            });
        let key = format!("set-{}-{choice}", setting.key);
        boxes = boxes.child(checkbox.build(k).key(key));
    }
    boxes
}
