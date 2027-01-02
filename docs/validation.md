# Validation

What has been tried on real systems, and what has not. Update the row you retest instead
of adding a section; older results are in this file's Git history.

## Results

Each cell is the last date something passed there. **No** means not tried; **–** means it
does not apply.

- **Linux**: Fedora 44, rootless Podman 5.8, SELinux enforcing.
- **Docker**: 29.1.3, rootful, in a disposable Ubuntu 26.04 system. Never as a daily engine.
- **In CI**: Docker CE and rootless Podman on GitHub's Ubuntu runner, on every change.
- **Windows**: Windows 11 Pro x64 with WSL 3.0.5, one computer, an administrator account.

| What | Linux | Docker | Windows |
| --- | --- | --- | --- |
| First run: choose an agent, share, build, install, open | 2026-12-27 | 2026-12-27, build and install only | 2026-12-23 |
| File ownership and access (read/write, read-only) | 2026-12-27 | 2026-12-27 | 2026-12-23, read/write only |
| Git and worktrees in a shared folder | 2026-12-22 | No | 2026-12-23, no worktree |
| Safe mode: `diff`, `apply`, conflicts, `discard` | 2026-12-27 | 2026-12-27, making the copy | No |
| Safe mode: commits as a branch, with Claude Code signed in | 2026-12-30 | No | No |
| Your Git name on commits, over `exec` and SSH, and turned off | 2026-12-30 | No | No |
| `share`, `unshare`, `reload`, also with work running | 2026-12-27 | 2026-12-27, `reload` only | 2026-12-23, `share`; 2026-12-30, `reload` with nothing running |
| `update` | 2026-12-27 | No | No |
| Upgrade a dungeon made with 0.4.0 or 0.4.1: files, SSH, settings kept, old image removed | 2026-12-30 | No | 2026-12-30, from a 0.4.0 build; the old image was not checked |
| `scripts/install.sh`: installs 0.4.3 in clean Ubuntu 24.04, Debian 12, Fedora 44 and Alpine containers; its signed files pass `gh attestation verify` | 2026-12-31 | – | – |
| `stop`, then `ssh` starts it again | 2026-12-28 | No | No |
| SSH with Dungeon's key, key rotation | 2026-12-27 | 2026-12-27 | 2026-12-23, no rotation |
| Your own SSH key: add, use, revoke | 2026-12-27 | No | No |
| `tunnel`, also to a server on `::1` | 2026-12-28 | In CI | No |
| Git guard, process limit, no capabilities (`scripts/live-check.sh`) | 2026-12-28 | In CI | No |
| `--no-nested-containers`; `nosuid,nodev` mounts (Podman only) | 2026-12-29 | 2026-12-29, in a container on Fedora | No |
| `network`: each limit, allow and block, SSH, a restart by the engine | 2026-12-29 | Refused | No |
| `config.toml`: limits for every dungeon and one of them, after a `reload` or from `config edit` | 2026-12-29 | No | No |
| Sharing `~/.config/opencode` live | 2026-12-22 | No | 2026-12-27, read-only |
| `import opencode`, with a broken plugin | 2026-12-27 | No | No |
| `import opencode --add plugins` with npm plugins, running and stopped, one failing; OpenCode 2.7.0 uses them without a restart | 2026-12-31 | No | No |
| Following imported plugins: nothing changed, a changed file declined and accepted, the line in `status`; plugins switched off in the list | 2026-12-31, synthetic settings, OpenCode 2.7.0 | No | No |
| An agent writes, runs and tests code | 2026-12-27, OpenCode | No | 2026-12-23, a shell command only |
| Sign-in: cancelled, for each agent | 2026-12-27 | No | No |
| Sign-in: completed | Claude Code, 2026-12-28; not yet checked after a `reload` | No | No |
| Claude Code in `dungeon-session` survives a lost connection | 2026-12-27 | No | No |
| `keep_running`: close the terminal and return, locally and over SSH, also to a safe copy | 2026-12-30, stand-in agents | No | No |
| `connect local`, then the system's own `ssh` | No | No | 2026-12-23 |
| Tab completion | Bash and Zsh; fish on Ubuntu 26.04 | – | 2026-12-27, PowerShell 5.1 |
| Comes back without anyone starting it | Podman 4.9.3 system, 2026-12-27 | Docker service restart, 2026-12-27 | `wsl --terminate`, then the sign-in command, 2026-12-23 |
| Stays online for days | 5 days, 2026-12-28 | No | 2 days 20 hours, 2026-12-26 |
| `usage`: processor time, memory, processes and disk space (`scripts/live-check.sh`) | In CI | In CI | No |
| Desktop app, a dungeon's whole life (`gui/src/live.rs`): create, share, safe copy, settings, restart, delete | 2027-01-01, here and over SSH to the same computer | 2027-01-01, also SSH keys, OpenCode settings, disk space and the check for problems | No |
| Desktop app in a window: installed with `install-local.sh --gui`, opens a shell in kitty | 2027-01-01, only under Xvfb | – | No |
| `destroy` leaves nothing behind | 2026-12-28 | 2026-12-27 | No |

### Reaching a dungeon from another computer

`connect remote`, pasted there, followed by that system's own `ssh`. Since 2026-12-28 it
prints one line that fetches the script, and since 2026-12-29 each computer gets its own key;
every row has tried both.

| From | To a Linux host | To a Windows host |
| --- | --- | --- |
| Linux | 2026-12-29, a Fedora desktop; 2026-12-30, a container, and `--undo` | 2026-12-30, a container, also that the key opens nothing but the dungeon, and `--undo` |
| macOS 27.2 | 2026-12-30, also that the key opens nothing but the dungeon, and `--undo` | No |
| Windows 11, Git Bash | 2026-12-30, then also Windows' own `ssh`, that the key opens nothing but the dungeon, and `--undo` | No |

### Apps

| App | Result |
| --- | --- |
| OpenCode in a terminal | Works, 2026-12-28 |
| Claude Code and Codex in a terminal | Open to their sign-in screens, 2026-12-22 |
| VS Code 1.151 on Linux | From a container, `connect` installed its Remote - SSH extension and VS Code opened a shared folder in a Podman dungeon with the computer's own key, 2026-12-30. Automatic port forwarding was not tried |
| OpenCode Desktop 2.3.2 on macOS | Added the dungeon as an SSH server, opened a shared folder, and an agent wrote a file there, 2026-12-31. The dungeon had 2.7.0, so the app replaced it with 2.3.2 first. Matching versions were not tried |
| Claude Desktop, ChatGPT Desktop | Not tried. Only their SSH connection was. On macOS `connect` also added the dungeon to Claude's settings, and `--undo` removed it, 2026-12-30 |

## Not tried anywhere

- The desktop app in a window on a real desktop: Fedora, macOS or Windows.
- Whether a completed sign-in survives `reload` and `update`; completing one for OpenCode or Codex.
- `keep_running` with a signed-in Claude Code or Codex, and logging out of the computer with it on.
- Restarting a physical computer, and signing in to Windows after a restart.
- Docker as the daily engine, Docker rootless and custom images.
- A home outside `/home`.
- On Windows: an account that is no administrator, PowerShell 7, `connect remote` typing a
  Windows password, sleep, and the `Windows live` workflow.

## What the checks found

Worth knowing before changing these parts:

- **Podman before 5.8** has a restart service that skips `unless-stopped` containers.
  `config boot` adds a user drop-in limited to Dungeon's label.
- **Ubuntu's Podman** lacks `catatonit` by default; the Windows `setup.sh` installs it.
- **`umask 077` in the entrypoint** once leaked into SSH sessions and made project files
  private. It is limited to key setup.
- **An SSH server refuses a computer for a while** after repeated failed logins, so
  `connect remote` checks the login once.
- **"Too many authentication failures"** comes from the SSH agent offering its keys first.
  Dungeon's own SSH config turns the agent off.
- **WSL ends background processes** with the SSH session that started them, unless they are
  detached. `keep-awake` is.
- **Writing many small files** from WSL to a Windows drive is about 9 times slower.
- **Codex 0.180.0** runs commands with `bwrap`, which fails with "Creating new namespace
  failed" under `--no-nested-containers`. It works in a Podman dungeon without it.
- **This computer has many addresses**: with only `host.containers.internal` left out, a guest
  that may reach the local network still reached host services at the Wi-Fi and libvirt addresses.
  Network limits leave out all of them.
- **A plain second Podman network** let a guest reach containers on other networks, which the
  default (pasta) does not. `isolate=strict` stops that.
- **A `-NAME` entry in OpenCode's `plugins`** (2.7.0) matches only the ID that a plugin's code exports, as
  `ID`, `PREFIX.*` or `*`. The name of its file, folder or package has no effect.
- **Host services** (Podman 5.8 with pasta, 2026-12-29): one listening on all addresses answers
  at `host.containers.internal`; one on `127.0.0.1` or `::1` does not.
- **SELinux**: the guest's PID 1 ran as `container_runtime_t` on the Fedora host, because
  Dungeon turns labels off. See [SECURITY.md](../SECURITY.md#container-settings).

## Automated checks

CI runs formatting, Clippy with warnings denied, the Rust and Node tests, native builds for
four targets and the npm packaging. Its `live-guest` jobs create a real dungeon with Podman
and with Docker CE and read its settings back from the engine and from inside. `tests/cli.rs` and `tests/windows.rs` run the real
program against fake `podman`, `docker`, `ssh` and `wsl.exe` programs. They check the
commands Dungeon runs and the state it keeps. They say nothing about a real engine, an app
or how well a container isolates.

The [0.4.1 release archives](https://github.com/Dark-Roast-Cyber/dungeon/releases/tag/v0.4.1)
matched their checksums. The one for Linux x64 passed `scripts/live-check.sh` on Fedora 44 with
Podman.
The macOS build is only compiled and asked for its version.
