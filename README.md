# Dungeon

Run **OpenCode, Claude Code, or Codex** in a persistent Podman or Docker
container. Choose which projects to share. Your tools, logins, and sessions
survive container rebuilds.

```sh
dungeon                 # Open or resume your default dungeon
dungeon ~/src/app       # Open a project after approving live access
dungeon share ~/notes   # Share another folder with it
dungeon -d work         # Use a separate home, login, and SSH key
```

**[Linux preview](https://github.com/Dark-Roast-Cyber/dungeon/releases/tag/v0.4.0)** · [Security boundary](SECURITY.md) · [Documentation](docs/README.md) · [Agent Archaeology](https://agentarchaeology.ai/)

## Install

Dungeon 0.4.0 is a [Linux engineering preview](https://github.com/Dark-Roast-Cyber/dungeon/releases/tag/v0.4.0)
(a GitHub prerelease). Dungeons need a Linux host with:

- your normal, non-root user;
- **rootless Podman** (preferred) or **Docker CE**; and
- an OpenSSH client (`ssh`, `ssh-keygen`).

Windows support is new and not yet released; see [Windows](docs/guide.md#windows).
macOS is not supported; CI only builds that binary and checks its version. The Linux x64 archive requires glibc 2.39 or
newer. On older systems, use the source build below.

**Linux x64 release archive.** Paste this whole block. It stops at the first
failure, verifies the archive against the release's separate `SHA256SUMS`,
extracts only `dungeon` and never replaces an existing file.

```sh
(
  set -eu
  v=0.4.0 bin="$HOME/.local/bin"
  a="dungeon-$v-linux-x64.tar.gz"
  base="https://github.com/Dark-Roast-Cyber/dungeon/releases/download/v$v"
  if [ -e "$bin/dungeon.source" ] || [ -L "$bin/dungeon.source" ]; then
    echo "refusing: $bin/dungeon.source is a source-install receipt" >&2; exit 1
  fi
  mkdir -p "$bin"
  tmp="$(mktemp -d "$bin/.dungeon-install.XXXXXXXX")"
  trap 'rm -rf "$tmp"' EXIT
  cd "$tmp"
  curl -fLO "$base/$a"
  curl -fLO "$base/SHA256SUMS"
  awk -v f="$a" '$2 == f' SHA256SUMS | sha256sum -c -
  tar -xzf "$a" dungeon
  chmod 0755 dungeon
  ln -T "$tmp/dungeon" "$bin/dungeon"
)
```

`ln` fails if `~/.local/bin/dungeon` already exists. To upgrade, inspect and
remove the old binary, then rerun with the new version in `v`. A
`dungeon.source` receipt marks a source install, and `dungeon update self` would
rebuild from that checkout. Remove the receipt only if you are switching to
archives. Archive installs update by rerunning this block, not `dungeon update self`.

**From source** (also needs Git and Rust):

```sh
git clone https://github.com/Dark-Roast-Cyber/dungeon.git
cd dungeon
./scripts/install-local.sh
```

Then make sure `~/.local/bin` is on your `PATH`, for example
`export PATH="$HOME/.local/bin:$PATH"`.

This preview replaces OpenShell. It doesn’t migrate old configurations or
containers. See [installation and removal](docs/distribution.md).

## Quick start

1. Run `dungeon` in your project folder and choose a coding agent. Dungeon
   remembers your choice and offers to share that folder. It then creates the
   container and installs the agent, showing one progress line per task. Use
   `dungeon --verbose` to see the full build and npm output.
2. Sign in inside the container or press Enter to skip. You can sign in later
   with `dungeon login claude`, for example.
3. To also use desktop apps or another computer, choose where they run and
   paste the command Dungeon prints. Press Enter to skip.
4. Run `dungeon ~/src/app` to open a project. It has the same path in the
   container. Dungeon asks before sharing a new directory, and never shares one on
   its own.

**Live access lets the agent edit your host files immediately.** That is the
default, and it includes `.git`, whose settings and hooks your own Git runs. For a
repository you don't trust, see the [Git guard](docs/guide.md#repositories-you-dont-trust).
Two other modes keep the host files out of reach:

| Access | Command | Where edits go |
| --- | --- | --- |
| Live | `dungeon ~/src/app` | Straight to the host |
| Safe | `dungeon --safe ~/src/app` | To a private copy, until you apply them |
| Read-only | `dungeon share ~/src/docs --read-only` | Writes are blocked |

`dungeon share PATH` shares a folder without opening an agent, and `dungeon unshare
PATH` stops. Both restart the dungeon to apply it. If work is running, Dungeon asks first, or
saves the change for the next `dungeon reload`. Share a folder again with or without
`--read-only` to change its access.

A shared folder has the same path in the container, so `~/src/app` means the same in
both. The rest of the container's home is its own: `~/.config` and `~/.claude` there
are not yours, unless you share a folder such as `~/.config/opencode` by name. See
[shared folders](docs/guide.md#shared-folders) and [safe mode](docs/guide.md#safe-mode).

## Connect your apps

```sh
dungeon connect
```

Choose another computer or this one, then paste what it prints there. It sets up
SSH and shows how to open each agent: OpenCode Desktop, Claude Desktop, ChatGPT Desktop,
VS Code or a terminal. See [connecting](docs/guide.md#connect-apps-and-other-computers).

## Keep a dungeon running

A dungeon is meant to stay up for weeks. Leave it running, connect from
OpenCode Desktop or a terminal, and refresh it in place:

```sh
dungeon reload   # apply changed settings and restart
dungeon update   # also update the agents and rebuild the system image
```

`update` builds the new image while the old container keeps running, then swaps
them. Logins, sessions and the dungeon's home are kept, and OpenCode's
background service is started again if it was running. Clients reconnect.

If work is running, Dungeon lists it and asks before stopping it. `-y` never
answers that question, and without a terminal the command stops with an error.
An idle OpenCode service or Desktop connection doesn't count as work.

`dungeon` opens OpenCode on the same background service OpenCode Desktop uses,
so sessions appear in both and survive closing the terminal.

With rootless Podman, `dungeon config boot` makes running dungeons start again
after the computer restarts. A dungeon you stopped stays stopped. `dungeon config`
shows whether this is on.

## Everyday commands

| Task | Command |
| --- | --- |
| Check status or list dungeons | `dungeon status` (`-v` for details) · `dungeon list` |
| Find setup problems (changes nothing) | `dungeon doctor` |
| Share or stop sharing a folder | `dungeon share PATH` · `dungeon unshare PATH` |
| [Limit what it can reach](docs/guide.md#limit-the-network) | `dungeon network --localhost off --local-network off` |
| Choose another agent, once or always | `dungeon --agent codex` · `dungeon config agent codex` |
| Open a shell or run a command | `dungeon shell` · `dungeon exec -- git status` |
| Set up apps on this or another computer | `dungeon connect` |
| Open an SSH shell or VS Code | `dungeon ssh` · `dungeon code` |
| Sign an agent in | `dungeon login claude` |
| [Preview a web app](docs/guide.md#preview-a-web-app) | `dungeon tunnel 3000` in another terminal |
| Stop or resume | `dungeon stop` · `dungeon start` (also `down` · `up`) |
| Apply changed settings | `dungeon reload` |
| Update the agents and the system | `dungeon update` |
| Update only the agents | `dungeon update agent` |
| Rebuild the CLI from your local checkout | `dungeon update self` |

Use `-d work` to target a named dungeon, for example `dungeon -d work status`.
Run `dungeon help --all` for the full command list.

> **Before deleting:** `dungeon destroy` removes the container, its home,
> logins, sessions, configuration, and project copies. Live host directories remain.

## More

- [Sign in, also from another computer](docs/guide.md#sign-in)
- [Import OpenCode settings](docs/guide.md#import-opencode-settings) or
  [share them live](docs/guide.md#shared-folders)
- [Settings for every dungeon, one dungeon or a folder](docs/guide.md#settings), in one file:
  `dungeon config edit`
- Experimental: [let agents run commands in a container of their own](docs/guide.md#let-agents-run-commands-in-a-container-of-their-own),
  on a copy and without logins
- Tab completion: `dungeon completion install`
- Something wrong? `dungeon doctor`
- Optional [terminal interface](tui/README.md), installed separately:
  `cargo install --locked --git https://github.com/Dark-Roast-Cyber/dungeon dungeon-tui`

## Development

Dungeon is one Rust binary. npm packages only launch it.

[Contributing and checks](CONTRIBUTING.md) · [Architecture](docs/architecture.md) · [Validation](docs/validation.md) · [Apache 2.0](LICENSE)
