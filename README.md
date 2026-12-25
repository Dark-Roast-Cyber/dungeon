# Dungeon

Run **OpenCode, Claude Code, or Codex** in a persistent Podman or Docker
container. Choose which projects to share. Your tools, logins, and sessions
survive container rebuilds.

```sh
dungeon                 # Open or resume your default dungeon
dungeon ~/src/app       # Open a project after approving live access
dungeon -d work         # Use a separate home, login, and SSH key
```

**[Linux preview](https://github.com/Dark-Roast-Cyber/dungeon/releases/tag/v0.4.0)** · [Security boundary](SECURITY.md) · [Documentation](docs/README.md) · [Agent Archaeology](https://agentarchaeology.ai/)

## Install

Dungeon 0.4.0 is a [Linux engineering preview](https://github.com/Dark-Roast-Cyber/dungeon/releases/tag/v0.4.0)
(a GitHub prerelease). Guests need a Linux host with:

- your normal, non-root user;
- **rootless Podman** (preferred) or **Docker CE**;
- an OpenSSH client (`ssh`, `ssh-keygen`);
- optionally npm, if you want Dungeon to manage the host OpenCode client for `attach`.

Only Linux hosts are supported. CI builds the macOS and Windows binaries
and checks their versions. The Linux x64 archive requires glibc 2.39 or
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
`dungeon.source` receipt marks a source install, and `dungeon update` would
rebuild from that checkout. Remove the receipt only if you are switching to
archives. Archive installs update by rerunning this block, not `dungeon update`.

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

1. Run `dungeon` and choose a coding agent. Dungeon remembers your choice,
   creates the container, and installs the agent, showing one progress line
   per task. Use `dungeon --verbose` to see the full build and npm output.
2. Sign in inside the container or press Enter to skip. You can sign in later
   with `dungeon login claude`, for example.
3. Run `dungeon ~/src/app` to open a project at `/workspace/app`. Dungeon
   asks before sharing a new directory. Running `dungeon` alone never shares
   the current directory automatically.

**Live access lets the agent edit your host files immediately,** including
`.git`, whose configuration and hooks host Git runs. For a repository you don't
trust, `dungeon init --git-guard` keeps those read-only in the guest
([details](SECURITY.md#git-in-live-projects)). For a read-only reference or an
independent working copy, add the project explicitly:

| Access | Command | Where edits go |
| --- | --- | --- |
| Live | `dungeon ~/src/app` | Straight to the host |
| Read-only | `dungeon project add ~/src/docs --readonly` | Guest writes are blocked |
| One-time copy | `dungeon project add ~/src/app --copy --name scratch` | Only to `/workspace/scratch` in the dungeon |

After `project add`, run `dungeon recreate` to apply changes. This stops running
processes but keeps the guest home and project copies. Copies never sync back.

## Everyday commands

| Task | Command |
| --- | --- |
| Check status or list dungeons | `dungeon status` · `dungeon list` |
| Choose another agent | `dungeon --harness codex` |
| Open a shell or run a command | `dungeon shell` · `dungeon exec -- git status` |
| Connect a client | `dungeon connect` · `dungeon ssh` · `dungeon code` · `dungeon attach` |
| [Preview a guest service](#preview-a-guest-service) | `dungeon tunnel 3000` in another terminal |
| Stop or resume | `dungeon down` · `dungeon up` |
| Update installed agents | `dungeon -d default update` |
| Rebuild the guest system | `dungeon update system` |
| Rebuild the CLI from your local checkout | `dungeon update` |

Use `-d work` to target a named dungeon, for example `dungeon -d work status`.
Run `dungeon --help` for the full command list.

> **Before deleting:** `dungeon destroy` removes the container, guest home,
> logins, sessions, configuration, and project copies. Live host directories remain.

### Preview a guest service

For a web app listening on `127.0.0.1:3000` in the running dungeon named
`work`, open another host terminal:

```sh
dungeon -d work tunnel 3000 --local-port 13000
```

Open <http://127.0.0.1:13000> on the host. Keep that terminal open and
press Ctrl-C to stop forwarding. Omit `--local-port` to use the guest port
on the host too. If it's busy, pick a free host port. Each simultaneous
preview needs its own host port. The guest side connects to `localhost`, so a
service on guest `127.0.0.1` or `::1` works.

Other local users can connect to the forwarded port. Keep application
authentication enabled. See [how forwarding works](docs/architecture.md#guest-services).

## Setup and troubleshooting

<details>
<summary><strong>Sign in from a local or remote browser</strong></summary>

```sh
dungeon login opencode
dungeon login claude
dungeon login codex             # Device code
dungeon login codex --browser   # Browser redirect
```

`login` installs the agent if needed. Credentials stay in the guest home.
Projects in the same dungeon share that account, so use separate dungeons
for work and personal logins.

For browser redirects, Dungeon forwards the guest’s loopback callback while
login runs. The callback port varies by provider. The tunnel closes when login
exits. If your organisation disables Codex device codes, choose browser
sign-in at setup or use `--auth browser`.

If your browser runs on another computer, its `localhost` points to that
computer. Use a device code or paste the full redirected URL into the waiting
login prompt when offered. Keep that URL private.

Automatic forwarding applies to setup and `dungeon login`. For `/connect`
inside an existing UI, use `dungeon tunnel PORT` with the actual callback port.

</details>

<details>
<summary><strong>Connect OpenCode, VS Code, or SSH</strong></summary>

Run `dungeon connect` (or `dungeon -d work connect`) for a menu. Type a number
or a name (`tui` also selects `attach`). The menu has two groups: sessions that
open in this terminal, and setup for SSH clients you run yourself. Choose
**ssh** to open a shell with Dungeon's generated key. You don't need to create a
key or edit SSH settings. Once the dungeon exists, you can use the names
directly in scripts:

```sh
# Open a session in this terminal
dungeon -d work connect ssh          # SSH shell (same as `ssh`)
dungeon -d work connect attach       # OpenCode TUI attached over SSH (same as `attach`)
# Set up an SSH client
dungeon -d work connect opencode     # Print a line to paste into OpenCode Desktop's Add SSH server
dungeon -d work connect vscode       # Open VS Code Remote SSH, or show its setup (same as `code`)
dungeon -d work connect info         # Show details plus an optional ~/.ssh alias
dungeon -d work connect key [FILE.pub]  # Optional: authorize your own Ed25519 key (same as `key --add`)
```

Choosing a client or requesting details starts the configured dungeon if
needed. `connect key` can save a key while the guest is stopped; the next
`up` installs it. Connecting never adds projects or signs in to a provider.
On a terminal, the menu can create a missing dungeon after you type `yes`.
The new dungeon has no shared projects and its own generated key. Named
destinations refuse a missing dungeon.

`connect opencode` prints only `ssh -F …/envs/work/ssh_config dungeon-work` on
stdout, so you can pipe it to a clipboard tool, for example
`dungeon -d work connect opencode | wl-copy`. Paste it into OpenCode Desktop's
"Host or SSH command" field; `dungeon-work` is a suggested server name. The line
uses Dungeon's key and pinned host key and disables your SSH agent. This avoids
"Too many authentication failures" from a plain `ssh -p PORT dungeon@127.0.0.1`.
Dungeon doesn't register the server. If a client won't accept `-F`, run
`connect info`. It prints the host, port, user, key file and pinned host-key
fingerprint, plus an optional `Include` alias.
`connect key` shows the same fields for your own key, with the private key path
inferred from the `.pub` name and a self-contained `ssh` test command. On a
running guest it installs the key with `ssh-copy-id` when available, otherwise
through the engine.

Without VS Code's `code` command, `connect vscode` explains the setup instead.
Install Remote - SSH, then add the `Include` line below or set the extension's
**Remote.SSH: Config File** setting to `~/.config/dungeon/ssh_config`.

`attach` connects the host OpenCode UI to the guest server over SSH. With host
npm, Dungeon installs its own stable client and refreshes it on a version
mismatch. It leaves your global installation alone. Use `dungeon run opencode`
for the guest CLI.

For VS Code Remote SSH or plain `ssh dungeon-work`, add this line once near the
top of `~/.ssh/config`, before any `Host` or `Match` block, adjusting it if you
use a custom `XDG_CONFIG_HOME`:

```text
Include ~/.config/dungeon/ssh_config
```

SSH keeps the first value it reads for each setting. An `Include` placed after a
`Host *` block lets that block's settings, such as `ForwardAgent` or
`IdentityAgent`, override Dungeon's.

```sh
dungeon -d work ssh-config               # Print the private SSH configuration
dungeon -d work key --clear-extra        # Revoke additional keys
```

SSH is key-only and listens on host loopback. Additional keys grant access
to the same guest account, including its credentials and writable projects.

</details>

<details>
<summary><strong>Import OpenCode settings or start clean</strong></summary>

| Launch option | Behavior |
| --- | --- |
| `--config follow` | Review changes to host settings at launch (default) |
| `--config copy` | Keep a one-time snapshot |
| `--config renew` | Review and replace the snapshot |
| `--config none` | Remove imported settings, keeping guest logins and sessions |

Dungeon mounts the approved snapshot read-only. The default selection includes
`AGENTS.md`, agents, commands, skills, and themes. It excludes host authentication
and session databases. Claude Code and Codex settings stay guest-local.

Plugins and custom tools may depend on missing host packages or services.
They’re opt-in, as are `opencode.json` and `opencode.jsonc`, which can contain
API keys. Each import replaces the snapshot, so name every entry you want:

```sh
dungeon import opencode AGENTS.md agents plugins
dungeon recreate
```

To drop imported plugins, rerun `dungeon import opencode` without entry names,
review the defaults, then recreate.

</details>

<details>
<summary><strong>Experimental: keep agents running in the background</strong></summary>

Closing the terminal normally leaves you no way back to the agent that was
running in it. A background session keeps it running and lets you reopen it. This is
off by default because it adds tmux to the guest image. Turn it on for one dungeon:

```sh
dungeon -d work init --background        # A new dungeon
dungeon -d work recreate --background    # An existing one; the guest home is kept
```

Then use sessions with any of the three agents:

```sh
dungeon -d work session start claude "fix the failing tests"
dungeon -d work session                  # List: name, directory, age
dungeon -d work session open claude      # Reopen; Ctrl-b then d leaves it running
dungeon -d work session end claude
```

- `session start` uses the current project, like `run`. Arguments after the agent
  go to the agent. A second Claude session is named `claude-2`.
- Agents still stop to ask for approvals. Open the session to answer.
- Sessions end when the guest stops. `down`, `recreate`, `update system` and
  `destroy` name the running ones and ask first; scripts need `--yes`.
- Rootless Podman may stop the guest when you log out of the host, for example over
  SSH. `dungeon status` says when that applies. `loginctl enable-linger` prevents it.
- tmux uses Ctrl-b, so press it twice to send it to the agent. Dungeon supplies its own
  tmux settings, including those for Shift+Enter, and ignores `~/.tmux.conf`.
- A custom image needs tmux installed; the `--background` options don't apply to it.

`dungeon -d work recreate --background=false` goes back to the default image. See
[what experimental means](ROADMAP.md#experimental).

</details>

<details>
<summary><strong>Set defaults by user or project</strong></summary>

Edit `${XDG_CONFIG_HOME:-~/.config}/dungeon/defaults.json`:

```json
{
  "harness": "opencode",
  "harnesses": ["codex"],
  "connect": "opencode",
  "projects": {
    "/home/me/src/api": {
      "harness": "claude",
      "image": "localhost/my-dungeon:dev"
    }
  }
}
```

`harness` selects what opens. `harnesses` lists additional agents to install.
`connect` lists that client first in the `dungeon connect` menu. It never opens
anything by itself. Valid values: `ssh`, `opencode`, `vscode`, `attach`, `info`, `key`.
Use absolute paths; the closest matching directory wins. A custom image applies
only to a new dungeon and must derive from the [Dungeon guest image](image/Containerfile).

Dungeon tries Podman before Docker. To choose explicitly, run
`dungeon -d work init --engine docker` before the first launch.

</details>

## Development

Dungeon is one Rust binary. npm packages only launch it.

[Contributing and checks](CONTRIBUTING.md) · [Architecture](docs/architecture.md) · [Validation](docs/validation.md) · [Apache 2.0](LICENSE)
