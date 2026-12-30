# dungeon-tui

An optional terminal interface for Dungeon: see your dungeons and their folders, and
press a key instead of typing a command. Dungeon does not need it, and it is not part of
releases or the npm packages.

It needs Linux, Rust's `cargo`, and a `dungeon` on your `PATH` that has `list --json`:

```sh
cargo install --locked --git https://github.com/Dark-Roast-Cyber/dungeon dungeon-tui
dungeon-tui
```

`cargo uninstall dungeon-tui` removes it.

| Key | What it does | Runs `dungeon -d NAME` with |
| --- | --- | --- |
| `Enter` | Open your agent, in the selected folder or safe copy | nothing, or `--safe` |
| `a` | Share the folder you started in | `share .` |
| `r` | Restart to apply changes, when some are waiting | `reload` |
| `s` | Start or stop | `start` or `stop` |
| `d` | Delete | `destroy` |

Arrow keys or `j` and `k` select, and `q` quits. Only the keys that apply now are shown.

It reads `dungeon list --json` every five seconds and runs `dungeon` in the same terminal
for everything else, so Dungeon asks its own questions before it shares, restarts or
deletes. `stop` has no question of its own, so dungeon-tui asks first.

To try it from a checkout, run this in the repository's folder:

```sh
cargo build --release --locked
cargo build --release --locked --manifest-path tui/Cargo.toml
PATH="$PWD/target/release:$PATH" tui/target/release/dungeon-tui
```
