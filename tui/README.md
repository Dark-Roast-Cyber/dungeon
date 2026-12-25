# dungeon-tui (experiment)

A small [Ratatui](https://ratatui.rs) interface for Dungeon. Choose a dungeon or one
of its projects on the left; the right shows its state, what it can reach on your
machine, and the keys that apply to it now.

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

| Key | What it does | Runs |
| --- | --- | --- |
| `Enter` | Open your agent, in the selected project | `dungeon -d NAME` |
| `s` | Open a shell, in the selected project | `shell` |
| `c` | Connect an editor or SSH client | `connect` |
| `a` | Share the directory you started in and open it | `dungeon -d NAME .` |
| `r` | Apply configuration changes, when there are any | `recreate` |
| `u` or `d` | Start or stop | `up` or `down` |
| `i` | Full status and login help | `status` |
| `x` | Delete | `destroy` |

Arrow keys or `j`/`k` select, and `q` quits. It starts on the project you are in, or
on the dungeon plain `dungeon` would use. Stopping and recreating ask first. Sharing
and deleting show Dungeon's own question, where you type `yes`. The list refreshes
every five seconds. Copied projects are listed but cannot be selected, because
Dungeon opens a project by its host directory.
