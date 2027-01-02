//! A list of addresses: one line for each, and a field for the next.

use rune::{El, Tx, col, row, text};
use rune_kit::Kit;

use super::control::input;
use super::state::{self, Of, Place, Setting};
use crate::app::App;
use crate::look::{NEAR, TIGHT};
use crate::ui::{self, Look};

pub fn view(app: &App, k: &Kit, setting: &Setting, place: &Place, off: bool) -> El {
    let own = state::entries(app.settings.own(place).as_ref());
    let general = match place.of {
        Of::Every => vec![],
        _ => state::entries(Some(&app.settings.inherited(place))),
    };
    let title = ui::line(&setting.title);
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
    let mut lines = col().w_full().gap(TIGHT);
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
    let (enter, press) = (place.clone(), place.clone());
    let add = ui::button("Add", Look::Plain).disabled(off);
    let add = add.on_press(move |app: &mut App, _: &mut Tx| state::add(app, &press));
    let add = add.build(k).label(format!("Add to {title}"));
    let key = format!("add-{}", setting.key);
    let hint = "192.168.1.50 or 10.0.0.0/8";
    let field = input(
        app,
        k,
        &format!("{key}-field"),
        &title,
        hint,
        place,
        off,
        |input| input.on_submit(move |app: &mut App, _: &mut Tx| state::add(app, &enter)),
    );
    let next = row().w_full().gap(NEAR).center_y();
    lines.child(next.child(field).child(add.key(key)).key("next"))
}
