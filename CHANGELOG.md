# Changelog

## Unreleased

- When Podman or Docker does not work, commands say so instead of calling the dungeon
  "not started yet". Before, `dungeon destroy` then deleted its settings and reported
  success, while the container and its home stayed behind.
- Experimental, off by default: `dungeon task run|start|status|result|continue|end` runs an agent's
  commands in a throwaway container, on a copy of a folder and without logins, and returns the exit
  code, log and a patch. You allow it and set its limits under `[tasks]` in `config.toml`. See the
  [guide](docs/guide.md#let-agents-run-commands-in-a-container-of-their-own).
- `dungeon list --json` prints your dungeons, their state and shared folders for other programs.
- An optional [terminal interface](tui/README.md), `dungeon-tui`, installed separately. It is
  not part of releases.
- Removed commands that did the same as another one:

  | Before | Now |
  | --- | --- |
  | `attach` | `dungeon`, or OpenCode Desktop through `dungeon connect` |
  | `connect ssh`, `connect vscode`, `connect key` | `ssh`, `code`, `key --add` |
  | `connect opencode`, `connect info` | `connect local`, or the SSH lines in `status -v` |
  | `project add`, `project remove` | `share`, `unshare` |
  | `project add --copy`, `project remove --delete-copy` | `--safe PATH`, `discard` |
  | `project list` | `status`, `list` |

  The `connect` setting is gone. `~/.config/dungeon/client`, which
  `attach` installed, can be deleted.
- One settings file, `~/.config/dungeon/config.toml`, for every dungeon, one dungeon or a folder.
  `dungeon config edit` opens it, with every setting explained and commented out. It then checks
  the file and offers to restart running dungeons. The file is optional. It replaces
  `defaults.json`, which is converted once and kept as `defaults.json.old`. See the
  [guide](docs/guide.md#settings).
- `keep_running = true` in `config.toml` (off by default) keeps Claude Code and Codex working when
  you close the terminal; run `dungeon` there again to return. `dungeon status` lists them, and with
  it on `dungeon stop` asks before stopping them. See the
  [guide](docs/guide.md#close-the-terminal-and-come-back).
- Fixed: `dungeon-session` over SSH could open another folder's Claude Code or Codex session. Each
  folder now has its own after one `dungeon reload`.
- Fixed: with changes waiting for a restart, `dungeon` could open an agent on the files of a folder
  shared before. It now says that the folder needs a restart first.
- `destroy` and `discard` name the work still running before they ask.
- `y` is enough to answer a question. Stopping running work, and deleting a dungeon or safe
  copy, still take the whole word `yes`.
- Two commands at the same time no longer undo each other's changes to a dungeon, such as a
  folder shared in one terminal while another was signing in. If both change the same thing, the
  second one says so and changes nothing.
- `dungeon diff` shows what changed in the files, not only their names.
- `dungeon discard` restarts the dungeon by itself, as `unshare` does. It still asks before stopping
  running work.
- After an upgrade, the restart removes the system image it replaced, about 480 MB.
- `dungeon list` says in words whether each dungeon runs and how each folder is shared, as
  `status` does. Engine and SSH port are in `dungeon status -v`.
- `unshare`, `diff`, `apply` and `discard` accept the path of a folder that is both shared and
  copied, and list the choices when they do not find yours.
- `ssh` and `code` start a stopped dungeon. `dungeon -v --safe PATH` names the files left
  out of the copy.
- SSH names include the computer, as in `dungeon-default.xps15`, so apps can use dungeons
  on several computers. Connections set up before keep working; run `dungeon connect`
  again for the new name. The prompt shows it after the next `dungeon reload`.
- `connect remote` prints one line to paste instead of a long block. The line fetches the
  setup script over SSH and runs it; `connect remote --script` shows the script.
- Each connected computer gets an SSH key of its own for each dungeon. On this host that key
  only passes through to the dungeon; before, desktop apps needed a key that opened your whole
  account. To move a connected computer over, see the
  [guide](docs/guide.md#connect-apps-and-other-computers).
- Connecting offers to set up Claude Desktop, VS Code and OpenCode Desktop on that computer.
  `connect remote --undo` and `connect local --undo` disconnect it again, and
  `key --remove FILE.pub` revokes one key.
- `config boot` now works with Podman before 5.8, whose restart service skips dungeons.
- Clearer messages for a cancelled sign-in, an agent that is not installed, a folder that
  does not exist, and a key that is not Ed25519.
- Windows 11, new: `dungeon.exe` sets up its own WSL
  distribution and runs the same commands there, with Windows paths. See the
  [guide](docs/guide.md#windows).
- `dungeon init --git-guard` (off by default) keeps `.git/config`, `.git/config.worktree`
  and `.git/hooks` of shared repositories read-only in the dungeon, so agents cannot plant
  commands that host Git runs. Commit, branch, merge, rebase, fetch, pull and push still work.
- `dungeon network` (Podman only) limits what a dungeon can reach: `--localhost`,
  `--local-network` and `--internet` turn on or off, and `--allow` and `--block` take addresses and
  ranges. Everything stays allowed by default. See the [guide](docs/guide.md#limit-the-network).
- `dungeon init --no-nested-containers` (off by default) keeps programs in the dungeon from
  making containers or sandboxes of their own, which exposes less of your kernel. Codex's own
  sandbox does not work with it. See the [guide](docs/guide.md#exposing-less-of-your-computers-kernel).
- With Podman, set-user-ID programs and device files in shared folders have no effect in the
  dungeon. Existing dungeons ask for one `dungeon reload`.
- `dungeon init --pids-limit N` optionally caps a dungeon's processes. Existing
  dungeons change only when you turn a limit on in `config.toml` and `reload`.
- CI creates a real dungeon with rootless Podman and Docker CE and checks its effective
  settings (`scripts/live-check.sh`).
- Changed: projects appear at their host path in the guest, and the guest's own home
  has the host home's path, so `~/PATH`, Git worktrees and copied paths work on both
  sides. `/workspace/NAME` and `/home/dungeon` remain as links. Existing dungeons
  switch on their next `reload`. Custom images need a rebuild with
  `--build-arg DUNGEON_HOME=$HOME`.
- Settings directories such as `~/.config/opencode` can be shared live by naming them.
- `import opencode` leaves out plugins and tools that import host files the guest
  doesn't have, which OpenCode would retry without end, and keeps scripts
  executable. `doctor` reports how often a plugin failed.
- Changed: `dungeon update` now updates the selected dungeon.
  `dungeon update self` rebuilds the CLI.
- Changed: `dungeon` opens OpenCode with the guest's client on the background
  service OpenCode Desktop uses, so sessions survive closing the terminal.
- `dungeon share PATH` and `dungeon unshare PATH` share a folder, optionally
  `--read-only`, and apply it at once.
- `dungeon reload` applies changed settings. `dungeon update` also updates the agents
  and rebuilds the system image; `dungeon update agent` updates only the agents.
- `dungeon status` is a few plain lines, what a reload would change, the next step and
  your other dungeons; `-v` shows the details. Installing names dungeons to reload.
- A command typed without what it needs shows its options and examples, and a mistyped
  one suggests the right name. `dungeon COMMAND --help` explains any command.
- Output that is cut short, as by `head`, no longer ends in a crash message.
- Messages say what something means for you, whose files or home they are about, and what
  to run next. Restart prompts name the folders agents can edit.
- Changed settings are described in words, `--verbose` shows the container options, and
  notes that can wait appear after the agent closes.
- `dungeon completion install` sets up tab completion for commands, dungeons and
  shared folders.
- `dungeon help` shows the everyday commands and `dungeon help --all` the rest.
- `--agent` replaces `--harness` and `update agent` replaces `update harness`. The old
  names still work.
- Stopping running sessions always needs a typed `yes`, even with `--yes`.
  `-y` is short for `--yes`, which now also approves changed settings.
- Updating OpenCode restarts its background service unless an agent is working.
- Containers restart unless stopped, and `dungeon config boot` starts them after a
  reboot. Existing dungeons need one `reload` for this.
- `dungeon --version` includes the commit it was built from.
- `dungeon config` shows your defaults; `dungeon config agent NAME` changes the agent.
- With one dungeon, commands use it without `-d`. `dungeon config default NAME` chooses
  one when you have several.
- The first run offers to share the current folder, and picks an agent by number.

- Sign-in from an SSH session explains how to finish with a browser on another
  computer instead of telling you to open the URL on the host.
- `tunnel` connects to `localhost` in the dungeon, so it also reaches a service that listens
  only on `::1`, such as OpenCode's OAuth callback.
- `import opencode` skips hidden directories and `__pycache__` inside selected
  directories, and offers to recreate an existing guest on a terminal.
- Bare `dungeon` names other dungeons that already mount the current directory.
  It still opens the selected one.
- On a terminal, `dungeon` shows which container settings changed and recreates
  after a typed `yes` instead of stopping with an error.
- `defaults.json` accepts `dungeon`, globally or per directory, to choose the
  dungeon used without `-d`. `dungeon -d NAME PATH` records it for PATH.
- `import opencode --add ENTRY...` extends the current selection.
- The import review counts Markdown, JSON, YAML and text files per directory and
  lists everything else. `--verbose` lists every file.
- `dungeon` offers once per dungeon to connect desktop apps and other computers.
  `connect remote` and `connect local` print one command to paste: it sets up SSH as
  `dungeon-NAME`, tests it, and shows how to open each agent in OpenCode Desktop,
  Claude Desktop, ChatGPT Desktop, VS Code or a terminal. Another computer is
  reached by DNS name or IP address. `key --add -` reads a key from standard input.
- The guest image includes tmux and `dungeon-session`, which keeps Claude Code and
  Codex running when an SSH connection drops and copies to your own clipboard.
  Existing dungeons need one `reload`.
- Safe mode: `dungeon --safe PATH` opens the agent in a private copy.
  `dungeon diff` lists what it changed, `dungeon apply` writes that to PATH
  after a typed `yes`, and `dungeon discard` deletes the copy. `.git`,
  credential-like names and files that also changed on the host are never
  written. Reopening a copy brings in host changes the guest did not touch.
- `start`, `stop` and `ls` are aliases for `up`, `down` and `list`.
- `dungeon doctor` checks the host and the selected dungeon without changing
  anything, including plugins OpenCode failed to load in the guest.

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
