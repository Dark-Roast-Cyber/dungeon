//! The folders of a dungeon and its safe copies: open an agent or a shell there, share one, and
//! change what agents can do.

use std::path::Path;
use std::rc::Rc;

use rune::{El, TextEdit, Tx, el, row, text};
use rune_kit::{Kit, Menu, MenuItem, SegmentedControl, glyphs};

use super::{changes, facts, run, task};
use crate::app::App;
use crate::dungeon::{self, Dungeon, Folder};
use crate::icons;
use crate::job::{self, Task, Then};
use crate::look::{FIELD, INSET, NEAR};
use crate::ui::{self, Confirm, Look};

/// What agents can do in a folder that is added.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) enum Access {
    #[default]
    Edit,
    Read,
    Copy,
}

/// Each in words, and what it means. Also for a dungeon that is created.
pub(crate) const ACCESS: [(Access, &str, &str); 3] = [
    (Access::Edit, "Edit it", "Agents edit your real files."),
    (
        Access::Read,
        "Only read it",
        "Agents can read your files, not change them.",
    ),
    (
        Access::Copy,
        "Work on a copy",
        "Your files stay as they are until you apply changes. The copy is made when an agent \
         opens, in a terminal.",
    ),
];

/// Sharing another folder.
#[derive(Default)]
pub struct Form {
    pub open: bool,
    pub folder: TextEdit,
    access: Access,
    /// For Dungeon's commands, if it should not be the folder's.
    pub name: Option<TextEdit>,
    wrong: Option<String>,
}

#[cfg(test)]
impl Form {
    pub fn new(access: Access) -> Self {
        Self {
            open: true,
            access,
            ..Self::default()
        }
    }
}

/// The agent that opens: the chosen one if this dungeon has it, else its first.
fn agent<'a>(app: &'a App, dungeon: &'a Dungeon) -> Option<&'a str> {
    let chosen = app.dungeons.agent.as_ref();
    let chosen = chosen.filter(|agent| dungeon.agents.contains(agent));
    chosen.or(dungeon.agents.first()).map(String::as_str)
}

fn of<'a>(app: &'a App, name: &str) -> Option<&'a Dungeon> {
    app.list.iter().find(|dungeon| dungeon.name == name)
}

/// Open the chosen agent in a terminal, in a folder or a safe copy of it.
fn open_agent(app: &mut App, name: &str, place: Option<&Path>, copy: bool) {
    let Some(dungeon) = of(app, name) else {
        return;
    };
    let mut args = vec![format!("--dungeon={name}")];
    args.extend(agent(app, dungeon).map(|agent| format!("--agent={agent}")));
    if copy {
        args.push("--safe".into());
    }
    app.terminal(&args, place);
}

fn open(app: &mut App, name: &str, folder: Option<&Folder>) {
    let Some(dungeon) = of(app, name) else {
        return;
    };
    let place = folder.map(|folder| facts::place(app, dungeon, folder));
    let copy = folder.is_some_and(Folder::is_copy);
    open_agent(app, name, place.as_deref(), copy);
}

pub fn shell(app: &mut App, name: &str, folder: Option<&Folder>) {
    let Some(dungeon) = of(app, name) else {
        return;
    };
    let place = folder.map(|folder| facts::place(app, dungeon, folder));
    let args = [format!("--dungeon={name}"), "shell".into()];
    app.terminal(&args, place.as_deref());
}

/// Whether agents reach the real `path`. Dungeon makes no safe copy then.
fn shares(app: &App, dungeon: &Dungeon, path: &Path) -> bool {
    let real = dungeon.folders.iter().filter(|folder| !folder.is_copy());
    let mut places = real.map(|folder| facts::place(app, dungeon, folder));
    places.any(|shared| path.starts_with(shared))
}

/// Whether `shell` in the folder that `copy` was made of opens in the copy. Dungeon prefers
/// the folder itself if that is shared too, and cannot tell several copies apart.
pub fn opens_in_copy(dungeon: &Dungeon, copy: &Folder) -> bool {
    let mut others = dungeon.folders.iter().filter(|other| *other != copy);
    !others.any(|other| match other.is_copy() {
        true => other.path == copy.path,
        false => copy.path.starts_with(&other.path),
    })
}

/// `share` adds a folder, and changes the access of one that is shared. Dungeon asks.
fn share(name: &str, path: &str, called: &str, shown: &str, read_only: bool) -> Task {
    let mut args = vec!["share"];
    args.extend(read_only.then_some("--read-only"));
    let called = format!("--name={called}");
    args.extend((called != "--name=").then_some(&*called));
    args.extend(["--", path]);
    Task {
        asks: format!("Share {shown}?"),
        doing: format!("Sharing {shown}"),
        done: format!("Shared {shown}."),
        ..task(name, &args, [""; 3])
    }
}

/// Dungeon asks only if it has to stop work, so this does.
fn unshare(app: &mut App, name: &str, folder: &Folder, shown: &str) {
    let args = ["unshare", "--", &*folder.path.to_string_lossy()];
    let task = Task {
        asks: format!("Stop sharing {shown}?"),
        doing: format!("Stopping to share {shown}"),
        done: format!("Stopped sharing {shown}. Your files stay as they are."),
        ..task(name, &args, [""; 3])
    };
    app.confirm = Some(Confirm {
        title: task.asks.clone(),
        about: "Agents can no longer see it. Your files stay as they are.\n\
                If the dungeon runs, it restarts. Dungeon asks first if that stops work."
            .into(),
        action: "Stop sharing".into(),
        refuse: "Cancel",
        run: Rc::new(move |app, tx| {
            job::start(app, task.clone(), tx);
        }),
    });
}

fn add(app: &mut App, name: &str, tx: &mut Tx) {
    let form = &mut app.dungeons.page.form;
    form.wrong = None;
    let (typed, access) = (form.folder.text.clone(), form.access);
    let path = match app.typed_folder(&typed) {
        Ok(path) => path,
        Err(wrong) => {
            app.dungeons.page.form.wrong = Some(wrong);
            return;
        }
    };
    if access == Access::Copy {
        let dungeon = of(app, name);
        if dungeon.is_some_and(|dungeon| shares(app, dungeon, Path::new(&path))) {
            app.dungeons.page.form.wrong = Some(
                "This dungeon shares the real folder already, so a copy would not protect it. \
                 Stop sharing it first, or use another dungeon."
                    .into(),
            );
            return;
        }
        open_agent(app, name, Some(Path::new(&path)), true);
        app.dungeons.page.form = Form::default();
        return;
    }
    let called = app.dungeons.page.form.name.as_ref();
    let called = called.map_or("", |name| name.text.trim());
    let shown = ui::line(typed.trim());
    let task = share(name, &path, called, &shown, access == Access::Read);
    let then = Then {
        run: Some(|app, name, _| {
            if app.dungeons.page.name == name {
                app.dungeons.page.form = Form::default();
            }
        }),
        ..Then::default()
    };
    job::start_then(app, task, then, tx);
}

pub fn view(app: &App, k: &Kit, dungeon: &Dungeon, busy: bool, layer: &mut Vec<El>) -> El {
    let mut rows = Vec::new();
    for (at, folder) in dungeon.folders.iter().enumerate().take(ui::MOST) {
        let row = folder_row(app, k, dungeon, at, busy, layer);
        rows.push(row.key(format!("folder-{}", folder.name)));
        rows.extend(changes::view(app, k, dungeon, folder, busy));
    }
    let more = ui::more(k, dungeon.folders.len(), "folder");
    rows.extend(more.map(|more| ui::block([more])));
    if dungeon.folders.is_empty() {
        let about = "Agents cannot see any of your files yet.";
        let open = open_button(app, k, dungeon, "open", "the dungeon", None, busy);
        rows.push(ui::item(k, "No shared folders", about, open));
    }
    rows.push(if app.dungeons.page.form.open {
        form(app, k, dungeon, busy)
    } else if let Some(form) = run::view(app, k, dungeon, busy) {
        form
    } else {
        below(app, k, dungeon, busy, layer)
    });
    let agents = agents(app, k, dungeon).unwrap_or_else(el);
    ui::section_with(k, "Shared folders", agents, rows)
}

/// What is not about one of the folders.
fn below(app: &App, k: &Kit, dungeon: &Dungeon, busy: bool, layer: &mut Vec<El>) -> El {
    let share = ui::button("Share a folder…", Look::Plain);
    let share = share.on_press(|app: &mut App, tx: &mut Tx| {
        app.dungeons.page.run = run::Form::default();
        app.dungeons.page.form.open = true;
        tx.focus("share-folder", true);
    });
    let name = dungeon.name.clone();
    let shell_button = ui::button("Open a shell", Look::Plain).disabled(busy);
    let shell_button = shell_button
        .help("A terminal inside the dungeon")
        .on_press(move |app: &mut App, _: &mut Tx| shell(app, &name, None));
    row()
        .w_full()
        .py(INSET)
        .gap(NEAR)
        .center_y()
        .child(share.build(k).key("share"))
        .child(shell_button.build(k).key("open-shell"))
        .child(run::menu(app, k, dungeon, busy, layer))
        .key("share-row")
}

/// Which agent opens, if there are several.
fn agents(app: &App, k: &Kit, dungeon: &Dungeon) -> Option<El> {
    if dungeon.agents.len() < 2 {
        return None;
    }
    let chosen = agent(app, dungeon)?;
    let names: Vec<String> = dungeon.agents.iter().map(|a| dungeon::agent(a)).collect();
    let agents = dungeon.agents.clone();
    let at = agents.iter().position(|agent| agent == chosen);
    let choice = SegmentedControl::new(&names, at)
        .key("agent")
        .label("Agent")
        .fit()
        .on_pick(move |app: &mut App, at, _: &mut Tx| {
            app.dungeons.agent = agents.get(at).cloned();
        });
    let line = row().gap(NEAR).center_y();
    Some(line.child(ui::note(k, "Open with")).child(choice.build(k)))
}

fn open_button(
    app: &App,
    k: &Kit,
    dungeon: &Dungeon,
    key: &str,
    place: &str,
    folder: Option<&Folder>,
    busy: bool,
) -> El {
    let agent = agent(app, dungeon).map_or_else(|| "an agent".into(), dungeon::agent);
    let first = folder.is_none_or(|folder| dungeon.folders.first() == Some(folder));
    let page = &app.dungeons.page;
    // A form that is open has the main button, and so has Start.
    let starts = !dungeon.is_running() && !dungeon.needs_restart();
    let main = first && !starts && !page.form.open && !page.run.is_open(dungeon);
    let look = if main { Look::Main } else { Look::Plain };
    let (name, folder) = (dungeon.name.clone(), folder.cloned());
    let button = ui::button("Open", look).disabled(busy);
    let button = button.on_press(move |app: &mut App, _: &mut Tx| {
        open(app, &name, folder.as_ref());
    });
    let label = format!("Open {agent} in {place}");
    let button = button.help(label.clone()).build(k);
    button.label(label).key(key.to_owned())
}

fn folder_row(
    app: &App,
    k: &Kit,
    dungeon: &Dungeon,
    at: usize,
    busy: bool,
    layer: &mut Vec<El>,
) -> El {
    let folder = &dungeon.folders[at];
    let known = facts::of_folder(app, dungeon, folder);
    let gone = known.is_some_and(|known| !known.exists);
    let shown = facts::shown(app, dungeon, folder);
    let usual = |name: &std::ffi::OsStr| *name == *folder.name;
    let place = if folder.path.file_name().is_some_and(usual) {
        shown.clone()
    } else {
        format!("{shown} as {}", ui::line(&folder.name))
    };
    let mut buttons = row().gap(NEAR).center_y();
    let pending = known.and_then(|known| known.pending);
    let about = match pending {
        _ if gone && folder.is_copy() => "The safe copy is gone from the disk.".into(),
        _ if gone => "This folder is gone. Put it back, or stop sharing it.".into(),
        Some(0) => "Safe copy, nothing changed in it yet".into(),
        Some(1) => "Safe copy, 1 change is not in your folder yet".into(),
        Some(count) => format!("Safe copy, {count} changes are not in your folder yet"),
        None if known.is_some_and(|known| known.settings_folder) => {
            format!("{}. Your own programs use it too", folder.about())
        }
        None => ui::line(folder.about()),
    };
    let open = changes::is_open(app, folder);
    if open || (pending.is_some_and(|count| count > 0) && !gone) {
        let (name, copy) = (dungeon.name.clone(), folder.clone());
        let label = if open { "Hide changes" } else { "See changes" };
        let see = ui::button(label, Look::Plain).expanded(open);
        let see = see.on_press(move |app: &mut App, _: &mut Tx| changes::toggle(app, &name, &copy));
        buttons = buttons.child(see.build(k).key(format!("changes-{at}")));
    }
    if !gone {
        let key = format!("open-{at}");
        let button = open_button(app, k, dungeon, &key, &place, Some(folder), busy);
        buttons = buttons.child(button);
    }
    buttons = buttons.child(menu(app, k, dungeon, at, gone, busy, layer));
    let (icon, color) = match folder.mode.as_str() {
        _ if gone => (&glyphs::WARNING, k.c.warning.icon),
        "copy" => (&icons::COPIED, k.c.icon_muted),
        "readonly" => (&glyphs::LOCK, k.c.icon_muted),
        _ => (&glyphs::FOLDER, k.c.icon_muted),
    };
    let icon = rune::icon(icon, k.text_size(16.0))
        .color(color)
        .a11y_hidden();
    let item = ui::item(k, &place, &about, buttons).grow(1.0).min_w(0.0);
    row().w_full().gap(INSET).center_y().child(icon).child(item)
}

/// Names a folder of a dungeon, which can have the same one in several ways.
fn id(folder: &Folder) -> String {
    format!("{}-{}", folder.mode, folder.name)
}

/// What is not done every day.
fn menu(
    app: &App,
    k: &Kit,
    dungeon: &Dungeon,
    at: usize,
    gone: bool,
    busy: bool,
    layer: &mut Vec<El>,
) -> El {
    type Pick = fn(&mut App, &str, &Folder, &str, &mut Tx);
    let folder = &dungeon.folders[at];
    let shown = facts::shown(app, dungeon, folder);
    let item = |key: &str, label: &str, pick: Pick| {
        let (name, folder, shown) = (dungeon.name.clone(), folder.clone(), shown.clone());
        let item = MenuItem::new(label).key(key).disabled(busy);
        item.on_select_tx(move |app: &mut App, tx: &mut Tx| {
            app.dungeons.page.menu = None;
            pick(app, &name, &folder, &shown, tx);
        })
    };
    let trigger = ui::more_button(k, format!("More for {shown}"));
    let (id, toggled) = (id(folder), id(folder));
    let mut menu = Menu::new(format!("menu-{id}"))
        .label(format!("More for {shown}"))
        .placement(rune_kit::Placement::BottomEnd)
        .open(app.dungeons.page.menu.as_ref() == Some(&id))
        .on_toggle(move |app: &mut App| {
            let menu = &mut app.dungeons.page.menu;
            *menu = (menu.as_ref() != Some(&toggled)).then(|| toggled.clone());
        })
        .on_close(|app: &mut App| app.dungeons.page.menu = None)
        .trigger(trigger.key(format!("more-{at}")));
    let shell_here = item(
        "shell-here",
        "Open a shell here",
        |app, name, folder, _, _| {
            shell(app, name, Some(folder));
        },
    );
    let run_here = item(
        "run-here",
        "Run a command here…",
        |app, _, folder, _, tx| run::ask(app, Some(folder), tx),
    );
    // Only VS Code on this computer could open. On Windows, Dungeon sets it up instead.
    let inside = facts::of_folder(app, dungeon, folder).and_then(|known| known.inside.as_ref());
    let in_code = item("in-code", "Open in VS Code", run::open_in_code);
    let in_code = (inside.is_some() && !app.is_remote() && !cfg!(windows)).then_some(in_code);
    if folder.is_copy() {
        if !gone {
            if opens_in_copy(dungeon, folder) {
                menu = menu.item(shell_here).item(run_here);
            }
            menu = in_code.into_iter().fold(menu, Menu::item);
            let see = |app: &mut App, name: &str, copy: &Folder, _: &str, _: &mut Tx| {
                changes::read(app, name, &copy.name);
            };
            menu = menu
                .item(item("see", "See changes", see))
                .item(item(
                    "apply",
                    "Apply changes…",
                    |app, name, copy, _, tx| {
                        changes::apply(app, name, copy, tx);
                    },
                ))
                .separator();
        }
        let delete = item(
            "discard",
            "Delete safe copy…",
            |app, name, copy, _, tx| {
                changes::discard(app, name, copy, tx);
            },
        );
        return menu.item(delete.danger(true)).build(k, layer);
    }
    if !gone {
        menu = menu.item(shell_here).item(run_here);
        menu = in_code.into_iter().fold(menu, Menu::item).separator();
        menu = menu.item(if folder.mode == "readonly" {
            item(
                "access",
                "Let agents edit it…",
                |app, name, folder, shown, tx| {
                    change_access(app, name, folder, shown, false, tx);
                },
            )
        } else {
            item(
                "access",
                "Only let agents read it…",
                |app, name, folder, shown, tx| {
                    change_access(app, name, folder, shown, true, tx);
                },
            )
        });
        menu = menu.separator();
    }
    let stop = item(
        "unshare",
        "Stop sharing…",
        |app, name, folder, shown, _| {
            unshare(app, name, folder, shown);
        },
    );
    menu.item(stop).build(k, layer)
}

fn change_access(
    app: &mut App,
    name: &str,
    folder: &Folder,
    shown: &str,
    read_only: bool,
    tx: &mut Tx,
) {
    let to = if read_only { "only read" } else { "edit" };
    let task = Task {
        asks: format!("Let agents {to} {shown}?"),
        doing: format!("Changing the access to {shown}"),
        done: format!("Agents can {to} {shown} now."),
        ..share(name, &folder.path.to_string_lossy(), "", shown, read_only)
    };
    job::start(app, task, tx);
}

fn form(app: &App, k: &Kit, dungeon: &Dungeon, busy: bool) -> El {
    let form = &app.dungeons.page.form;
    let folder = ui::folder_field(app, k, "share-folder", &form.folder, |app| {
        &mut app.dungeons.page.form.folder
    });
    let chosen = ACCESS.iter().position(|(one, ..)| *one == form.access);
    let access = SegmentedControl::new(&ACCESS.map(|(_, name, _)| name), chosen)
        .key("share-access")
        .label("What agents can do")
        .fit()
        .on_pick(|app: &mut App, at, _: &mut Tx| app.dungeons.page.form.access = ACCESS[at].0);
    let about = ui::note(k, chosen.map_or("", |at| ACCESS[at].2));
    let about = about.grow(1.0).min_w(0.0);
    let mut about = row().w_full().gap(NEAR).center_y().child(about);
    // Dungeon names a copy itself.
    if form.access != Access::Copy && form.name.is_none() {
        let name = ui::quiet(k, "Name it…", false, |app, tx| {
            app.dungeons.page.form.name = Some(TextEdit::default());
            tx.focus("share-name", true);
        });
        about = about.child(name.key("share-name-it"));
    }
    let title = text("Share another folder").font(k.ty.ui_medium);
    let title = title.color(k.c.text_base);
    let access = row().child(access.build(k));
    let mut parts = vec![title, folder, access, about];
    if let Some(name) = form.name.as_ref().filter(|_| form.access != Access::Copy) {
        let words = "Its name in this dungeon, for when another folder has the same:";
        parts.push(ui::prose(k, words).key("share-name-about"));
        let field = ui::field(k, "share-name", "Name", "app-2", name, |app| {
            app.dungeons.page.form.name.get_or_insert_default()
        });
        parts.push(row().w(FIELD).max_w_full().child(field).key("share-named"));
    }
    if let Some(wrong) = &form.wrong {
        parts.push(ui::banner(k, "This folder cannot be used", wrong, []).key("share-wrong"));
    }
    let cancel = ui::button("Cancel", Look::Plain).on_press(|app: &mut App, tx: &mut Tx| {
        app.dungeons.page.form = Form::default();
        tx.focus("share", true);
    });
    let name = dungeon.name.clone();
    let label = if form.access == Access::Copy {
        "Go on in a terminal"
    } else {
        "Share"
    };
    let go = ui::button(label, Look::Main).disabled(busy);
    let go = go.on_press(move |app: &mut App, tx: &mut Tx| add(app, &name, tx));
    parts.push(
        row()
            .w_full()
            .justify_end()
            .gap(NEAR)
            .child(cancel.build(k).key("share-cancel"))
            .child(go.build(k).key("share-go"))
            .key("share-buttons"),
    );
    ui::block(parts).key("share-form")
}
