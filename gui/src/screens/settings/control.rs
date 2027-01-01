//! One setting: what it does, and the control for its type.

use rune::{El, TextEdit, Tx, col, row, text};
use rune_kit::{Checkbox, Kit, Select, SelectAppearance, SelectOption, SelectState, TextInput};
use serde_json::Value;

use super::list;
use super::state::{self, Kind, Of, Place, Setting, plain};
use crate::app::App;
use crate::dungeon;
use crate::look::{GAP, HAIR, INSET, NEAR, ROW, TIGHT};
use crate::ui;

const NUMBER: f32 = 110.0;
const CHOICE: f32 = 180.0;
const USUAL: &str = "default_dungeon";

pub fn view(app: &App, k: &Kit, setting: &Setting, layer: &mut Vec<El>) -> Option<El> {
    let state = &app.settings;
    let place = Place::new(app, state.of.clone(), &setting.key)?;
    let off = state.shown.as_ref().is_none_or(|shown| shown.broken);
    let title = text(ui::line(&setting.title)).font(k.ty.ui_medium);
    let mut words = col().grow(1.0).min_w(0.0).gap(HAIR);
    words = words.child(title.color(k.c.text_base).wrap());
    words = words.child(ui::words(k, &ui::line(&setting.help)));
    let (mut beside, mut below) = (None, None);
    match setting.kind {
        Kind::Bool => beside = Some(toggle(app, k, setting, &place, off)),
        Kind::Choice => beside = Some(choice(app, k, setting, &place, off, layer)),
        Kind::Text if setting.key == USUAL => {
            beside = Some(choice(app, k, setting, &place, off, layer));
        }
        Kind::Number => beside = Some(row().w(NUMBER).child(field(app, k, setting, &place, off))),
        Kind::Text => beside = Some(row().w(CHOICE).child(field(app, k, setting, &place, off))),
        Kind::Choices => below = Some(checkboxes(app, k, setting, &place, off)),
        Kind::Addresses => below = Some(list::view(app, k, setting, &place, off)),
        Kind::Unknown => {
            let about = "This app is older than this setting. Change it in the file below.";
            below = Some(ui::note(k, about));
        }
    }
    let head = row().w_full().gap(GAP).center_y().child(words);
    let mut all = col()
        .w_full()
        .min_h(k.text_size(ROW))
        .px(INSET)
        .py(INSET)
        .gap(NEAR)
        .child(head.children(beside).key("head"))
        .children(below.map(|below| below.key("below")));
    if setting.key == "network.internet" && state.value(&place) == Value::Bool(false) {
        let about = "While this is off, agents cannot reach their models or be installed.";
        all = all.child(ui::prose(k, about).key("internet-off"));
    }
    if let Some(refusal) = state.refused.get(&place) {
        let error = text(refusal.text.clone())
            .font(k.ty.ui)
            .color(k.c.danger.fg);
        let error = error.wrap_anywhere().w_full().role("alert");
        all = all.child(error.key(format!("error-{}", setting.key)));
    }
    Some(all.children(origin(app, k, setting, &place, off)))
}

/// Where the value comes from if the user has set it here, the way back, and when it counts.
fn origin(app: &App, k: &Kit, setting: &Setting, place: &Place, off: bool) -> Option<El> {
    let state = &app.settings;
    let counts = match setting.applies.as_str() {
        "next_open" => "Counts from the next time you open an agent.",
        "new_dungeons" => "Only new dungeons use this. Those you have keep their image.",
        _ => "",
    };
    let mut about = match state.was_changed(place) {
        true => counts.to_owned(),
        false => String::new(),
    };
    let is_set = state.own(place).is_some();
    if is_set {
        let is_list = matches!(setting.kind, Kind::Addresses | Kind::Choices);
        let without = ui::line(&plain(Some(&state.inherited(place))));
        about = match &place.of {
            Of::Dungeon(name) if is_list => {
                format!(
                    "{} has its own, on top of the general ones.",
                    ui::line(name)
                )
            }
            Of::Dungeon(name) if without.is_empty() => {
                format!("Only for {}. In general it is not set.", ui::line(name))
            }
            Of::Dungeon(name) => {
                format!("Only for {}. In general it is {without}.", ui::line(name))
            }
            _ if about.is_empty() && !is_list && !without.is_empty() => {
                format!("You have set this. The default is {without}.")
            }
            _ if about.is_empty() => "You have set this.".into(),
            _ => about,
        };
    }
    if about.is_empty() && !is_set {
        return None;
    }
    let mut line = row().w_full().gap(NEAR).center_y();
    line = line.child(ui::note(k, about).grow(1.0).min_w(0.0));
    if is_set {
        let gone = place.clone();
        let words = match place.of {
            Of::Dungeon(_) => "Use the general setting",
            _ => "Back to default",
        };
        let back = ui::quiet(k, words, off, move |app: &mut App, _: &mut Tx| {
            state::unset(app, gone.clone());
        });
        let label = format!("{words}: {}", ui::line(&setting.title));
        line = line.child(back.label(label).key(format!("unset-{}", setting.key)));
    }
    Some(line.key("origin"))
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
        .label(ui::line(&setting.title))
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
    let mut boxes = row().w_full().gap(GAP).py(TIGHT);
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
