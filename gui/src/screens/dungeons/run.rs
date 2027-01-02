//! Running something else in a dungeon: a command, a folder in VS Code, and a web app that is
//! previewed on this computer.

use rune::{El, TextEdit, Tx, col, row};
use rune_kit::{Kit, Menu, MenuItem, TextInput};

use super::{facts, folders, task};
use crate::app::App;
use crate::dungeon::{self, Dungeon, Folder};
use crate::job::{self, Task, Then};
use crate::look::{GAP, NEAR, TIGHT};
use crate::ui::{self, Look};

/// The menu below the folders. Those of folders are named by [`folders::id`].
const MENU: &str = "run";

/// What is asked before something runs.
#[derive(Default)]
pub struct Form {
    /// None while it is closed.
    what: Option<What>,
    command: TextEdit,
    /// Where the command runs. Without one, where a shell opens.
    folder: Option<Folder>,
    port: TextEdit,
    /// On this computer. Empty for the same.
    here: TextEdit,
    /// The preview was opened at this port.
    opened: Option<u16>,
    wrong: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum What {
    Command,
    Preview,
}

impl Form {
    /// Without a dungeon that runs there is nothing to preview.
    pub fn is_open(&self, dungeon: &Dungeon) -> bool {
        match self.what {
            Some(What::Preview) => dungeon.is_running(),
            what => what.is_some(),
        }
    }
}

/// Ask for a command to run in `folder`.
pub fn ask(app: &mut App, folder: Option<&Folder>, tx: &mut Tx) {
    open(app, What::Command, tx);
    app.dungeons.page.run.folder = folder.cloned();
}

/// Ask which port to preview.
pub fn ask_port(app: &mut App, tx: &mut Tx) {
    open(app, What::Preview, tx);
}

fn open(app: &mut App, what: What, tx: &mut Tx) {
    app.dungeons.page.form = folders::Form::default();
    app.dungeons.page.run = Form {
        what: Some(what),
        ..Form::default()
    };
    let field = match what {
        What::Command => "run-command",
        What::Preview => "preview-port",
    };
    tx.focus(field, true);
    tx.scroll_into_view(field);
}

/// It starts the dungeon if needed, and VS Code takes a while, so it is a job.
pub fn open_in_code(app: &mut App, name: &str, folder: &Folder, shown: &str, tx: &mut Tx) {
    let dungeon = app.list.iter().find(|dungeon| dungeon.name == name);
    let known = dungeon.and_then(|dungeon| facts::of_folder(app, dungeon, folder));
    let Some(inside) = known.and_then(|known| known.inside.clone()) else {
        return;
    };
    let task = Task {
        asks: format!("Open {shown} in VS Code?"),
        doing: format!("Opening {shown} in VS Code"),
        done: format!("VS Code opens {shown}."),
        ..task(name, &["code", "--", &inside], [""; 3])
    };
    let then = Then {
        about: "If it cannot connect, set it up once: see Connect, above.",
        ..Then::default()
    };
    job::start_then(app, task, then, tx);
}

/// The shell that `dungeon shell` opens reads what was typed, so that it means what it does
/// there: quotes, pipes and the programs it finds.
fn run(app: &mut App, name: &str, tx: &mut Tx) {
    // Enter comes here too.
    if job::is_working(app, name) {
        return;
    }
    let Some(dungeon) = app.list.iter().find(|dungeon| dungeon.name == name) else {
        return;
    };
    let form = &app.dungeons.page.run;
    let typed = form.command.text.trim().to_owned();
    let first = typed.split_whitespace().next();
    let agents = facts::of(app, dungeon).map(|facts| facts.agents.iter());
    let missing =
        |agent: &&facts::Agent| Some(&*agent.agent) == first && agent.installed == Some(false);
    let wrong = match agents.and_then(|mut agents| agents.find(missing)) {
        _ if typed.is_empty() => Some("Type a command.".to_owned()),
        // The shell would only say that it is not found.
        Some(agent) => {
            let agent = dungeon::agent(&agent.agent);
            let why = "is not installed in this dungeon. Install it under Agents, above.";
            Some(format!("{agent} {why}"))
        }
        None => None,
    };
    if wrong.is_some() {
        app.dungeons.page.run.wrong = wrong;
        return;
    }
    let folder = form.folder.as_ref();
    let place = folder.map(|folder| facts::place(app, dungeon, folder));
    let dungeon = format!("--dungeon={name}");
    // It can start with a dash.
    let args = [&dungeon, "exec", "--", "bash", "-lc", "--", &typed];
    let args = args.map(ToString::to_string);
    app.terminal_to_read(&args, place.as_deref());
    close(app, tx);
}

/// Put the focus where the form was opened: what is next to it can be "Apply changes…".
fn close(app: &mut App, tx: &mut Tx) {
    app.dungeons.page.run = Form::default();
    tx.focus("run-more", true);
}

fn preview(app: &mut App, name: &str, _: &mut Tx) {
    if job::is_working(app, name) {
        return;
    }
    let form = &mut app.dungeons.page.run;
    let port = |typed: &TextEdit| typed.text.trim().parse().ok().filter(|port| *port != 0);
    let inside: Option<u16> = port(&form.port);
    let here = match form.here.text.trim() {
        "" => inside,
        _ => port(&form.here),
    };
    let (Some(inside), Some(here)) = (inside, here) else {
        form.wrong = Some("A port is a number from 1 to 65535.".into());
        return;
    };
    (form.wrong, form.opened) = (None, Some(here));
    let mut args = vec![format!("--dungeon={name}"), "tunnel".into()];
    args.push(inside.to_string());
    args.extend((here != inside).then(|| format!("--local-port={here}")));
    app.terminal(&args, None);
}

/// What is not about one of the folders and not done every day.
pub fn menu(app: &App, k: &Kit, dungeon: &Dungeon, busy: bool, layer: &mut Vec<El>) -> El {
    let label = "More to do in this dungeon";
    let command = MenuItem::new("Run a command…").key("run").disabled(busy);
    let command = command.on_select_tx(|app: &mut App, tx: &mut Tx| {
        app.dungeons.page.menu = None;
        ask(app, None, tx);
    });
    let mut menu = Menu::new("menu-run")
        .label(label)
        .open(app.dungeons.page.menu.as_deref() == Some(MENU))
        .on_toggle(|app: &mut App| {
            let menu = &mut app.dungeons.page.menu;
            *menu = (menu.as_deref() != Some(MENU)).then(|| MENU.into());
        })
        .on_close(|app: &mut App| app.dungeons.page.menu = None)
        .trigger(ui::more_button(k, label.into()).key("run-more"))
        .item(command);
    // It would open on the other computer, where nobody looks.
    if !app.is_remote() {
        let off = busy || !dungeon.is_running();
        let preview = MenuItem::new("Preview a web app…")
            .key("preview")
            .disabled(off);
        menu = menu.item(preview.on_select_tx(|app: &mut App, tx: &mut Tx| {
            app.dungeons.page.menu = None;
            ask_port(app, tx);
        }));
    }
    menu.build(k, layer)
}

/// The form, if it is open.
pub fn view(app: &App, k: &Kit, dungeon: &Dungeon, busy: bool) -> Option<El> {
    let form = Some(&app.dungeons.page.run).filter(|form| form.is_open(dungeon))?;
    let mut parts = match form.what? {
        What::Command => command(app, k, dungeon, form),
        What::Preview => ports(k, dungeon, form),
    };
    if let Some(wrong) = &form.wrong {
        parts.push(ui::banner(k, "That does not work", wrong, []).key("run-wrong"));
    }
    let (label, go) = match (form.what?, form.opened) {
        (What::Command, _) => ("Cancel", go(k, dungeon, "Run", busy, run)),
        (_, None) => ("Cancel", go(k, dungeon, "Start", busy, preview)),
        (_, Some(port)) => ("Close", browse(k, port)),
    };
    let close = ui::button(label, Look::Plain).on_press(close);
    let buttons = row().w_full().justify_end().gap(NEAR);
    parts.push(buttons.child(close.build(k).key("run-close")).child(go));
    Some(ui::block(parts).key("run-form"))
}

type Press = fn(&mut App, &str, &mut Tx);

fn go(k: &Kit, dungeon: &Dungeon, label: &str, busy: bool, press: Press) -> El {
    let name = dungeon.name.clone();
    let go = ui::button(label, Look::Main).disabled(busy);
    let go = go.help("In a terminal");
    let go = go.on_press(move |app: &mut App, tx: &mut Tx| press(app, &name, tx));
    go.build(k).key("run-go")
}

fn address(port: u16) -> String {
    format!("http://127.0.0.1:{port}")
}

fn browse(k: &Kit, port: u16) -> El {
    let browse = ui::button("Open in browser", Look::Main);
    let browse = browse.on_press(move |_: &mut App, tx: &mut Tx| {
        let opened = |app: &mut App, result: Result<(), rune::OpenUrlError>, _: &mut Tx| {
            if let Err(e) = result {
                app.problem = Some(format!("The browser did not open: {e}."));
            }
        };
        // It is refused only if it is no address.
        let _ = tx.open_url_then(&address(port), opened);
    });
    browse.build(k).key("preview-browse")
}

/// A field where Enter does what the main button does.
fn field(
    k: &Kit,
    key: &str,
    [label, hint]: [&str; 2],
    dungeon: &Dungeon,
    press: Press,
    typed: &TextEdit,
    access: fn(&mut App) -> &mut TextEdit,
) -> El {
    let name = dungeon.name.clone();
    let input = TextInput::new(typed).label(label).placeholder(hint);
    let input = input.width(None).on_edit(access);
    let input = input.on_submit(move |app: &mut App, tx: &mut Tx| press(app, &name, tx));
    col().w_full().child(input.build(k).key(key.to_owned()))
}

fn command(app: &App, k: &Kit, dungeon: &Dungeon, form: &Form) -> Vec<El> {
    let folder = form.folder.as_ref();
    let place = folder.map(|folder| facts::shown(app, dungeon, folder));
    let place = place.unwrap_or_else(|| "the dungeon".into());
    let words = ["Command", "npm test"];
    let typed = field(
        k,
        "run-command",
        words,
        dungeon,
        run,
        &form.command,
        |app| &mut app.dungeons.page.run.command,
    );
    vec![ui::prose(k, format!("Command to run in {place}:")), typed]
}

fn ports(k: &Kit, dungeon: &Dungeon, form: &Form) -> Vec<El> {
    if let Some(port) = form.opened {
        let words = "While its terminal stays open, the web app is here:";
        let address = address(port);
        let address = ui::copyable(k, "preview-address", "the address", &address);
        return vec![ui::prose(k, words), address];
    }
    let port = |key: &str, words: [&str; 2], typed, access| {
        let field = field(k, key, words, dungeon, preview, typed, access);
        let label = ui::prose(k, words[0]).a11y_hidden();
        col()
            .grow(1.0)
            .min_w(0.0)
            .gap(TIGHT)
            .child(label)
            .child(field)
    };
    let inside = port(
        "preview-port",
        ["Port in the dungeon", "3000"],
        &form.port,
        |app| &mut app.dungeons.page.run.port,
    );
    let same = form.port.text.trim();
    let same = if same.is_empty() { "3000" } else { same };
    let here = port(
        "preview-here",
        ["Port on this computer", same],
        &form.here,
        |app| &mut app.dungeons.page.run.here,
    );
    let others = "Other users of this computer can open it too.";
    vec![
        row().w_full().gap(GAP).child(inside).child(here),
        ui::note(k, others),
    ]
}

/// A preview that was opened, for pictures.
#[cfg(feature = "tooling")]
pub fn scene(app: &mut App, name: &str, tx: &mut Tx) {
    ask_port(app, tx);
    app.dungeons.page.run.port = TextEdit::new("3000");
    preview(app, name, tx);
}
