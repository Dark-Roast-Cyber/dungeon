# dungeon-tui (experiment)

A small [Ratatui](https://ratatui.rs) interface for Dungeon: your dungeons on the
left, the selected one's state, shared projects and options on the right.

It reads `dungeon list --json` and runs the `dungeon` command for everything else,
in the same terminal, so prompts, progress and confirmations are Dungeon's own. It
holds no engine, SSH or configuration logic. It is not part of releases or the npm
packages, and has its own lockfile, so the main binary's dependencies do not change.

Once this is on the default branch, install it with Rust's `cargo`. It needs a
`dungeon` on `PATH` that has `list --json`:

```sh
cargo install --locked --git https://github.com/Dark-Roast-Cyber/dungeon dungeon-tui
```

To run it from a checkout instead, from the repository root:

```sh
cargo build --release --locked
cargo build --release --locked --manifest-path tui/Cargo.toml
PATH="$PWD/target/release:$PATH" tui/target/release/dungeon-tui
```

| Key | Runs |
| --- | --- |
| `Enter` | `dungeon -d NAME`: opens your harness, for the directory you started in |
| `s` `i` `c` | `shell`, `status`, `connect` |
| `u` `d` `r` | `up`, `down`, `recreate` (the last two ask first) |
| `x` | `destroy`, which asks you to type `yes` |
| `g` `q` | refresh the list, quit |

Arrow keys or `j`/`k` select. `*` marks a dungeon whose configuration changed since
its container was created. The list refreshes when you come back from a command, not
on a timer.
