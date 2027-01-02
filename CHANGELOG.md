# Changelog

## Unreleased

**New**

- **The desktop app is redrawn and does what commands do.** A dungeon's page has tabs for its folders, agents,
  connections and details, and shows the processor and memory it used in the last minutes and what it keeps on
  disk. New in it: run a command, open a folder in VS Code, preview a web app, copy OpenCode settings, manage SSH
  keys, update only the system image, set up tab completion, and settings for a folder.
- **The app and its icon are black, white and red.**
- `dungeon status --json` says which of your OpenCode settings can be copied, as `opencode.available`.

**Changed**

- `dungeon doctor` says what is wrong in place of what should be: "some changes are waiting for a restart".
- Settings have shorter names and explanations in the app and in `dungeon config`.

**Fixed**

- `dungeon code` without VS Code's `code` command fails with an error that other programs can show.
- After `dungeon import opencode --remove`, agents can write their own `AGENTS.md`, `agents` and so on in the
  dungeon. The container engine had left empty ones there that belonged to root.
- `dungeon import opencode --remove` no longer asks for a restart that would change nothing.
- `dungeon key` names the file it cannot read.

## 0.5.0

Still an early preview, and still a prerelease. Linux x64 is the tested platform; Windows 11 is new,
and macOS is experimental.

Install or upgrade on Linux:

```sh
curl -fsSL https://raw.githubusercontent.com/Dark-Roast-Cyber/dungeon/main/scripts/install.sh | sh
```

If you installed from source, use `dungeon update self` instead, and for the desktop app
`./scripts/install-local.sh --gui --replace` in your checkout. Then run `dungeon` or
`dungeon reload` once for each dungeon. Logins, sessions and files are kept.

**New**

- **An optional desktop app.** It shows your dungeons and creates, starts, restarts, updates and deletes
  them. It shares folders, reviews safe copies, opens agents in your terminal and has every setting. It also
  manages dungeons on other computers through your own SSH. It runs on Linux x64, Windows and macOS; on macOS
  only for dungeons on other computers. It runs the same commands you can type, and nothing needs it. On
  Linux, add it to your install with:

  ```sh
  curl -fsSL https://raw.githubusercontent.com/Dark-Roast-Cyber/dungeon/main/scripts/install.sh | sh -s -- --gui
  ```

  `--remove-gui` in place of `--gui` removes it. See [the guide](https://github.com/Dark-Roast-Cyber/dungeon/blob/v0.5.0/docs/guide.md#desktop-app).
- **`dungeon update self` also updates an installed release,** and the desktop app with it.
- **See what can be updated.** `dungeon update --check` shows newer versions of Dungeon and of the
  agents in each dungeon, with the command for each. It asks GitHub and npm, and changes nothing.
- **See what dungeons use.** `dungeon usage` shows the processor time, memory and processes of each running
  dungeon, and with `--disk` the size of its home, safe copies and system image. `--json` is for other programs.
- **More for other programs.** `dungeon status --json` describes one dungeon completely,
  `dungeon update --check --json` has the versions, and `dungeon list --json` says which dungeon is the
  default. See [architecture](https://github.com/Dark-Roast-Cyber/dungeon/blob/v0.5.0/docs/architecture.md#modules).
- **Change any setting from a terminal.** `dungeon config set KEY VALUE` and `dungeon config unset KEY`
  write `config.toml` for you, for everything, one dungeon (`-d NAME`) or one folder (`--folder PATH`).
  `--add` and `--remove` change lists. They restart nothing and say which running dungeons wait for a
  `dungeon reload`. `dungeon config set --help` lists the settings.
- **`dungeon config --json`** shows every setting to other programs.

**Changed**

- The terminal interface `dungeon-tui` is gone. The desktop app replaces it.
- **A container engine that hangs costs less time.** `dungeon list` asks about all dungeons at once.

**Fixed**

- `dungeon doctor` reports a mistake in `config.toml` with the rest of its checks, instead of stopping at it.
- Two `dungeon` commands at the same time no longer take each other's checks for running work, which led to
  a needless question before a restart.
- Commands that take a setting out of `config.toml`, such as `dungeon destroy`, leave its explanation there.
- A comment at the end of `config.toml` stays where it is when a command adds a section.

See the [guide](https://github.com/Dark-Roast-Cyber/dungeon/blob/v0.5.0/docs/guide.md) and
[what was tried on real systems](https://github.com/Dark-Roast-Cyber/dungeon/blob/v0.5.0/docs/validation.md).

## 0.4.4

Still an early preview, and still a prerelease. Linux x64 is the tested platform; Windows 11 is new,
and macOS is experimental.

Install or upgrade on Linux:

```sh
curl -fsSL https://raw.githubusercontent.com/Dark-Roast-Cyber/dungeon/main/scripts/install.sh | sh
```

If you installed from source, use `dungeon update self` instead. Then run `dungeon` or
`dungeon reload` once for each dungeon. Logins, sessions and files are kept.

**Changed**

- **Commands use the dungeon of the folder you are in.** In a folder that only one dungeon shares,
  commands without `-d`, such as `dungeon shell`, now use that dungeon instead of your default one.
  This includes `dungeon destroy`, which names the dungeon and asks first unless you add `--yes`.
  `-d` and `config.toml` still win.

See the [guide](https://github.com/Dark-Roast-Cyber/dungeon/blob/v0.4.4/docs/guide.md) and
[what was tried on real systems](https://github.com/Dark-Roast-Cyber/dungeon/blob/v0.4.4/docs/validation.md).

## 0.4.3

Still an early preview, and still a prerelease. Linux x64 is the tested platform; Windows 11 is new,
and macOS is experimental.

Install or upgrade on Linux:

```sh
curl -fsSL https://raw.githubusercontent.com/Dark-Roast-Cyber/dungeon/main/scripts/install.sh | sh
```

If you installed from source, use `dungeon update self` instead. Then run `dungeon` or
`dungeon reload` once for each dungeon. Logins, sessions and files are kept.

**New**

- **Output that is easy to scan.** Results, warnings, questions and the values to copy each look the
  same everywhere, also in what `connect` prints on another computer and in the installer.
- **Your OpenCode plugins from npm.** `dungeon import opencode --add plugins` also finds the npm
  packages in your OpenCode settings, shows them, and installs them in the dungeon once you agree.
  Their options are not copied, because they can hold keys.
- **Imported settings stay current.** After an import, opening OpenCode with `dungeon` offers later
  changes, plugins included, and `dungeon status` says when the copy is out of date. Dungeons that
  already have a copy keep it as it is until you run `dungeon --agent opencode --config follow`.
- **Signed release files.** `gh attestation verify FILE -R Dark-Roast-Cyber/dungeon` checks that a file
  was built by this repository's release workflow.

**Fixed**

- `connect --undo` could change backslashes in `~/.ssh/config` on systems such as Debian and Ubuntu.
- On Windows, the commands that `connect` prints broke for folders with spaces in their names.
- Control characters in folder names could reach the terminal.
- `dungeon help COMMAND` printed colors even with `NO_COLOR`.
- Replacing imported settings that could not be read made every later import fail.

See the [guide](https://github.com/Dark-Roast-Cyber/dungeon/blob/v0.4.3/docs/guide.md) and
[what was tried on real systems](https://github.com/Dark-Roast-Cyber/dungeon/blob/v0.4.3/docs/validation.md).

## 0.4.2

Still an early preview, and still a prerelease. Linux x64 is the tested platform; Windows 11 is new.

Install or upgrade on Linux:

```sh
curl -fsSL https://raw.githubusercontent.com/Dark-Roast-Cyber/dungeon/main/scripts/install.sh | sh
```

If you installed from source, use `dungeon update self` instead. Then run `dungeon` or
`dungeon reload` once for each dungeon. Logins, sessions and files are kept. Images of your own need
a rebuild to get your name on commits.

**New**

- **One-line install**, which also upgrades. It checks the download first and leaves your old version
  in place if anything is wrong.
- **Older Linux systems.** The Linux program runs on any x64 distribution, such as Ubuntu 22.04 and
  Debian 12. Before, it needed one as new as Ubuntu 24.04.
- **Commits from safe mode.** When an agent commits in a safe copy, `dungeon apply` offers the commits
  as a branch, such as `dungeon/app`. Your files and current branch stay as they are. Answer `n` to
  write the files instead, as before. Copies made with 0.4.1 or earlier only bring back files.
- **Your name on commits.** Commits made in a dungeon carry the name and email from your own Git
  settings. A name set in a project or in the dungeon still wins. `git_identity = false` in
  `dungeon config edit` turns this off.

**Fixed**

- Git in a safe copy showed links and credential files that were left out as deleted, so agents
  committed that.
- In a safe mode folder, `run`, `exec`, `shell` and `code` started in the dungeon's home when it had
  other folders too. They now work in the copy.

See the [guide](https://github.com/Dark-Roast-Cyber/dungeon/blob/v0.4.2/docs/guide.md) and
[what was tried on real systems](https://github.com/Dark-Roast-Cyber/dungeon/blob/v0.4.2/docs/validation.md).

## 0.4.1

Still an early preview, and still a prerelease. Linux x64 is the tested platform; Windows 11 is new.

**Upgrading from 0.4.0:** run `dungeon` or `dungeon reload` once for each dungeon. Logins, sessions
and files are kept. Your defaults move to a new settings file by themselves. Images of your own need
a rebuild with `--build-arg DUNGEON_HOME=$HOME`.

**New**

- **Simpler sharing.** `dungeon share PATH` and `unshare PATH` apply at once. Folders appear at the
  same path as on your computer, so copied paths and Git worktrees work on both sides.
- **Safe mode.** `dungeon --safe PATH` lets agents work on a private copy. `dungeon diff` shows the
  changes, `apply` brings them back after you agree, and `discard` deletes the copy.
- **One optional settings file.** `dungeon config edit` opens it with every setting explained.
- **Desktop apps and other computers.** `dungeon connect` prints one line to paste, sets up SSH and
  offers to set up Claude Desktop, VS Code and OpenCode Desktop. Each computer gets its own key,
  which only reaches that dungeon.
- **Agents that outlive the terminal.** OpenCode does this always. `keep_running = true` does it for
  Claude Code and Codex.
- **Limits, all off by default.** `dungeon network` limits what a dungeon can reach (Podman only).
  `git_guard`, `no_nested_containers` and `pids_limit` narrow the rest.
- **Help when stuck.** `dungeon doctor` looks for problems, `status` names the next step, mistyped
  commands get a suggestion, and `dungeon completion install` sets up Tab.
- **Start after a reboot.** `dungeon config boot` sets it up.
- **Windows 11.** `dungeon.exe` sets up its own WSL and runs the same commands there.
- `dungeon list --json` for other programs, and an optional terminal interface, `dungeon-tui`,
  installed separately.

**Fixed**

- With Podman or Docker stopped, `dungeon destroy` deleted a dungeon's settings and reported success,
  while its container and home stayed behind.
- `tunnel` also reaches services that listen only on `::1`.
- `import opencode` leaves out plugins that need files the dungeon does not have; OpenCode retried
  them without end.

**Changed**

- `y` answers every question, except that stopping running work and deleting a dungeon or safe copy
  take the whole word `yes`. `--yes` never stops running work.
- `dungeon update` updates the dungeon: agents and system image. `dungeon update self` is for Dungeon
  itself, if built from source.
- With Podman, set-user-ID programs and device files in shared folders have no effect.
- `--agent` replaces `--harness`; the old name still works. These commands are gone:

  | Before | Now |
  | --- | --- |
  | `attach` | `dungeon`, or OpenCode Desktop through `dungeon connect` |
  | `connect ssh`, `connect vscode`, `connect key` | `ssh`, `code`, `key --add` |
  | `connect opencode`, `connect info` | `connect local`, or the SSH lines in `status -v` |
  | `project add`, `project remove`, `project list` | `share`, `unshare`, `list` |
  | `project add --copy`, `project remove --delete-copy` | `--safe PATH`, `discard` |

See the [guide](https://github.com/Dark-Roast-Cyber/dungeon/blob/v0.4.1/docs/guide.md) and
[what was tried on real systems](https://github.com/Dark-Roast-Cyber/dungeon/blob/v0.4.1/docs/validation.md).

## 0.4.0

Redesign: OpenShell is replaced by direct rootless Podman or Docker guests.
Breaking change: OpenShell-era configurations and guests are neither read nor migrated.

- `dungeon [PATH]` creates or resumes a dungeon, asks before sharing a new path,
  and installs missing harnesses. `-d NAME` selects a separate home and identity.
- `login` installs the requested harness on demand. Browser logins can forward a
  detected OAuth callback temporarily. Codex defaults to device authentication.
- OpenCode uses a private stable attach client with host npm. Plugins and custom
  tools require explicit import.
- Quieter terminal output: image builds and npm installs show one progress line
  and replay their output only on failure; `dungeon --verbose ...` streams it. Colour is used
  only on a terminal without `NO_COLOR` or `TERM=dumb`. Setup offers Codex browser
  sign-in (`--auth browser`) for organisations that disable device codes.
- `dungeon connect` offers a menu grouping terminal sessions (SSH shell, OpenCode TUI)
  apart from SSH client setup. It accepts numbers or names. It also accepts direct
  `connect ssh|attach|opencode|vscode|info|key` destinations that reuse existing commands
  and start an existing stopped guest. On a terminal it can create a missing dungeon
  after `yes`, using no projects and a generated key. `defaults.json` `connect` sets the
  menu's first entry. `code` explains Remote SSH setup when VS Code's CLI is missing.
  `connect opencode` prints one pasteable `ssh -F CONFIG dungeon-NAME` line on stdout
  for OpenCode Desktop's "Host or SSH command" field.
- `key --add` without a file offers a choice of your `~/.ssh` Ed25519 public keys.
  It installs the key with `ssh-copy-id` on a running guest, falling back to the engine,
  and prints connection details for SSH GUI clients such as OpenCode servers.

- One Rust CLI drives the engine CLI through a single command boundary. `init`
  auto-selects a usable Podman, then Docker, with `--engine` / `DUNGEON_ENGINE`.
- A persistent home volume keeps harnesses, logins and sessions across `down`,
  `recreate` and `update system`. `destroy` deletes it.
- Explicit live projects (`project add/remove`) mount at `/workspace/NAME`. Host
  home, its ancestors and credential directories are refused. `project add --readonly`
  mounts read-only. `project add --copy` takes a one-time private copy (no symlinks,
  special files or credential names) that the guest writes instead of the source;
  it persists across `recreate` and is deleted only by `project remove --delete-copy`
  or `destroy`.
- `import opencode` copies reviewed static OpenCode entries to a private snapshot
  mounted read-only. Credentials, databases and JSON configs (unless named) are excluded.
- Key-only `sshd` runs as the guest user on host `127.0.0.1`, with a per-environment key,
  a pinned host key, `ssh`, `ssh-config`, `key --rotate`, `tunnel` and `code` (VS Code Remote SSH).
- `update harness` installs or updates OpenCode, Claude Code and Codex in the guest home.
  `update system` rebuilds the image fresh. `login` runs vendor login in the guest.
  `status` reports state, reachability and login guidance.
- `attach` runs a password-protected guest OpenCode server and the host UI through an SSH tunnel.
- Removed: OpenShell setup/doctor/policy, copy/upload/export, owned execution,
  the machine JSON interface, `uninstall`, `versions`, the reviewed image recipe in
  `images/agent`, Neovim imports and `cli.json` preference seeding.

## 0.3.0

First Rust engineering preview, replacing the Python implementation in v0.0.1.
The supported runtime path is Linux. Native builds for macOS and Windows do not
establish runtime support or containment certification. Dungeon is not audited.

### Environments and daily use

- One Rust binary manages private schema-2 project bindings, scope review,
  configuration editing, setup, diagnostics and lifecycle. Project files cannot
  authorize their own policy or mounts.
- Run OpenCode, Claude Code, Codex or image-provided tools in plain rootless Podman
  or standard Docker CE containers. OpenShell 0.0.116 remains optional for hard
  Landlock/network policy, copy/export, SSH, forwarding and host OpenCode attachment.
- New human bindings default to reviewed live project access. Explicit/legacy
  copy mode retains one-time upload, reviewed three-way export, transfer locks and
  retained recovery material. Stop/resume preserves guest files, login and sessions.
- New Linux Podman bindings default to disabled per-workload SELinux separation
  without host relabeling. Select `--selinux-isolation private` for the extra
  MCS boundary. Host SELinux stays unchanged; historical configs/fingerprints stay
  private. Docker and OpenShell refuse disabled mode. See
  [security controls](https://github.com/Dark-Roast-Cyber/dungeon/blob/v0.3.0/docs/security-controls.md).
- Optional reviewed OpenCode/Neovim imports remain read-only; native auth/session
  databases are excluded. Guest-native login is separate from named providers.
  Replacing a guest to change its image or SELinux mode loses guest-only state.

### Automation, hardening and distribution

- Schema-1 lifecycle JSON and OpenShell workload-byte JSONL reuse the same runtime.
  Runtime progress stays on stderr; workload streams and exit status are preserved.
  Opt-in owned execution assists cleanup, not stronger containment.
- Identity/policy checks refuse drift; uninstall refuses foreign bindings and
  removes only reviewed resources. Inspected network protocols require explicit
  `enforcement=enforce`; unknown or mistyped selectors refuse.
- The optional unpublished image recipe pins OpenCode 2.2.7, patched Node22.23.4,
  Claude Code, Codex, Neovim and Rust. Build/select it explicitly; it is not the
  mutable upstream default and is not upgraded during launch.
- Tag-gated native archives include SHA-256 checksums and reviewed release notes.
  Rust, lockfile, npm manifests and launcher dependency pins must agree before
  publication. npm tarball assembly is tested; registry publication is not enabled.

### Known limitations

- OpenShell 0.1.x remains gated pending the full port and native qualification.
  The SELinux toggle does not enable it or relax OpenShell's hard policy.
- Imported newer OpenCode configuration can fail in the older CLI supplied by
  upstream `base:latest` ([#47](https://github.com/Dark-Roast-Cyber/dungeon/issues/47)).
  The image tag does not imply the latest agent. Prefer imports disabled until
  the selected image/config combination is validated.
- Historical and OpenShell `cli.json` imports are read-only and can block UI
  preference writes ([#48](https://github.com/Dark-Roast-Cyber/dungeon/issues/48)).
  New plain-container selections copy it once into guest-owned writable state;
  native OpenCode UI acceptance remains outstanding. The host source is never
  made writable.
- The current Fedora/Podman disabled/private SELinux and full-container gates pass;
  older exit137 observations remain undiagnosed, not generally fixed by this release.
  Evidence is combination-specific. Desktop, EDR, remote-host and broader-platform
  claims remain unvalidated; Sandcastle and Telltale are not integrated.

## 0.0.1

Initial Python engineering preview around OpenShell 0.0.116 with explicit config/upload, OpenCode/Claude/Codex execution, VS Code/SSH attachment, policy drift checks, and in-guest Telltale diagnostics.
