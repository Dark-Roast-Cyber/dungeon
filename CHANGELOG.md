# Changelog

## Unreleased

- `dungeon init --git-guard` (off by default) keeps live projects'
  `.git/config`, `.git/config.worktree` and `.git/hooks` read-only in the guest,
  and makes `.git` its own mount point, so guest code cannot plant commands that
  host Git runs (such as `core.fsmonitor`). Guest Git can still commit, branch,
  merge, rebase, fetch, pull and push; changes to repository configuration
  (`git remote add`, upstream tracking) run on the host.
- `dungeon init --pids-limit N` optionally caps a guest's processes. No limit
  is set by default.
- `dungeon tunnel` connects to guest `localhost`, so services on `::1` work.
- Both options are stored in `config.json` and are part of the spec digest;
  existing guests are unchanged unless you turn one on and `recreate`.
- Docs: where to put the SSH `Include` line, what the guest can reach on the
  network, and what `label=disable` means in practice.
- `dungeon list --json` prints each dungeon's configuration, container state and
  whether it needs `recreate`, for other programs to read.
- Experiment: [`tui/`](tui/README.md), a separate terminal interface that reads
  that output and runs the `dungeon` command. It is not part of releases.
- When the engine is stopped or unreachable, commands say so instead of calling the
  guest absent. `destroy` previously removed the configuration and reported success
  while the container and its home volume stayed behind.
- CI: a `live-guest` job creates a real guest with rootless Podman and Docker CE
  and checks its effective settings (`scripts/live-check.sh`).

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
