//! A list of addresses: one line for each, and a field for the next once someone wants one.

use rune::{El, Tx, col, row, text};
use rune_kit::Kit;

use super::control::input;
use super::state::{self, Of, Place, Setting};
use crate::app::App;
use crate::look::{FIELD, NEAR};
use crate::ui::{self, Look};

/// Also with a text that was refused, or that is not saved yet.
fn is_adding(app: &App, place: &Place) -> bool {
    let state = &app.settings;
    let field = state.fields.get(place);
    state.adding.as_ref() == Some(place)
        || state.refused.contains_key(place)
        || field.is_some_and(|field| !field.edit.text.is_empty())
}

/// Opens the field, until it is open.
pub fn add_button(app: &App, k: &Kit, setting: &Setting, place: &Place, off: bool) -> Option<El> {
    if is_adding(app, place) {
        return None;
    }
    let (place, field) = (place.clone(), format!("add-{}-field", setting.key));
    let open = ui::button("Add…", Look::Plain).disabled(off);
    let open = open.on_press(move |app: &mut App, tx: &mut Tx| {
        app.settings.adding = Some(place.clone());
        tx.focus(&field, true);
    });
    let label = format!("Add to {}", ui::line(&setting.title));
    Some(
        row().child(
            open.build(k)
                .label(label)
                .key(format!("more-{}", setting.key)),
        ),
    )
}

/// What is on it, and the field. None: nothing yet.
pub fn view(app: &App, k: &Kit, setting: &Setting, place: &Place, off: bool) -> Option<El> {
    let own = state::entries(app.settings.own(place).as_ref());
    let general = match place.of {
        Of::Every => vec![],
        _ => state::entries(Some(&app.settings.inherited(place))),
    };
    let line = |address: &str, end: El| {
        let shown = text(ui::line(address)).font(k.ty.mono).color(k.c.text_base);
        row()
            .w_full()
            .min_h(k.text_size(28.0))
            .gap(NEAR)
            .center_y()
            .child(shown.grow(1.0).min_w(0.0).truncate())
            .child(end)
            .key(format!("entry-{}-{address}", setting.key))
    };
    let mut lines = col().w_full();
    for address in general.iter().filter(|address| !own.contains(address)) {
        lines = lines.child(line(address, ui::note(k, "For every dungeon")));
    }
    for address in &own {
        let (gone, place) = ([address.clone()], place.clone());
        let remove = ui::quiet(k, "Remove", off, move |app: &mut App, _: &mut Tx| {
            state::edit(app, place.clone(), &[], &gone);
        });
        let remove = remove.label(format!("Remove {}", ui::line(address)));
        let key = format!("remove-{}-{address}", setting.key);
        lines = lines.child(line(address, remove.key(key)));
    }
    if is_adding(app, place) {
        lines = lines.child(next(app, k, setting, place, off));
    } else if own.is_empty() && general.is_empty() {
        return None;
    }
    Some(lines)
}

/// The field for the next address.
fn next(app: &App, k: &Kit, setting: &Setting, place: &Place, off: bool) -> El {
    let (enter, press, leave) = (place.clone(), place.clone(), place.clone());
    let key = format!("add-{}", setting.key);
    let add = ui::button("Add", Look::Plain).disabled(off);
    let add = add.on_press(move |app: &mut App, _: &mut Tx| state::add(app, &press));
    let cancel = ui::button("Cancel", Look::Plain);
    let cancel = cancel.on_press(move |app: &mut App, _: &mut Tx| state::leave(app, &leave));
    let field = input(
        app,
        k,
        &format!("{key}-field"),
        &ui::line(&setting.title),
        "192.168.1.50 or 10.0.0.0/8",
        place,
        off,
        |input| input.on_submit(move |app: &mut App, _: &mut Tx| state::add(app, &enter)),
    );
    let line = row().w_full().gap(NEAR).center_y();
    line.child(row().grow(1.0).max_w(FIELD).min_w(0.0).child(field))
        .child(add.build(k).key(key.clone()))
        .child(cancel.build(k).key(format!("{key}-cancel")))
        .key("next")
}
