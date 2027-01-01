//! Updates. Not made yet: it says how to do it in a terminal.

use rune::El;
use rune_kit::Kit;

use crate::app::App;
use crate::ui;

pub const TITLE: &str = "Updates";

pub fn view(_: &App, k: &Kit) -> El {
    let command = ui::copyable(k, "updates-command", "the command", "dungeon update");
    let how = ui::note(k, "For now, update a dungeon in a terminal:");
    ui::empty(
        k,
        TITLE,
        "New versions of Dungeon, agents and system images will be here.",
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
        show(&mut runtime, Screen::Updates);
        assert!(says(&runtime).contains("dungeon update"));
    }
}
