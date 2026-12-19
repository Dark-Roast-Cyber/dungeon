# Dungeon

Run **OpenCode, Claude Code, or Codex** in a persistent Podman or Docker
container. Choose which projects to share. Your tools, logins, and sessions
survive container rebuilds.

```sh
dungeon                 # Open or resume your default dungeon
dungeon ~/src/app       # Open a project after approving live access
dungeon -d work         # Use a separate home, login, and SSH key
```

**Linux preview** · [Security boundary](SECURITY.md) · [Documentation](docs/README.md) · [Agent Archaeology](https://agentarchaeology.ai/)

## Install

You’ll need Git, Rust, an OpenSSH client, and either **rootless Podman**
(preferred) or **Docker CE**. Install npm on the host if you want Dungeon to
manage the local OpenCode client.

```sh
git clone --branch redesign/containers https://github.com/Dark-Roast-Cyber/dungeon.git
cd dungeon
./scripts/install-local.sh
export PATH="$HOME/.local/bin:$PATH"
```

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

**Live access lets the agent edit your host files immediately.** For a
read-only reference or an independent working copy, add the project explicitly:

| Access | Command | Where edits go |
| --- | --- | --- |
| Live | `dungeon ~/src/app` | Straight to the host |
| Read-only | `dungeon project add ~/src/docs --readonly` | Guest writes are blocked |
| One-time copy | `dungeon project add ~/src/app --copy --name scratch` | Only to `/workspace/scratch` in the dungeon |
| Host data | `dungeon project add ~/.local/share/notes-app --data` | Read-only at `/data/notes-app` |

Use `--data` for folders an app writes that the agent should read, such as
meeting notes. It may be one app's directory inside `~/.config`,
`~/.local/share`, `~/.cache` or `~/Library`, but never the whole location or a
credential store such as `~/.ssh` or `~/.config/gh`. The agent can read
everything in it, so tell it where to look, for example in your project's
`AGENTS.md`.

After `project add`, run `dungeon recreate` to apply changes. This stops running
processes but keeps the guest home and project copies. Copies never sync back.

## Everyday commands

| Task | Command |
| --- | --- |
| Check status or list dungeons | `dungeon status` · `dungeon list` |
| Choose another agent | `dungeon --harness codex` |
| Open a shell or run a command | `dungeon shell` · `dungeon exec -- git status` |
| Connect a client | `dungeon ssh` · `dungeon code` · `dungeon attach` |
| Stop or resume | `dungeon down` · `dungeon up` |
| Update installed agents | `dungeon -d default update` |
| Rebuild the guest system | `dungeon update system` |
| Rebuild the CLI from your local checkout | `dungeon update` |

Use `-d work` to target a named dungeon, for example `dungeon -d work status`.
Run `dungeon --help` for the full command list.

> **Before deleting:** `dungeon destroy` removes the container, guest home,
> logins, sessions, configuration, and project copies. Live host directories remain.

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

`dungeon attach` connects the host OpenCode UI to the guest server over SSH.
With host npm, Dungeon installs its own stable client and refreshes it on a
version mismatch. It leaves your global installation alone. Use
`dungeon run opencode` for the guest CLI.

For VS Code Remote SSH or plain `ssh dungeon-work`, add this line to
`~/.ssh/config` once, adjusting it if you use a custom `XDG_CONFIG_HOME`:

```text
Include ~/.config/dungeon/ssh_config
```

```sh
dungeon -d work code                     # Open VS Code Remote SSH
dungeon -d work ssh-config               # Show connection details
dungeon -d work key --add ~/laptop.pub   # Authorize another Ed25519 key
dungeon -d work key --clear-extra        # Revoke additional keys
dungeon -d work tunnel 3000              # Forward a guest service to localhost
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
<summary><strong>Set defaults by user or project</strong></summary>

Edit `${XDG_CONFIG_HOME:-~/.config}/dungeon/defaults.json`:

```json
{
  "harness": "opencode",
  "harnesses": ["codex"],
  "projects": {
    "/home/me/src/api": {
      "harness": "claude",
      "image": "localhost/my-dungeon:dev"
    }
  }
}
```

`harness` selects what opens. `harnesses` lists additional agents to install.
Use absolute paths; the closest matching directory wins. A custom image applies
only to a new dungeon and must derive from the [Dungeon guest image](image/Containerfile).

Dungeon tries Podman before Docker. To choose explicitly, run
`dungeon -d work init --engine docker` before the first launch.

</details>

## Development

Dungeon is one Rust binary. npm packages only launch it.

[Contributing and checks](CONTRIBUTING.md) · [Architecture](docs/architecture.md) · [Validation](docs/validation.md) · [Apache 2.0](LICENSE)
