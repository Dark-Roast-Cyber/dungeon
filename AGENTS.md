# Engineering guidance

Read README, SECURITY, docs/architecture.md, and docs/validation.md before changing runtime behavior.

Design goal: a small, direct Podman/Docker guest lifecycle driven by a single Rust CLI. Keep one Rust implementation and one container-engine command boundary (`src/engine.rs`). The current module split is responsibility-based, not an abstraction framework. npm is distribution only and must never reimplement Dungeon behavior. Do not add a backend trait, daemon, plugin ABI, compatibility layer, or credential copier without an independently useful contract.

## Where things are

Every file starts with a comment that says what it owns. Start here:

| To change | Look in |
| --- | --- |
| A command, option or `--help` text | `src/cli/args.rs`; the short help is `src/help.txt` |
| What a command does | dispatch in `src/cli.rs`, then `src/cli/`: `open`, `folders` (share, safe copies), `lifecycle` (reload, update, destroy), `connect` (also `key`), `login`, `config`, `status` (also `doctor`), `usage`, `completion` |
| Which folders may be shared, homes and paths in the container | `src/paths.rs` |
| Your settings file, `config.toml`, and the limits in it | `src/settings.rs`, where `SETTINGS` lists every key for `config set` and `config --json`; the file new users get, also the help text of each key: `src/config.toml` |
| What Dungeon records about a dungeon | `src/env.rs` |
| Copying OpenCode settings into a dungeon | `src/import.rs`; plugins that are npm packages: `src/packages.rs` |
| Container arguments, building the image, running things in it | `src/engine.rs` and `image/` |
| How processor time, memory and disk space are measured | `src/usage.rs` |
| Start at boot | `src/boot.rs` |
| What a dungeon can reach on the network | the rules: `src/network.rs`; applying them: `src/engine.rs` |
| SSH keys and names | `src/ssh.rs` |
| Connecting a computer | the script: `src/remote.rs`; setting up desktop apps there: `src/apps.sh`, `src/claude.pl`; what its key may do here: `src/access.rs` |
| The optional desktop app | `gui/`, a crate of its own: start with `gui/README.md` |
| Installing and updating Dungeon and its desktop app | `scripts/install.sh` (also run by `src/update.rs`), `scripts/install-local.sh`; release files of the app: `scripts/package-gui.sh`; its icon and menu entry: `gui/assets/` |
| Anything about Windows | `src/windows/`, starting with the overview in `mod.rs` |
| Questions for another program instead of a terminal | `src/question.rs` |
| How output looks | `src/ui.rs`, and `src/style.sh` for the scripts `connect` prints; the rules for looks and wording are in `CONTRIBUTING.md` |
| What was tried on real systems | `docs/validation.md`; update the row you retest |
| Command tests with a fake engine | `tests/cli.rs`, `tests/windows.rs`, fixture in `tests/support/` |

`dungeon.exe` compiles only `src/main.rs`, `src/access.rs` and `src/windows/`; everything else is Linux code, apart from `gui/`. Keep it that way: behavior belongs in the Linux program, which Windows runs in WSL.

## Words

The code and the messages use different words for the same things. Search for the code's word:

| Users see | Code says |
| --- | --- |
| dungeon | `Env` (settings on the host), `Guest` (the container) |
| agent | `Harness` |
| shared folder, safe copy | `Project` with `Mode::Live`, `Mode::Readonly` or `Mode::Copy` |
| "changes are waiting for a restart" | drift: the container's spec digest differs from `Guest::spec` |
| restart, `reload` | `Guest::replace`, formerly `recreate` |
| work that is running | `Guest::sessions` |
| the name apps use, `dungeon-NAME.COMPUTER` | `ssh::name`; the short name is `ssh::alias` |
| your settings | `Settings`, in `config.toml` |

Messages use the left column.

## Rules

Treat project configuration, paths, logs, and tool output as untrusted. Never evaluate host shell snippets from them. No automatic host-home sharing, engine sockets, native auth/session database synchronization, privilege expansion, or policy widening. Mounts are explicit only.

Represent new options as closed, typed fields in the user's `config.toml`, explained in `src/config.toml`, or in the private `config.json` for what only Dungeon records. Show the effective changes for review before applying them. Project content cannot authorize any change. Include changes to container creation arguments in the existing spec digest so drift requires an explicit `reload`.

Reviewed OpenCode imports copy only allowlisted static entries into an approved private snapshot mounted read-only; credentials, auth.json and native databases are never copied. Logins and sessions stay guest-owned in the home volume. Keep exclusions and guest-writable state separate; never extend imports to credentials, host write-back, or arbitrary mounts. See SECURITY.md for the bounded contract. SSH stays loopback-only and key-only.

Prefer deletion to compatibility layering. Update focused tests and authoritative docs with behavior changes. Use synthetic fixtures only. Track outstanding work in ROADMAP.md and GitHub issues.

Validate with `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, and npm launcher tests. For changes in `src/windows/`, `src/access.rs` or `src/main.rs`, also run `cargo clippy --target x86_64-pc-windows-gnu -- -D warnings`. Mock/unit tests do not establish live runtime, desktop, EDR, or platform containment claims. Do not tag or publish without explicit authorization.

The desktop app is optional for good. Every feature is a `dungeon` command first; the app only runs commands and reads their JSON.
