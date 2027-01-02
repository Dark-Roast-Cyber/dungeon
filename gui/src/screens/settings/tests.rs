use rune::{Key, Runtime, TextEdit};
use serde_json::{Value, json};

use super::state::{self, Of, Place};
use super::{BROKEN, FULL, open_for};
use crate::app::App;
use crate::app::testing::{app, launched, says, settle, show, tall};
use crate::cli::{End, Event, Kind, Problem};
use crate::fake::{Fake, LIST, Reply};
use crate::screens::Screen;

fn fake() -> Fake {
    Fake::new().answers("config --json", FULL)
}

/// On the settings for every dungeon, or for one.
fn on(fake: Fake, name: Option<&str>) -> Runtime<App> {
    let mut runtime = tall(app(fake), 2600.0);
    match name {
        Some(name) => runtime.update(|app, _| open_for(app, name)),
        None => show(&mut runtime, Screen::Settings),
    }
    settle(&mut runtime);
    runtime
}

/// The commands that change something, since the last time.
fn changes(runtime: &Runtime<App>) -> Vec<String> {
    let ran = runtime.state.fake().ran();
    let reads = |args: &String| args.ends_with("--json");
    ran.into_iter().filter(|args| !reads(args)).collect()
}

fn press(runtime: &mut Runtime<App>, key: &str) {
    runtime.click(key);
    settle(runtime);
}

/// Put the focus in a field and replace its text, as a user does.
fn write(runtime: &mut Runtime<App>, key: &str, text: &str) {
    press(runtime, key);
    let place = Place::new(
        &runtime.state,
        runtime.state.settings.of.clone(),
        key.trim_start_matches("set-")
            .trim_start_matches("add-")
            .trim_end_matches("-field"),
    );
    runtime.update(|app, _| {
        let field = app.settings.fields.get_mut(&place.unwrap()).unwrap();
        field.edit.anchor = 0;
        field.edit.focus = field.edit.text.len();
    });
    runtime.paste(text);
    settle(runtime);
}

/// `FULL` with another value in the general settings.
fn with(key: &str, value: Value) -> String {
    let mut config: Value = serde_json::from_str(FULL).unwrap();
    for setting in config["settings"].as_array_mut().unwrap() {
        if setting["key"] == key {
            setting["value"] = value.clone();
            setting["effective"] = value.clone();
        }
    }
    config.to_string()
}

fn value(runtime: &Runtime<App>, key: &str) -> Value {
    let app = &runtime.state;
    let place = Place::new(app, app.settings.of.clone(), key).unwrap();
    app.settings.value(&place)
}

/// What a screen reader says of it.
fn label(runtime: &Runtime<App>, key: &str) -> String {
    let elements = runtime.elements().into_iter();
    let mut named = elements.filter(|element| element.key.as_deref() == Some(key));
    let label = named.find_map(|element| element.label);
    label.expect("it is shown, with a label")
}

fn end(runtime: &mut Runtime<App>, code: i32) {
    let (code, remote) = (Some(code), false);
    runtime.update(|app, _| state::receive(app, Event::Ended(End { code, remote })));
    settle(runtime);
}

#[test]
fn every_type_has_a_control_that_runs_one_exact_command() {
    let mut runtime = on(fake(), None);
    press(&mut runtime, "set-keep_running");
    press(&mut runtime, "set-network.internet");
    press(&mut runtime, "set-network.local_network");
    press(&mut runtime, "set-agents-codex");
    press(&mut runtime, "set-agents-opencode");
    write(&mut runtime, "set-limits.pids_limit", " 4096 ");
    assert_eq!(changes(&runtime).len(), 5, "a key press saves nothing");
    runtime.key(Key::Enter.into());
    settle(&mut runtime);
    // The next one saves when it loses the focus, to the next control.
    write(&mut runtime, "set-image", "-localhost/mine:1");
    assert!(runtime.find("add-network.block-field").is_none());
    press(&mut runtime, "more-network.block");
    write(
        &mut runtime,
        "add-network.block-field",
        "203.0.113.0/24, 198.51.100.7",
    );
    press(&mut runtime, "add-network.block");
    assert!(runtime.find("add-network.block-field").is_none());
    press(&mut runtime, "remove-network.allow-192.168.1.50");
    press(&mut runtime, "unset-agent");
    assert_eq!(
        changes(&runtime),
        [
            "config set keep_running on",
            "config set network.internet off",
            "config set network.local_network on",
            "config set agents --add=codex",
            "config set agents --remove=opencode",
            "config set limits.pids_limit -- 4096",
            "config set image -- -localhost/mine:1",
            "config set network.block --add=203.0.113.0/24 --add=198.51.100.7",
            "config set network.allow --remove=192.168.1.50",
            "config unset agent",
        ]
    );
}

#[test]
fn a_choice_offers_what_there_is() {
    let mut runtime = on(fake(), None);
    press(&mut runtime, "set-agent-trigger");
    let shown = says(&runtime);
    assert!(
        shown.contains("OpenCode") && shown.contains("Codex"),
        "{shown}"
    );
    runtime.key(Key::Down.into());
    runtime.key(Key::Enter.into());
    settle(&mut runtime);
    press(&mut runtime, "set-default_dungeon-trigger");
    runtime.key(Key::Up.into());
    runtime.key(Key::Enter.into());
    settle(&mut runtime);
    let wanted = [
        "config set agent -- codex",
        "config set default_dungeon -- scratch",
    ];
    assert_eq!(changes(&runtime), wanted);
}

#[test]
fn one_dungeon_shows_what_it_inherits_and_what_is_its_own() {
    let mut runtime = on(fake(), Some("work"));
    let shown = says(&runtime);
    // Its own, over the general one.
    let label = label(&runtime, "unset-network.local_network");
    assert_eq!(label, "Reset Devices near you. As for every dungeon: off");
    let processes = self::label(&runtime, "unset-limits.pids_limit");
    assert_eq!(
        processes,
        "Reset Most processes. As for every dungeon: Engine's own"
    );
    assert!(runtime.find("unset-network.localhost").is_none());
    assert!(
        shown.contains("10.0.0.0/8") && shown.contains("192.168.1.50"),
        "{shown}"
    );
    assert!(shown.contains("For every dungeon"), "{shown}");
    assert!(runtime.find("remove-network.allow-10.0.0.0/8").is_some());
    assert!(runtime.find("remove-network.allow-192.168.1.50").is_none());
    // Only what one dungeon can have.
    for key in [
        "set-agent-trigger",
        "boot-on",
        "folder-open",
        "completion",
        "edit-file",
        "unset-limits.git_guard",
    ] {
        assert!(runtime.find(key).is_none(), "{key}");
    }
    press(&mut runtime, "set-limits.git_guard");
    press(&mut runtime, "unset-network.local_network");
    write(&mut runtime, "set-limits.pids_limit", "");
    runtime.key(Key::Enter.into());
    settle(&mut runtime);
    assert_eq!(
        changes(&runtime),
        [
            "--dungeon=work config set limits.git_guard on",
            "--dungeon=work config unset network.local_network",
            "--dungeon=work config unset limits.pids_limit",
        ]
    );
}

#[test]
fn the_top_chooses_whose_settings_these_are() {
    let mut runtime = on(fake(), None);
    press(&mut runtime, "settings-for-trigger");
    runtime.key(Key::Down.into());
    runtime.key(Key::Enter.into());
    settle(&mut runtime);
    assert_eq!(runtime.state.settings.of, Of::Dungeon("scratch".into()));
    assert_eq!(value(&runtime, "network.local_network"), json!(false));
    // One that is deleted meanwhile.
    runtime.update(|app, _| open_for(app, "gone"));
    settle(&mut runtime);
    assert_eq!(runtime.state.settings.of, Of::Dungeon("gone".into()));
    assert!(says(&runtime).contains("This dungeon is gone."));
    // Nothing here changes a setting, and above all not one of every dungeon.
    assert!(runtime.find("set-network.localhost").is_none());
    press(&mut runtime, "settings-for-trigger");
    runtime.key(Key::Up.into());
    runtime.key(Key::Enter.into());
    settle(&mut runtime);
    assert_eq!(runtime.state.settings.of, Of::Every);
}

#[test]
fn a_change_that_fails_without_an_error_shows_its_output_as_output() {
    let output = vec![Reply::Line("dungeon: not from Dungeon".into())];
    let mut runtime = on(fake().on("set", output, 1), None);
    press(&mut runtime, "set-keep_running");
    settle(&mut runtime);
    let shown = says(&runtime);
    assert!(shown.contains("Dungeon did not say why."), "{shown}");
    assert!(shown.contains("Output:\ndungeon: not from"), "{shown}");
}

#[test]
fn a_toggle_shows_its_new_value_at_once_and_goes_back_if_it_is_refused() {
    let mut runtime = on(fake().on("set", vec![Reply::Hang], 0), None);
    press(&mut runtime, "set-keep_running");
    assert_eq!(value(&runtime, "keep_running"), json!(true));
    runtime.update(|app, _| {
        state::receive(app, Event::Error("the disk is full".into()));
    });
    end(&mut runtime, 1);
    assert_eq!(value(&runtime, "keep_running"), json!(false));
    assert!(runtime.find("error-keep_running").is_some());
    assert!(says(&runtime).contains("The disk is full"));
    // Another try takes the error away.
    press(&mut runtime, "set-keep_running");
    assert!(runtime.find("error-keep_running").is_none());
}

#[test]
fn quick_changes_run_one_after_the_other_and_the_last_one_stays() {
    let mut runtime = on(fake().on("set", vec![Reply::Hang], 0), None);
    let reads = |runtime: &Runtime<App>| runtime.state.fake().count("config --json");
    let before = reads(&runtime);
    for _ in 0..3 {
        // Without a frame between them.
        runtime.click("set-keep_running");
    }
    runtime.click("set-network.localhost");
    let (on, off) = ("config set keep_running on", "config set keep_running off");
    assert_eq!(changes(&runtime), [on]);
    assert_eq!(value(&runtime, "keep_running"), json!(true));
    // The list is read meanwhile, and that must not bring old values back.
    runtime.update(|app, _| app.changed());
    settle(&mut runtime);
    assert_eq!(reads(&runtime), before);
    end(&mut runtime, 0);
    assert_eq!(changes(&runtime), [on, off]);
    // One that fails counts for nothing if the user has changed it again.
    end(&mut runtime, 1);
    assert_eq!(changes(&runtime), [on, off, on]);
    end(&mut runtime, 0);
    assert_eq!(value(&runtime, "keep_running"), json!(true));
    assert_eq!(value(&runtime, "network.localhost"), json!(false));
    assert!(runtime.find("error-keep_running").is_none());
    assert_eq!(reads(&runtime), before);
    // What Dungeon says in the end is what counts.
    runtime
        .state
        .fake()
        .set_answer("config --json", &with("keep_running", json!(true)));
    end(&mut runtime, 0);
    assert!(reads(&runtime) > before);
    assert_eq!(value(&runtime, "keep_running"), json!(true));
    assert_eq!(value(&runtime, "network.localhost"), json!(true));
}

#[test]
fn a_refused_field_keeps_what_was_typed_and_is_not_tried_again_by_leaving_it() {
    let refusal = vec![Reply::Error("pids_limit must be at least 64".into())];
    let mut runtime = on(fake().on("set", refusal, 1), None);
    write(&mut runtime, "set-limits.pids_limit", "10");
    runtime.key(Key::Enter.into());
    settle(&mut runtime);
    press(&mut runtime, "set-image");
    assert_eq!(changes(&runtime), ["config set limits.pids_limit -- 10"]);
    let place = Place::new(&runtime.state, Of::Every, "limits.pids_limit").unwrap();
    assert_eq!(runtime.state.settings.fields[&place].edit.text, "10");
    assert!(says(&runtime).contains("pids_limit must be at least 64"));
    // Going back to what was there is no change, and no longer an error.
    write(&mut runtime, "set-limits.pids_limit", "");
    runtime.key(Key::Enter.into());
    settle(&mut runtime);
    runtime.update(|app, _| {
        app.settings.fields.get_mut(&place).unwrap().edit = TextEdit::new("");
        state::save(app, &place, true);
    });
    settle(&mut runtime);
    assert_eq!(changes(&runtime).len(), 1);
    assert!(runtime.find("error-limits.pids_limit").is_none());
}

#[test]
fn a_refused_address_can_be_corrected() {
    let refusal = vec![Reply::Error("use an address".into())];
    let mut runtime = on(fake().on("set", refusal, 1), None);
    press(&mut runtime, "more-network.allow");
    write(&mut runtime, "add-network.allow-field", "example.com");
    runtime.key(Key::Enter.into());
    settle(&mut runtime);
    assert_eq!(
        changes(&runtime),
        ["config set network.allow --add=example.com"]
    );
    assert!(runtime.find("entry-network.allow-example.com").is_none());
    let place = Place::new(&runtime.state, Of::Every, "network.allow").unwrap();
    assert_eq!(
        runtime.state.settings.fields[&place].edit.text,
        "example.com"
    );
    assert!(says(&runtime).contains("Use an address"));
    press(&mut runtime, "add-network.allow-cancel");
    assert!(runtime.find("error-network.allow").is_none());
    assert!(runtime.find("add-network.allow-field").is_none());
    assert_eq!(changes(&runtime).len(), 1);
}

#[test]
fn what_is_typed_survives_reading_again() {
    let mut runtime = on(fake(), None);
    write(&mut runtime, "set-image", "localhost/mi");
    runtime.update(|app, _| app.changed());
    settle(&mut runtime);
    let place = Place::new(&runtime.state, Of::Every, "image").unwrap();
    assert_eq!(
        runtime.state.settings.fields[&place].edit.text,
        "localhost/mi"
    );
    assert!(changes(&runtime).is_empty());
}

#[test]
fn leaving_the_screen_saves_what_was_typed() {
    let mut runtime = on(fake(), None);
    write(&mut runtime, "set-image", "localhost/mine:1");
    press(&mut runtime, "screen-updates");
    assert_eq!(changes(&runtime), ["config set image -- localhost/mine:1"]);
}

#[test]
fn a_change_for_a_restart_offers_it_for_each_dungeon_that_runs() {
    let both = LIST.replace(
        r#""state":"stopped","restart_needed":false"#,
        r#""state":"running","restart_needed":true"#,
    );
    let mut runtime = on(fake().lists(Ok(&both)), None);
    assert!(
        runtime.find("restart-work").is_none(),
        "nothing has changed"
    );
    press(&mut runtime, "set-keep_running");
    assert!(
        runtime.find("restart-work").is_none(),
        "this needs no restart"
    );
    let off = with("network.internet", json!(false));
    runtime.state.fake().set_answer("config --json", &off);
    press(&mut runtime, "set-network.internet");
    let shown = says(&runtime);
    assert!(
        shown.contains("2 running dungeons need a restart"),
        "{shown}"
    );
    assert!(
        shown.contains("agents cannot reach their models"),
        "{shown}"
    );
    runtime.state.fake().set_list(Ok(LIST));
    press(&mut runtime, "restart-scratch");
    assert_eq!(
        changes(&runtime).last().unwrap(),
        "--dungeon=scratch reload"
    );
    let shown = says(&runtime);
    assert!(shown.contains("Restarted scratch."), "{shown}");
    assert!(
        shown.contains("1 running dungeon needs a restart"),
        "{shown}"
    );
}

#[test]
fn a_mistake_in_the_file_is_told_and_nothing_can_be_changed() {
    let mut runtime = on(fake(), None);
    runtime.state.fake().set_answer("config --json", BROKEN);
    runtime.update(|app, _| app.changed());
    settle(&mut runtime);
    let shown = says(&runtime);
    assert!(
        shown.contains("Your settings file has a mistake"),
        "{shown}"
    );
    assert!(shown.contains("internt = false"), "{shown}");
    // What was there before is still to be seen.
    assert_eq!(value(&runtime, "network.local_network"), json!(false));
    for key in [
        "set-keep_running",
        "set-agents-codex",
        "unset-agent",
        "set-agent-trigger",
    ] {
        press(&mut runtime, key);
    }
    assert!(changes(&runtime).is_empty());
    press(&mut runtime, "correct");
    assert_eq!(launched(&runtime)[0].args, ["config", "edit"]);
    // From the start, without values from before.
    let first = on(Fake::new().answers("config --json", BROKEN), None);
    assert!(first.find("correct").is_some() && first.find("set-keep_running").is_some());
}

#[test]
fn an_older_dungeon_has_to_be_updated() {
    let old = Fake::new().refuses("config --json", Problem::TooOld);
    let mut runtime = on(old, None);
    let shown = says(&runtime);
    assert!(
        shown.contains("needs a newer Dungeon") && shown.contains("Dark-Roast-Cyber/dungeon/"),
        "{shown}"
    );
    runtime.state.fake().set_answer("config --json", FULL);
    press(&mut runtime, "try-again");
    assert!(runtime.find("set-keep_running").is_some());
}

#[test]
fn everything_one_dungeon_can_reach_goes_back_at_once() {
    let mut runtime = on(fake(), Some("work"));
    press(&mut runtime, "unset-all-network");
    // Not its limits, and nothing that it does not have.
    let wanted = [
        "--dungeon=work config unset network.local_network",
        "--dungeon=work config unset network.allow",
    ];
    assert_eq!(changes(&runtime), wanted);
    // There is no such button for what is set for all.
    let runtime = on(fake(), None);
    assert!(runtime.find("unset-all-network").is_none());
}

#[test]
fn a_switch_at_its_default_has_nothing_to_go_back_to() {
    let on_again = with("network.local_network", json!(true));
    let runtime = on(Fake::new().answers("config --json", &on_again), None);
    assert!(runtime.find("unset-network.local_network").is_none());
    let runtime = on(fake(), None);
    let label = label(&runtime, "unset-network.local_network");
    assert_eq!(label, "Reset Devices near you. Back to the default: on");
}

#[test]
fn folders_are_listed_and_can_be_taken_out() {
    let mut runtime = on(fake(), None);
    let shown = says(&runtime);
    assert!(shown.contains("Dungeon work · Opens Codex"), "{shown}");
    press(&mut runtime, "forget-/home/me/src/api");
    assert_eq!(
        changes(&runtime),
        [
            "config unset --folder=/home/me/src/api agent",
            "config unset --folder=/home/me/src/api dungeon",
        ]
    );
}

#[test]
fn a_folder_has_settings_of_its_own() {
    let mut runtime = on(fake(), None);
    press(&mut runtime, "change-/home/me/src/api");
    let at = Of::Folder("/home/me/src/api".into());
    assert_eq!(runtime.state.settings.of, at);
    assert_eq!(value(&runtime, "agent"), json!("codex"));
    assert_eq!(value(&runtime, "default_dungeon"), json!("work"));
    // What every folder gets cannot be taken out here.
    press(&mut runtime, "set-agents-opencode");
    press(&mut runtime, "set-agents-claude");
    press(&mut runtime, "set-default_dungeon-trigger");
    runtime.key(Key::Up.into());
    runtime.key(Key::Enter.into());
    settle(&mut runtime);
    write(&mut runtime, "set-image", "localhost/api:1");
    runtime.key(Key::Enter.into());
    settle(&mut runtime);
    press(&mut runtime, "unset-agent");
    for key in ["set-network.internet", "boot-on", "folder-open"] {
        assert!(runtime.find(key).is_none(), "{key}");
    }
    let wanted = [
        "config set --folder=/home/me/src/api agents --add=claude",
        "config set --folder=/home/me/src/api dungeon -- scratch",
        "config set --folder=/home/me/src/api image -- localhost/api:1",
        "config unset --folder=/home/me/src/api agent",
    ];
    assert_eq!(changes(&runtime), wanted);
}

#[test]
fn another_folder_is_chosen_and_stays_when_dungeon_calls_it_something_else() {
    let mut runtime = on(fake(), None);
    press(&mut runtime, "folder-open");
    runtime.update(|app, _| app.settings.folder.typed = TextEdit::new("src/new"));
    settle(&mut runtime);
    press(&mut runtime, "new-folder-go");
    assert_eq!(runtime.state.settings.of, Of::Every);
    assert!(says(&runtime).contains("starting with / or ~/"));
    runtime.update(|app, _| app.settings.folder.typed = TextEdit::new("/link/new"));
    settle(&mut runtime);
    press(&mut runtime, "new-folder-go");
    assert_eq!(runtime.state.settings.of, Of::Folder("/link/new".into()));
    assert!(changes(&runtime).is_empty(), "nothing is set yet");
    // A folder that someone else adds meanwhile is not this one.
    let other = with_folder("/other", json!({"agent": "codex"}));
    runtime.state.fake().set_answer("config --json", &other);
    runtime.update(|app, _| app.changed());
    settle(&mut runtime);
    assert_eq!(runtime.state.settings.of, Of::Folder("/link/new".into()));
    runtime.state.fake().set_answer("config --json", FULL);
    runtime.update(|app, _| app.changed());
    settle(&mut runtime);
    let real = with_folder("/real/new", json!({"agents": ["codex"]}));
    runtime.state.fake().set_answer("config --json", &real);
    press(&mut runtime, "set-agents-codex");
    let wanted = ["config set --folder=/link/new agents --add=codex"];
    assert_eq!(changes(&runtime), wanted);
    assert_eq!(runtime.state.settings.of, Of::Folder("/real/new".into()));
}

/// `FULL` with what `path` has of its own.
fn with_folder(path: &str, own: Value) -> String {
    let mut config: Value = serde_json::from_str(FULL).unwrap();
    let folders = config["folders"].as_array_mut().unwrap();
    folders.retain(|folder| folder["path"] != path);
    folders.push(json!({"key": path, "path": path, "own": own}));
    config.to_string()
}

fn type_folder(runtime: &mut Runtime<App>, typed: &str) {
    press(runtime, "folder-open");
    runtime.update(|app, _| app.settings.folder.typed = TextEdit::new(typed));
    settle(runtime);
    press(runtime, "new-folder-go");
}

#[test]
fn a_folder_that_has_settings_is_known_in_every_spelling() {
    for typed in ["/home/me/src/api/", "/home/me//src/./api", " ~/src/api/ "] {
        let mut runtime = on(fake(), None);
        type_folder(&mut runtime, typed);
        let at = Of::Folder("/home/me/src/api".into());
        assert_eq!(runtime.state.settings.of, at, "{typed}");
        assert_eq!(value(&runtime, "agent"), json!("codex"), "{typed}");
    }
}

#[test]
fn a_link_to_a_folder_with_settings_leads_to_it_once_something_is_set() {
    let mut runtime = on(fake(), None);
    type_folder(&mut runtime, "/link");
    // One more agent than before, which the link did not show.
    let own = json!({"agent": "codex", "agents": ["claude", "opencode"]});
    let real = with_folder("/home/me/src/api", own);
    runtime.state.fake().set_answer("config --json", &real);
    press(&mut runtime, "set-agents-claude");
    let at = Of::Folder("/home/me/src/api".into());
    assert_eq!(runtime.state.settings.of, at);
    // The same when it had this already.
    runtime.update(|app, _| state::choose(app, Of::Folder("/link".into())));
    settle(&mut runtime);
    press(&mut runtime, "set-agents-claude");
    assert_eq!(runtime.state.settings.of, at);
}

fn elsewhere(runtime: &mut Runtime<App>) {
    runtime.update(|app, _| {
        let host = crate::computers::Host::new("me@box").unwrap();
        app.computers.add(host).unwrap();
        app.computer_changed();
        app.open(Screen::Settings);
    });
    settle(runtime);
}

#[test]
fn another_computer_is_called_by_its_name() {
    let mut runtime = on(fake(), None);
    elsewhere(&mut runtime);
    let shown = says(&runtime);
    for words in [
        "Servers on me@box",
        "Protect me@box's kernel",
        "For terminals on me@box, not here.",
    ] {
        assert!(shown.contains(words), "{words}: {shown}");
    }
    assert!(!shown.contains("on this computer"), "{shown}");
    // Its home is not known here, but what the file says is.
    type_folder(&mut runtime, "~/src/api/");
    let at = Of::Folder("/home/me/src/api".into());
    assert_eq!(runtime.state.settings.of, at);
    runtime.update(|app, _| state::choose(app, Of::Every));
    settle(&mut runtime);
    type_folder(&mut runtime, "~/src/new");
    let label = runtime.elements().into_iter();
    let mut label = label.filter_map(|element| element.text);
    assert!(label.any(|text| text == "~/src/new"));
}

#[test]
fn a_line_below_a_title_does_not_repeat_it() {
    let runtime = on(fake(), None);
    let shown = says(&runtime);
    for twice in [
        "Devices near you:",
        "computer. Those",
        "asks the first time",
    ] {
        assert!(!shown.contains(twice), "{twice}: {shown}");
    }
    assert!(shown.contains("Private, VPN (Tailscale)"), "{shown}");
}

#[test]
fn start_at_boot_shows_what_dungeon_says_it_runs_and_says_when_it_is_on() {
    let script = vec![
        Reply::Line("This runs:".into()),
        Reply::Line("  loginctl enable-linger".into()),
        Reply::Ask(Kind::Confirm, "turn it on"),
        Reply::Error("cancelled; nothing changed".into()),
    ];
    let mut runtime = on(fake().on("boot", script, 0), None);
    press(&mut runtime, "boot-on");
    assert_eq!(changes(&runtime), ["config boot"]);
    let shown = says(&runtime);
    assert!(shown.contains("loginctl enable-linger"), "{shown}");
    press(&mut runtime, "question-refuse");
    assert!(says(&runtime).contains("nothing changed"));
    for (boot, says_so) in [
        (
            json!({"on": true, "commands": []}),
            "For dungeons you leave running.",
        ),
        (
            json!({"on": null, "commands": []}),
            "container engine decides",
        ),
    ] {
        let mut config: Value = serde_json::from_str(FULL).unwrap();
        config["boot"] = boot;
        runtime
            .state
            .fake()
            .set_answer("config --json", &config.to_string());
        runtime.update(|app, _| app.changed());
        settle(&mut runtime);
        assert!(runtime.find("boot-on").is_none());
        assert!(says(&runtime).contains(says_so));
    }
}

#[cfg(not(windows))]
#[test]
fn the_file_opens_in_a_terminal_and_dungeon_asks_before_tab_completion() {
    let ask = vec![Reply::Ask(Kind::Confirm, "set it up")];
    let mut runtime = on(fake().on("completion", ask, 0), None);
    assert!(says(&runtime).contains("/home/me/.config/dungeon/config.toml"));
    press(&mut runtime, "edit-file");
    press(&mut runtime, "completion");
    let launched = launched(&runtime).iter();
    let launched: Vec<String> = launched.map(|one| format!("{:?}", one.args)).collect();
    assert_eq!(launched, [r#"["config", "edit"]"#]);
    settle(&mut runtime);
    assert!(says(&runtime).contains("Set up tab completion on this computer?"));
    runtime.click("question-agree");
    settle(&mut runtime);
    assert!(says(&runtime).contains("Tab completion is set up."));
    assert_eq!(changes(&runtime), ["completion install"]);
}

/// There it only prints what to do, and the window closes at once.
#[cfg(windows)]
#[test]
fn the_file_opens_in_a_terminal_and_tab_completion_is_a_command_to_copy() {
    let mut runtime = on(fake(), None);
    press(&mut runtime, "edit-file");
    assert_eq!(launched(&runtime)[0].args, ["config", "edit"]);
    assert!(runtime.find("completion").is_none());
    assert!(says(&runtime).contains("dungeon completion install"));
}

#[test]
fn a_new_setting_appears_by_itself() {
    let mut config: Value = serde_json::from_str(FULL).unwrap();
    let settings = config["settings"].as_array_mut().unwrap();
    let mut new = settings[2].clone();
    new["key"] = json!("display.sound");
    new["title"] = json!("Sounds");
    let mut odd = new.clone();
    (odd["key"], odd["type"]) = (json!("display.color"), json!("color"));
    settings.extend([new, odd]);
    let mut runtime = on(
        Fake::new().answers("config --json", &config.to_string()),
        None,
    );
    let shown = says(&runtime);
    assert!(
        shown.contains("Display") && shown.contains("older than this setting"),
        "{shown}"
    );
    press(&mut runtime, "set-display.sound");
    assert_eq!(changes(&runtime), ["config set display.sound on"]);
}

#[test]
fn changes_that_wait_go_to_the_computer_they_were_made_for() {
    let mut runtime = on(fake().on("set", vec![Reply::Hang], 0), None);
    runtime.click("set-keep_running");
    runtime.click("set-network.internet");
    elsewhere(&mut runtime);
    assert_eq!(value(&runtime, "keep_running"), json!(false));
    end(&mut runtime, 0);
    assert_eq!(changes(&runtime).len(), 2);
    assert!(runtime.state.settings.working().is_some());
    end(&mut runtime, 0);
    assert!(runtime.state.settings.working().is_none() && !runtime.state.settings.restart);
}

/// Sets and unsets everything with a real `dungeon`, in a home of its own:
/// `DUNGEON=../target/debug/dungeon cargo test -- --ignored real_dungeon`
#[cfg(unix)]
#[test]
#[ignore = "needs a dungeon program in $DUNGEON"]
fn the_real_dungeon_takes_every_change_and_gives_the_file_back() {
    use crate::cli::{Cli, quote};
    use std::time::{Duration, Instant};

    let program = std::env::var("DUNGEON").expect("$DUNGEON is a dungeon program");
    let program = std::path::absolute(program).unwrap();
    let home = tempfile::tempdir().unwrap();
    let folder = home.path().join("src");
    std::fs::create_dir(&folder).unwrap();
    let place = quote(&home.path().to_string_lossy());
    let body = format!(
        "HOME={place} XDG_CONFIG_HOME={place}/.config\nexport HOME XDG_CONFIG_HOME\nexec {} \"$@\"",
        quote(&program.to_string_lossy())
    );
    let script = crate::fake::script(home.path(), "dungeon", &body);
    let mut app = app(Fake::new());
    app.cli = Some(Cli::Here(script));
    let mut runtime = tall(app, 1000.0);
    fn until(runtime: &mut Runtime<App>, what: &str, done: impl Fn(&App) -> bool) {
        let start = Instant::now();
        while !done(&runtime.state) {
            assert!(start.elapsed() < Duration::from_secs(60), "{what}");
            std::thread::sleep(Duration::from_millis(5));
            runtime.frame(0.01);
        }
    }
    // Only `config --json` has a file, so this is what Dungeon says and not what we hope.
    fn read(runtime: &mut Runtime<App>, what: &str) {
        until(runtime, what, |app| app.settings.working().is_none());
        runtime.update(|app, _| {
            app.settings.shown = None;
            state::load(app);
        });
        until(runtime, what, |app| app.settings.shown.is_some());
    }
    show(&mut runtime, Screen::Settings);
    read(&mut runtime, "the first time");
    let file = home.path().join(".config/dungeon/config.toml");
    let path = folder.to_string_lossy().into_owned();
    let mut tried = 0;
    for of in [Of::Every, Of::Dungeon("work".into()), Of::Folder(path)] {
        runtime.update(|app, _| app.settings.of = of.clone());
        let settings = runtime.state.settings.settings();
        let keys = settings.map(|setting| (setting.key.clone(), setting.kind));
        let keys: Vec<_> = keys.collect();
        for (key, kind) in keys {
            let shown = match (&of, key.as_str()) {
                (Of::Folder(_), "default_dungeon") => "dungeon",
                (_, key) => key,
            };
            let at = Place::new(&runtime.state, of.clone(), shown).unwrap();
            let what = format!("{at:?}");
            let before = std::fs::read_to_string(&file).unwrap_or_default();
            let put = at.clone();
            let entry = |text: &str| vec![text.to_owned()];
            let want = match kind {
                state::Kind::Bool => {
                    let want = json!(runtime.state.settings.value(&at) != json!(true));
                    runtime.update(|app, _| state::flip(app, put));
                    want
                }
                state::Kind::Choices | state::Kind::Addresses => {
                    let [one, two] = match kind {
                        state::Kind::Choices => ["claude", "codex"],
                        _ => ["10.0.0.0/8", "192.168.7.7"],
                    };
                    runtime.update(|app, _| {
                        state::edit(app, put.clone(), &entry(one), &[]);
                        state::edit(app, put.clone(), &entry(two), &[]);
                        state::edit(app, put, &[], &entry(one));
                    });
                    json!([two])
                }
                state::Kind::Number => {
                    runtime.update(|app, _| state::set(app, put, "4096", json!(4096)));
                    json!(4096)
                }
                _ => {
                    runtime.update(|app, _| state::set(app, put, "codex", json!("codex")));
                    json!("codex")
                }
            };
            read(&mut runtime, &what);
            let refused: Vec<_> = runtime.state.settings.refused.values().collect();
            assert!(refused.is_empty(), "{what}: {}", refused[0].text);
            assert_eq!(runtime.state.settings.own(&at), Some(want), "{what}");
            runtime.update(|app, _| state::unset(app, at.clone()));
            read(&mut runtime, &what);
            assert_eq!(runtime.state.settings.own(&at), None, "{what}");
            let after = std::fs::read_to_string(&file).unwrap_or_default();
            assert!(before.is_empty() || before == after, "{what}: {after}");
            tried += 1;
        }
    }
    assert_eq!(tried, 14 + 8 + 4);
    // A folder reached through a link goes by its real name from then on.
    let link = home.path().join("link");
    std::os::unix::fs::symlink(&folder, &link).unwrap();
    runtime.update(|app, _| state::choose(app, Of::Folder(link.to_string_lossy().into())));
    let at = Place::new(&runtime.state, runtime.state.settings.of.clone(), "agent").unwrap();
    runtime.update(|app, _| state::set(app, at, "codex", json!("codex")));
    read(&mut runtime, "a link");
    let real = folder
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert_eq!(runtime.state.settings.of, Of::Folder(real));
    // What looks like an option is a value, and refused as one.
    let at = Place::new(&runtime.state, Of::Every, "image").unwrap();
    runtime.update(|app, _| state::set(app, at.clone(), "--help", json!("--help")));
    read(&mut runtime, "an option");
    let text = &runtime.state.settings.refused[&at].text;
    assert!(text.contains("Invalid image"), "{text}");
}
