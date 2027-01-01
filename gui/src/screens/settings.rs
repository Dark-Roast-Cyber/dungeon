//! Settings. Not made yet: it says how to do it in a terminal.

use rune::El;
use rune_kit::Kit;

use crate::app::App;
use crate::ui;

pub const TITLE: &str = "Settings";

/// Show the settings of the dungeon `name`. Not made yet: it shows the screen.
pub fn open_for(app: &mut App, _name: &str) {
    app.open(crate::screens::Screen::Settings);
}

pub fn view(_: &App, k: &Kit) -> El {
    let command = ui::copyable(k, "settings-command", "the command", "dungeon config edit");
    let how = ui::note(k, "For now, change them in one file in a terminal:");
    ui::empty(
        k,
        TITLE,
        "Your default agent, limits and shared folders will be here.",
        [how, command],
    )
}

#[cfg(test)]
mod tests {
    use crate::app::testing::{app, runtime, says, show};
    use crate::fake::Fake;
    use crate::screens::Screen;

    #[test]
    fn it_says_what_to_do_for_now() {
        let mut runtime = runtime(app(Fake::new()));
        show(&mut runtime, Screen::Settings);
        assert!(says(&runtime).contains("dungeon config edit"));
    }
}
