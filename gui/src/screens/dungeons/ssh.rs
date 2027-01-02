//! SSH for apps that `connect` does not set up: the values to fill in, Dungeon's configuration,
//! and which other keys can connect. `dungeon ssh` is not here: it opens the same shell as
//! `dungeon shell`, which the app has.

use std::rc::Rc;

use rune::{El, TextEdit, Tx, col, row};
use rune_kit::{Collapsible, Kit};

use super::facts::{self, Ssh};
use super::{More, connect, task};
use crate::app::App;
use crate::cli::Problem;
use crate::dungeon::Dungeon;
use crate::job::{self, Then};
use crate::look::{NEAR, TIGHT};
use crate::ui::{self, Confirm, Look};

#[derive(Default)]
pub struct State {
    pub open: bool,
    config: Option<Config>,
    form: Option<Form>,
    /// What is typed in the form. Not in it: the answer of the system's dialog can come when it
    /// is closed.
    file: TextEdit,
}

impl State {
    /// A command has ended, and what was read before it can be wrong.
    pub fn changed(&mut self) {
        self.config = None;
    }

    pub fn asks(&self) -> bool {
        self.open && self.form.is_some()
    }
}

/// What `dungeon ssh-config` printed.
enum Config {
    /// By the turn: one that was asked before is not taken for it.
    Reading(u32),
    Text {
        hosts: String,
        /// The line that makes `ssh` read the configuration of every dungeon.
        include: Option<String>,
    },
    Failed(Problem),
}

/// Naming a key: Dungeon does not say which ones there are, only how many.
struct Form {
    removes: bool,
    wrong: Option<String>,
}

pub fn ask_key(app: &mut App, removes: bool, tx: &mut Tx) {
    let ssh = &mut app.dungeons.page.ssh;
    let wrong = None;
    (ssh.form, ssh.file) = (Some(Form { removes, wrong }), TextEdit::default());
    tx.focus("ssh-file", true);
}

pub fn read_config(app: &mut App, name: &str) {
    let turn = app.dungeons.next_turn();
    app.dungeons.page.ssh.config = Some(Config::Reading(turn));
    let about = name.to_owned();
    let args = [&format!("--dungeon={name}"), "ssh-config"];
    app.print(&args, move |app, result, _| {
        let page = &mut app.dungeons.page;
        let waits = matches!(page.ssh.config, Some(Config::Reading(now)) if now == turn);
        if page.name != about || !waits {
            return;
        }
        page.ssh.config = Some(match result {
            Ok(printed) => {
                let mut said = printed.err.lines().map(str::trim);
                let include = said.find(|line| line.starts_with("Include "));
                Config::Text {
                    include: include.map(Into::into),
                    hosts: printed.out,
                }
            }
            Err(problem) => Config::Failed(problem),
        });
    });
}

/// `args` after `key`. Dungeon changes keys without a question, so what takes access away is
/// asked here, before it comes to this.
fn change(app: &mut App, name: &str, args: &[&str], [doing, done]: [&str; 2], tx: &mut Tx) {
    let args: Vec<&str> = std::iter::once(&"key").chain(args).copied().collect();
    let mut task = task(name, &args, [""; 3]);
    (task.asks, task.doing, task.done) = (
        format!("Change the keys of \u{201c}{name}\u{201d}?"),
        doing.into(),
        done.into(),
    );
    let then = Then {
        run: Some(|app, name, _| {
            if app.dungeons.page.name == name {
                app.dungeons.page.ssh.form = None;
            }
        }),
        // Such as that the key was not allowed anyway.
        tells: args.contains(&"--remove"),
        ..Then::default()
    };
    job::start_then(app, task, then, tx);
}

fn ask(
    app: &mut App,
    title: &str,
    about: &str,
    action: &str,
    run: impl Fn(&mut App, &mut Tx) + 'static,
) {
    app.confirm = Some(Confirm {
        title: title.into(),
        about: about.into(),
        action: action.into(),
        refuse: "Cancel",
        run: Rc::new(run),
    });
}

/// What was typed, as an argument for `dungeon`.
fn file(app: &App, typed: &str) -> Result<String, &'static str> {
    if !typed.trim().ends_with(".pub") {
        return Err("Choose a public key: a file whose name ends with .pub.");
    }
    let whole = "Write the whole path, starting with / or ~/.";
    app.typed_folder(typed).map_err(|_| whole)
}

fn submit(app: &mut App, name: &str, running: bool, tx: &mut Tx) {
    let Some(form) = &app.dungeons.page.ssh.form else {
        return;
    };
    let (removes, typed) = (form.removes, app.dungeons.page.ssh.file.text.clone());
    let wrong = match file(app, &typed) {
        Err(wrong) => Some(wrong.to_owned()),
        Ok(file) if removes => {
            let title = format!("Remove this key from “{name}”?");
            let about = format!(
                "{}\nWhoever has this key can no longer connect to the dungeon. What is \
                 connected now stays until it ends.",
                typed.trim()
            );
            let name = name.to_owned();
            ask(app, &title, &about, "Remove", move |app, tx| {
                let args = ["--remove", &file];
                let words = ["Removing the key", "This key cannot connect."];
                change(app, &name, &args, words, tx);
            });
            None
        }
        Ok(file) => {
            let done = match running {
                true => "This key can connect now.",
                false => "This key can connect once the dungeon runs.",
            };
            change(app, name, &["--add", &file], ["Adding the key", done], tx);
            None
        }
    };
    if let Some(form) = &mut app.dungeons.page.ssh.form {
        form.wrong = wrong;
    }
}

fn remove_all(app: &mut App, name: &str) {
    let name = name.to_owned();
    // The one the user sits at has a key of its own then.
    let too = match app.is_remote() {
        true => " That includes this computer, if you connected it.",
        false => "",
    };
    let about = format!(
        "Other computers that you connected, and apps with a key of their own, can no longer \
         connect.{too} Dungeon's own key stays, for apps on {}.",
        connect::here(app)
    );
    let action = "Remove all";
    ask(
        app,
        "Remove all other keys?",
        &about,
        action,
        move |app, tx| {
            let words = [
                "Removing the other keys",
                "Only Dungeon's own key can connect.",
            ];
            change(app, &name, &["--clear-extra"], words, tx);
        },
    );
}

fn rotate(app: &mut App, name: &str) {
    let name = name.to_owned();
    let about = "Dungeon makes a new key in the same file, so apps that use the file go on \
                 working. The old key stops working, also in copies of it.";
    ask(
        app,
        "Replace Dungeon's own key?",
        about,
        "Replace",
        move |app, tx| {
            let words = ["Replacing Dungeon's key", "Replaced Dungeon's key."];
            change(app, &name, &["--rotate"], words, tx);
        },
    );
}

pub fn view(app: &App, k: &Kit, dungeon: &Dungeon, busy: bool, layer: &mut Vec<El>) -> Option<El> {
    let ssh = &facts::of(app, dungeon)?.ssh;
    let state = &app.dungeons.page.ssh;
    let fold = Collapsible::new("SSH details", state.open)
        .key("ssh")
        .arrow_always()
        .on_toggle(|app: &mut App| app.dungeons.page.ssh.open ^= true);
    if !state.open {
        return Some(fold.build(k));
    }
    let mut rows = vec![ui::block([values(app, k, ssh)])];
    if !is_windows(app, ssh) {
        rows.push(config_row(k, dungeon, state));
    }
    if let Some(config @ (Config::Text { .. } | Config::Failed(_))) = &state.config {
        rows.push(config_block(k, config));
    }
    rows.push(keys(app, k, dungeon, ssh, busy, layer));
    rows.extend(
        state
            .form
            .as_ref()
            .map(|form| form_row(app, k, dungeon, form, busy)),
    );
    Some(fold.child(ui::section(k, "", rows).pt(TIGHT)).build(k))
}

/// Dungeon is in WSL there, and its configuration names files as WSL does, which Windows' `ssh`
/// does not find. `connect local` writes one for Windows.
fn is_windows(app: &App, ssh: &Ssh) -> bool {
    // Another computer shows it only once it is connected.
    let file = ssh.key_file.as_ref();
    cfg!(windows) && !app.is_remote() || file.is_some_and(|file| file.contains('\\'))
}

fn values(app: &App, k: &Kit, ssh: &Ssh) -> El {
    let port = ssh.port.map(|port| port.to_string());
    let values = [
        ("ssh-name", "SSH name", ssh.name.as_deref()),
        ("ssh-host", "Address", port.as_ref().map(|_| "127.0.0.1")),
        ("ssh-port", "Port", port.as_deref()),
        ("ssh-user", "User", ssh.user.as_deref()),
        ("ssh-key", "Key file", ssh.key_file.as_deref()),
        ("ssh-host-key", "Host key", ssh.host_key.as_deref()),
    ];
    let known = values.into_iter();
    let known = known.filter_map(|(key, label, value)| Some((key, label, value?)));
    let mut all = col().w_full().gap(NEAR);
    if app.is_remote() {
        let about = format!("These work only on {}.", connect::here(app));
        all = all.child(ui::note(k, about));
    }
    all.child(ui::values(k, known))
}

fn config_row(k: &Kit, dungeon: &Dungeon, state: &State) -> El {
    let about = "The same for ssh and VS Code.";
    let is_open = state.config.is_some();
    let name = dungeon.name.clone();
    let show = ui::button(if is_open { "Hide" } else { "Show" }, Look::Plain);
    let show = show
        .expanded(is_open)
        .on_press(move |app: &mut App, _: &mut Tx| {
            if is_open {
                app.dungeons.page.ssh.config = None;
            } else {
                read_config(app, &name);
            }
        });
    let show = show.build(k).key("ssh-config");
    ui::item(k, "SSH configuration", about, show)
}

fn config_block(k: &Kit, config: &Config) -> El {
    let parts = match config {
        Config::Reading(_) => vec![],
        Config::Failed(problem) => {
            vec![ui::banner(k, "That did not work", &job::told(problem), [])]
        }
        Config::Text { hosts, include } => {
            let mut parts = Vec::new();
            if let Some(include) = include {
                let about = "Put this line near the top of ~/.ssh/config, before any Host. It \
                             covers all your dungeons.";
                parts.push(ui::note(k, about));
                parts.push(ui::copyable(k, "ssh-include", "the line", include));
                parts.push(ui::note(k, "Or copy what it has for this one:"));
            }
            parts.push(ui::copyable(k, "ssh-hosts", "the configuration", hosts));
            parts
        }
    };
    ui::block(parts).key("ssh-config-text")
}

fn keys(app: &App, k: &Kit, dungeon: &Dungeon, ssh: &Ssh, busy: bool, layer: &mut Vec<El>) -> El {
    let others = ssh.extra_keys.unwrap_or_default();
    let about = match ssh.extra_keys {
        None => String::new(),
        Some(0) => "Only Dungeon's own key can connect.".into(),
        Some(1) => "1 key besides Dungeon's own can connect.".into(),
        Some(count) => format!("{count} keys besides Dungeon's own can connect."),
    };
    let add = ui::button("Add a key…", Look::Plain).disabled(busy);
    let add = add.on_press(|app: &mut App, tx: &mut Tx| ask_key(app, false, tx));
    let mut more = More::new(app, k, "ssh-keys", "More for SSH keys", busy);
    let name = dungeon.name.clone();
    more = more.item(
        "key-rotate",
        "Replace Dungeon's own key…",
        move |app, _| {
            rotate(app, &name);
        },
    );
    if others > 0 {
        more = more.item("key-remove", "Remove a key…", |app, tx| {
            ask_key(app, true, tx);
        });
        let name = dungeon.name.clone();
        more = more.item("key-clear", "Remove all other keys…", move |app, _| {
            remove_all(app, &name);
        });
    }
    let controls = row().gap(NEAR).center_y();
    let controls = controls.child(add.build(k).key("key-add"));
    ui::item(k, "Keys", &about, controls.child(more.build(k, layer)))
}

fn form_row(app: &App, k: &Kit, dungeon: &Dungeon, form: &Form, busy: bool) -> El {
    let label = match app.is_remote() {
        true => format!("Public key on {}", connect::here(app)),
        false => "Public key".into(),
    };
    let words = [&*label, "~/.ssh/id_ed25519.pub"];
    let typed = &app.dungeons.page.ssh.file;
    let field = ui::file_field(app, k, "ssh-file", words, "pub", typed, |app| {
        &mut app.dungeons.page.ssh.file
    });
    let mut parts = vec![ui::prose(k, label).a11y_hidden(), field];
    if !form.removes {
        let about =
            "Whoever has this key can use the dungeon's logins and edit the folders you share.";
        parts.push(ui::note(k, about));
    }
    if !form.removes && app.is_remote() {
        let about = "To connect a computer whose key is not there, use “From another computer”, \
                     above.";
        parts.push(ui::note(k, about));
    }
    if let Some(wrong) = &form.wrong {
        let wrong = ui::note(k, wrong.clone()).color(k.c.danger.fg);
        parts.push(wrong.role("alert").key("ssh-wrong"));
    }
    let cancel = ui::button("Cancel", Look::Plain)
        .on_press(|app: &mut App, _: &mut Tx| app.dungeons.page.ssh.form = None);
    let (name, running) = (dungeon.name.clone(), dungeon.is_running());
    let label = if form.removes { "Remove…" } else { "Add" };
    let go = ui::button(label, Look::Main).disabled(busy);
    let go = go.on_press(move |app: &mut App, tx: &mut Tx| submit(app, &name, running, tx));
    let buttons = row().w_full().justify_end().gap(NEAR);
    let buttons = buttons
        .child(cancel.build(k).key("ssh-cancel"))
        .child(go.build(k).key("ssh-go"));
    parts.push(buttons);
    ui::block(parts).key("ssh-form")
}

/// The form for a key, and the question before one is removed, for pictures.
#[cfg(feature = "tooling")]
pub fn scene(app: &mut App, name: &str, removes: bool, tx: &mut Tx) {
    ask_key(app, removes, tx);
    if removes {
        app.dungeons.page.ssh.file = TextEdit::new("~/.ssh/id_ed25519.pub");
        submit(app, name, true, tx);
    }
}
