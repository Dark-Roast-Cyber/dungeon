# Contributing

Start with the [installation](README.md#install) and
[development checks](README.md#development). For ordinary bugs or feedback,
use the [issue tracker](https://github.com/Dark-Roast-Cyber/dungeon/issues) with
versions, reproduction steps and sanitized results. Do not post credentials,
personal session stores or sensitive security details in public issues.
Report suspected vulnerabilities through [SECURITY.md](SECURITY.md), not a public issue.

Dungeon is a Rust binary. Node 24 is needed only for the npm launcher and release
metadata tests. The CLI integration tests use a synthetic engine on `PATH`; they do
not need Podman or Docker and do not establish live container behavior.

Validate changes with:

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
node --test npm/launcher/test/platform.test.mjs npm/test/stage-packages.test.mjs scripts/check-release.test.mjs
node scripts/check-release.mjs
```

For changes in `gui/`, to a command it runs or to JSON it reads, follow
[its README](gui/README.md) too.

For changes in `src/windows/`, `src/access.rs` or `src/main.rs`, also check the Windows program, which needs
`rustup target add x86_64-pc-windows-gnu` once:

```sh
cargo clippy --locked --target x86_64-pc-windows-gnu -- -D warnings
```

The `Windows live` workflow runs it on a real Windows with WSL.

Changes to `image/` or engine arguments also need a live check on a real engine,
recorded in [validation](docs/validation.md). `scripts/live-check.sh podman|docker
[dungeon binary]` creates a throwaway guest, reads its effective settings back
and destroys it; CI runs it for both engines.

## Messages

People read these while doing something else. Write for someone who has never seen the
source:

- Say what it means for them, not what the code did: "Agents edit your real files", not
  "mounted read/write".
- Say whose: "your folder" and "this computer" are theirs; "the dungeon's home" is not.
- Never say they changed something when a new version did.
- One word per thing: dungeon, agent, shared folder, safe copy, system image, sign in,
  restart. Not guest, harness, mount, project, snapshot, host or recreate.
- An error says what is wrong, then what to do, with the exact command.
- Before a yes, say what changes, what is kept and what stops. Say something is done only
  once it is.

Each kind of line looks the same everywhere, so that people can find it without reading:

| Kind | Looks like | Style |
| --- | --- | --- |
| Heading | `-- Title`, after an empty line | bold |
| Progress | `Doing something ...` | dim, or a spinner |
| Done, not done | `[ok]`, `[failed]` | green, bold red |
| Warning, error, aside | `warning:`, `dungeon:`, `note:` | yellow, bold red, dim |
| Question | last, says what to type: `Type y to share it:` | bold |
| Something to copy or run | alone on its line, indented, below what it is; in a sentence, in backticks | cyan |

- Color only the marker or the value, never a whole sentence, and never let color alone say
  something. Use no white, black, magenta or bright yellow or cyan: each vanishes on some
  background.
- Nothing goes inside a value to copy: no line break, no "then". Say each value once.
- No color in a pipe, with `NO_COLOR` or with `TERM=dumb`. The words stay the same.
- The styles live in `src/ui.rs`. Two scripts run without it and follow it: `src/style.sh`, for
  what `connect` runs on other computers, and `scripts/install.sh`. Both use only ASCII.
- A graphical program reads `dungeon list --json` and exit codes, never these messages. It
  uses the same kinds: a value to copy gets its own field with a copy button.

## Pull requests

Keep changes independently reviewable. Include a concrete contract or failure mode
when proposing abstractions, new engines or broader mounts. Never commit real
credentials or personal session stores.
