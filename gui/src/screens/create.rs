//! A new dungeon. A first version: it asks for a name and a folder, and Dungeon goes on in
//! a terminal.

use rune::{El, TextEdit, Tx, row};
use rune_kit::Kit;

use crate::app::App;
use crate::look::FIELD;
use crate::ui::{self, Look};

pub const TITLE: &str = "New dungeon";

#[derive(Default)]
pub struct State {
    pub name: TextEdit,
    pub folder: TextEdit,
    /// Why what was typed cannot be used.
    pub wrong: Option<String>,
}

fn create(app: &mut App, _: &mut Tx) {
    let name = app.create.name.text.trim().to_owned();
    app.create.wrong = None;
    // Dungeon has the exact rules, and tells them in the terminal.
    if name.is_empty() {
        app.create.wrong = Some("Give it a name, such as work.".into());
        return;
    }
    match app.typed_folder(&app.create.folder.text) {
        Ok(folder) => {
            let args = [format!("--dungeon={name}"), "--".into(), folder];
            app.terminal(&args, None);
        }
        Err(wrong) => app.create.wrong = Some(wrong),
    }
}

pub fn view(app: &App, k: &Kit) -> El {
    let state = &app.create;
    let name = ui::field(k, "create-name", "Name", "work", &state.name, |app| {
        &mut app.create.name
    });
    let folder = ui::folder_field(app, k, "create-folder", &state.folder, |app| {
        &mut app.create.folder
    });
    let mut parts = vec![
        ui::prose(
            k,
            "A dungeon is a container for your coding agents. They see only the folders you \
             share with it, and it keeps their logins and sessions.",
        ),
        ui::section(
            k,
            "",
            [
                ui::item(
                    k,
                    "Name",
                    "What you want to call it.",
                    row().w(FIELD).child(name),
                ),
                ui::item(
                    k,
                    "First folder",
                    "Agents will edit your real files in it.",
                    folder.w(FIELD),
                ),
            ],
        ),
    ];
    if let Some(wrong) = &state.wrong {
        parts.push(ui::banner(k, "Something is missing", wrong, []).key("create-wrong"));
    }
    let go = ui::button("Go on in a terminal", Look::Main).on_press(create);
    let buttons = row().w_full().justify_end();
    parts.push(buttons.child(go.build(k).key("create-go")));
    ui::page(k, "create", parts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::{app, launched, runtime, says, show};
    use crate::fake::Fake;
    use crate::screens::Screen;

    #[test]
    fn it_needs_a_name_and_a_whole_folder_and_then_goes_on_in_a_terminal() {
        let mut runtime = runtime(app(Fake::new()));
        show(&mut runtime, Screen::Create);
        runtime.click("create-go");
        assert!(says(&runtime).contains("Give it a name"));
        runtime.update(|app, _| {
            app.create.name = TextEdit::new("play");
            app.create.folder = TextEdit::new("src/app");
        });
        runtime.click("create-go");
        assert!(launched(&runtime).is_empty());
        assert!(runtime.find("create-wrong").is_some());
        runtime.update(|app, _| app.create.folder = TextEdit::new("~/src/app"));
        runtime.click("create-go");
        let args = &launched(&runtime)[0].args;
        assert_eq!(args[..2], ["--dungeon=play", "--"]);
        assert!(std::path::Path::new(&args[2]).ends_with("src/app"));
    }
}
