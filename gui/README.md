# Dungeon's desktop app

An optional app that shows your dungeons and runs `dungeon` for you, on this computer or over SSH
on another one. It has no engine, SSH or settings logic of its own. It is a separate crate with its
own lockfile, and no part of the command-line program.

## Build and test

Rust 1.99.1 comes with `rust-toolchain.toml`. The first build takes several minutes.

```sh
cd gui
cargo run
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo deny check
```

Tests use made-up dungeons (`src/fake.rs`), and shell scripts in place of `dungeon` and `ssh`. They
never run the real ones. `cargo run` does.

One test sets and unsets every setting with a real `dungeon`, in a temporary home. It runs only
when you ask for it, after a change in `src/screens/settings/` or in Dungeon's settings:

```sh
cargo build --manifest-path ../Cargo.toml
DUNGEON=../target/debug/dungeon cargo test --locked -- --ignored real_dungeon
```

One test takes a real dungeon named `app-live-test` through its life, with your container engine.
Give it a `dungeon` that uses an empty settings folder, such as this script, and an empty folder to
share. It makes two more beside that one:

```sh
printf '#!/bin/sh\nXDG_CONFIG_HOME=/tmp/live/conf exec %s "$@"\n' \
  "$PWD/../target/debug/dungeon" > /tmp/live/dungeon
DUNGEON_PROGRAM=/tmp/live/dungeon DUNGEON_FOLDER=/tmp/live/app \
  cargo test --locked -- --ignored a_dungeon_is_created
```

## Take a picture of a screen

`--features tooling` adds scenes with made-up dungeons, drawn without a window:

```sh
cargo run --features tooling -- --scene dungeons --theme dark --settle --snap dungeons.png
```

The scenes are in `src/screens/mod.rs`. Without `--scene` it shows your real dungeons.

## Keyboard

Each works everywhere but in front of a question. On a Mac, Ctrl is Command.

| Keys | What they do |
| --- | --- |
| Ctrl+N | New dungeon |
| Ctrl+, | Settings |
| Ctrl+R or F5 | Read everything again |
| Ctrl+Shift+B | Hide or show the sidebar |

They are in `on_key` in `src/app.rs`.

## Add a screen

`src/screens/dungeons/` shows how a large screen is split.

1. Make `src/screens/NAME.rs` with `TITLE`, `view(app, k)`, a `State` if it has any, and its tests.
2. Add it to `Screen` and its matches in `src/screens/mod.rs`, with a scene for each state worth
   seeing.
3. Put its `State` in `App`, and a link in `sidebar`, both in `src/app.rs`.
4. If it has something to start or stop as a whole, put it beside the title in `Screen::toolbar`.

Lists are `ui::section` with `ui::item` rows: lines on the page, no boxes. A page that is one list
is `ui::list`, and the rows of a form are `ui::form_row`, with `ui::mistake` at the field. A notice
is a `Callout` built with `ui::notice`. One button on a screen is `Look::Main`, and what is done
seldom goes behind `ui::more_button`. A line below a label says what it means for the user, or is
left out. `src/look.rs` says what each color is for.

Then, in the screen:

- To read JSON, call `app.read(&["status", "--json"], |app, result, tx| ...)` from a `load` function
  that `Screen::load` calls. It runs when the screen is opened and after every command
  (see `Screen::changed` for the one exception).
- To change something, call `job::start(app, Task { .. }, tx)` and put `job::panel(app, k, about)`
  in the view. Dungeon's questions, progress and errors then work by themselves. Never answer for
  the user: `--yes` is refused. `about` is the dungeon, or a constant of its own in `src/job.rs`.
- To read text, such as a diff, call `app.print(..)` in the same way.
- If what the command prints matters too, call `job::start_then(app, task, Then { .. }, tx)`.
- For several commands in a row, call `job::start_all(app, Sequence { .. }, tx)`. The first that
  fails or is refused stops them, and the panel offers to go on from there. Each has to be safe to
  repeat.
- To show another screen, call `app.open(Screen::Name)`.
- To open a terminal, call `app.terminal(&args, folder)`, or `app.terminal_to_read` if it may
  only print something and end.
- Never show what a command printed as Dungeon's words: only `Event::Error` is. Say so where
  something is cut: `ui::Output` and `Kept` do.
- Clean text from Dungeon with `ui::line` or `ui::clean` before you show it.
- Do not ask which computer it is, except with `app.is_remote()` for what only works here, such as
  the system's folder dialog. `ui::folder_field` already does.

## What to know about Rune

- Text stays on one line until `.wrap()`, and items do not shrink: give what may be long
  `.min_w(0.0)` and `.truncate()`.
- `.grow(1.0)` also sets the starting size to 0. To fix a width, put the element in a `row().w(..)`.
- A scrolling area needs a parent with a height, and `.min_h(0.0)`. `ui::page` has both.
- Give elements that come and go a `.key(..)`. Tests click by key, so keys must be unique.
- A field's text has the label, not the box around it.
- `poll` runs before each frame. Work from other threads arrives there through `App::ui().send`.
