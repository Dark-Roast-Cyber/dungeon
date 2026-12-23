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
   container, and `~/src/app` works there too. Dungeon
   asks before sharing a new directory, and never shares one on its own.

**Live access lets the agent edit your host files immediately.** That is the
default. Two other modes keep the host files out of reach:

| Access | Command | Where edits go |
| --- | --- | --- |
| Live | `dungeon ~/src/app` | Straight to the host |
| Safe | `dungeon --safe ~/src/app` | To a private copy, until you apply them |
| Read-only | `dungeon share ~/src/docs --read-only` | Guest writes are blocked |

`dungeon share PATH` shares a folder without opening an agent, and `dungeon unshare
PATH` stops. Both restart the dungeon to apply it. If work is running, Dungeon asks first, or
saves the change for the next `dungeon reload`. Share a folder again with or without
`--read-only` to change its access.

### Project paths

A project keeps its host path in the container, so paths in agent output, scripts and
Git worktrees work on both sides. (A worktree also needs its main repository
shared.)

The container's home has the same path as yours, so `~/src/app` means the same in
both. Only the path matches: `~/.config`, `~/.claude` and the rest are the
container's own, and changes there never reach the host.

A directory you name replaces the container's own copy while it is shared. To use
your real OpenCode settings and let the agent edit them:

```sh
dungeon share ~/.config/opencode
```

Both sides then see every change at once, so an agent can change what your own
OpenCode runs, and can read any keys stored there. OpenCode's service file stays
separate; `opencode service set` doesn't work in the container while it is shared.
Settings that point to other host files need those shared too. Directories holding
logins or program data, such as `~/.ssh`, `~/.config` or `~/.claude` as a whole, are
refused; `~/.claude/skills` is fine. To go back, run
`dungeon unshare ~/.config/opencode`.

`/workspace/NAME` always works as a second name. It is the only one for projects in
system directories such as `/usr` or `/tmp`, and for a safe copy that overlaps
another project. Dungeons created before this change switch on their next
`dungeon reload`, which builds the new image; logins and sessions are kept.
OpenCode lists sessions by folder, so open `/workspace/NAME` to see earlier ones.

### Safe mode

```sh
dungeon --safe ~/src/app   # copy it once, then open the agent in the copy
dungeon diff               # A added, M modified, D deleted, C conflict
dungeon apply              # write those changes to ~/src/app after you type yes
dungeon discard            # delete the copy when you are done
```

When the agent exits, Dungeon lists what changed and offers to apply it.
Declining keeps the changes in the copy. Run `dungeon` in that directory, or
`dungeon --safe ~/src/app`, to reopen the same copy; files you changed on the
host that the guest left alone are brought in first.

Only files the guest changed are written. A file changed on both sides is a
conflict and is left alone. `.git`, credential-like names and symlinks are
never copied back, so guest commits stay in the copy; commit on the host after
applying. `diff`, `apply` and `discard` take a copy name when a dungeon has
more than one. Copies made before this release have no recorded starting point and
cannot be applied.

`dungeon project add PATH --safe --name scratch` adds a copy without opening it or
restarting. Run `dungeon reload` to apply it.

## Keep a dungeon running

A dungeon is meant to stay up for weeks. Leave it running, connect from
OpenCode Desktop or a terminal, and refresh it in place:

```sh
dungeon reload   # apply changed settings and restart
dungeon update   # also update the agents and rebuild the system image
```

`update` builds the new image while the old guest keeps running, then swaps
containers. Logins, sessions and the guest home are kept, and OpenCode's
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
| Choose another agent, once or always | `dungeon --agent codex` · `dungeon config agent codex` |
| Open a shell or run a command | `dungeon shell` · `dungeon exec -- git status` |
| Connect a client | `dungeon connect` · `dungeon ssh` · `dungeon code` · `dungeon attach` |
| [Preview a guest service](#preview-a-guest-service) | `dungeon tunnel 3000` in another terminal |
| Stop or resume | `dungeon stop` · `dungeon start` (also `down` · `up`) |
| Apply changed settings | `dungeon reload` |
| Update the agents and the system | `dungeon update` |
| Update only the agents | `dungeon update agent` |
| Rebuild the CLI from your local checkout | `dungeon update self` |

Use `-d work` to target a named dungeon, for example `dungeon -d work status`.
Run `dungeon help --all` for the full command list.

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
preview needs its own host port. A service already listening only on `::1`
when the tunnel starts is forwarded to `[::1]`. Otherwise the forward
targets guest `127.0.0.1`, so start the service first.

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
computer. When Dungeon runs in an SSH session, it prints these options
instead of the host-browser instructions:

- Use a device code where the provider offers one.
- Approve in the browser, then paste the full redirected URL into the waiting
  login prompt when offered. The page itself fails to load. Keep that URL private.
- Forward the callback port from that computer before approving. The port is
  in the sign-in URL's `redirect_uri`. Use `localhost` so SSH reaches an IPv4 or
  IPv6 listener on the host:

  ```sh
  ssh -N -L 1455:localhost:1455 user@dungeon-host
  ```

Automatic forwarding applies to setup and `dungeon login`. For `/connect`
inside an existing UI, start the login first, then run `dungeon tunnel PORT`
with the actual callback port.

</details>

<details>
<summary><strong>Connect desktop apps, terminals and other computers</strong></summary>

Every app connects the same way: over SSH, using the name `dungeon-NAME`. Set
that up once per computer:

```sh
dungeon -d work connect          # choose: another computer, this one, or a shell
dungeon -d work connect remote   # print one command to paste on another computer
dungeon -d work connect local    # the same for this computer
```

The pasted command sets up SSH, tests it and lists how to open each agent in
this dungeon. `dungeon` offers it once when you first open a dungeon.

| App | How to connect | Needs in the dungeon |
| --- | --- | --- |
| OpenCode Desktop | Add an SSH server | OpenCode, signed in |
| Claude Desktop | Code tab, environment menu, **Add SSH connection** | Nothing: it installs Claude Code and signs in itself |
| ChatGPT Desktop | **Settings > Connections** | Codex, signed in |
| VS Code | Remote - SSH | Nothing |
| OpenCode, Claude Code or Codex in a terminal | `ssh -t dungeon-work dungeon-session claude ~/src/app` | That agent, signed in |

Dungeon has not been tested with Claude Desktop or ChatGPT Desktop yet. Claude
Desktop from the Microsoft Store may not support the jump host this uses.

**Terminal sessions survive a dropped connection.** `dungeon-session` runs Claude
Code and Codex in tmux; run the same command again to return to the session.
OpenCode keeps its sessions in its own service. Existing dungeons need one
`dungeon reload` for this.

**Copy and paste.** Select with the mouse to copy, and paste as usual. Text goes to
the clipboard of the computer you are typing on through your terminal (OSC 52), so
the guest needs no `xclip` or `wl-clipboard`. If your terminal doesn't support OSC 52,
hold Shift while selecting to use its own selection. Pasting images isn't
supported this way; use a desktop app. tmux shows no status bar and has no prefix key.
Put your own settings in `~/.tmux.conf` in the guest.

On another computer (macOS, Linux, or Git Bash on Windows), the command:

1. sends that computer's Ed25519 public key to the dungeon through this host's
   SSH server, creating a key there first if it has none,
2. writes `dungeon-NAME.conf` and `dungeon-NAME.known_hosts` in its `~/.ssh` and
   adds one `Include` line to `~/.ssh/config`.

It tries this host's DNS name first, if it has one that resolves back to it, and
then its IP address. Guest SSH stays on host loopback. Running it again is safe,
and refreshes the port and host key. To undo it, delete the two files there and run
`dungeon -d NAME key --clear-extra` here, which revokes every added key.

Other destinations, usable in scripts:

```sh
dungeon -d work connect ssh             # SSH shell (same as `ssh`)
dungeon -d work connect attach          # OpenCode TUI attached over SSH (same as `attach`)
dungeon -d work connect opencode        # `ssh -F` line for OpenCode Desktop on this computer
dungeon -d work connect vscode          # Open VS Code Remote SSH (same as `code`)
dungeon -d work connect info            # SSH details
dungeon -d work connect key [FILE.pub]  # Authorize your own Ed25519 key (same as `key --add`)
```

Connecting starts the configured dungeon if needed. `connect key` can save a key
while the guest is stopped; the next `up` installs it. Connecting never adds projects
or signs in to a provider. On a terminal, the menu can create a missing dungeon
after you type `yes`. The new dungeon has no shared projects and its own generated
key. Named destinations refuse a missing dungeon.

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

`attach` connects the host OpenCode UI to a separate, temporary guest server over
SSH. Plain `dungeon` doesn't need it. With host
npm, Dungeon installs its own stable client and refreshes it on a version
mismatch. It leaves your global installation alone. Attaching from a second
terminal replaces the first one's server.

For VS Code Remote SSH or plain `ssh dungeon-work`, add this line to
`~/.ssh/config` once, adjusting it if you use a custom `XDG_CONFIG_HOME`:

```text
Include ~/.config/dungeon/ssh_config
```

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
and session databases. Inside those directories it skips hidden directories
such as `.git`, `.github` and `.ruff_cache`, and `__pycache__`. Claude Code
and Codex settings stay guest-local.

Plugins and custom tools may depend on missing host packages or services.
A plugin or tool that loads a file from your home that isn't shared with the
container is left out, and the review names it. Paths built at run time and missing
packages aren't detected.
They’re opt-in, as are `opencode.json` and `opencode.jsonc`, which can contain
API keys. Add them to the current selection with `--add`:

```sh
dungeon import opencode --add plugins
```

Without `--add`, the named entries replace the selection. The review lists
plugin and tool files, scripts and other code in full. It counts Markdown,
JSON, YAML and text files per directory; `dungeon --verbose import opencode`
lists every file.

On a terminal, `import` then offers to recreate an existing guest. Decline,
or use `--yes`, to apply it later with `dungeon reload`.

To drop imported plugins, rerun `dungeon import opencode` without entry names,
review the defaults, then reload.

</details>

<details>
<summary><strong>Set defaults by user or project</strong></summary>

`dungeon config` shows your defaults. For anything beyond the default agent, edit
`${XDG_CONFIG_HOME:-~/.config}/dungeon/defaults.json`:

```json
{
  "harness": "opencode",
  "harnesses": ["codex"],
  "connect": "opencode",
  "projects": {
    "/home/me/src/api": {
      "dungeon": "work",
      "harness": "claude",
      "image": "localhost/my-dungeon:dev"
    }
  }
}
```

`harness` selects what opens. `harnesses` lists additional agents to install.
`connect` lists that client first in the `dungeon connect` menu. It never opens
anything by itself. Valid values: `remote`, `local`, `ssh`,
`opencode`, `vscode`, `attach`, `info`, `key`.
`dungeon` names the dungeon that commands without `-d` use in that directory
and below; at the top level it replaces `default` everywhere. `-d` and
`DUNGEON_ENV` take precedence. `dungeon -d work ~/src/api` records this entry
for you. These settings live only in this file. Nothing is read from a project
checkout, so a repository cannot choose its own dungeon, image or harness.
Use absolute paths; the closest matching directory wins. A custom image applies
only to a new dungeon and must derive from the [Dungeon guest image](image/Containerfile),
built with `--build-arg DUNGEON_HOME=$HOME`.

Dungeon tries Podman before Docker. To choose explicitly, run
`dungeon -d work init --engine docker` before the first launch.

</details>

## Development

Dungeon is one Rust binary. npm packages only launch it.

[Contributing and checks](CONTRIBUTING.md) · [Architecture](docs/architecture.md) · [Validation](docs/validation.md) · [Apache 2.0](LICENSE)
