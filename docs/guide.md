# Guide

Details behind the [quick start](../README.md#quick-start).

## Shared folders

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
another project. Existing dungeons switch on their next
`dungeon reload`, which builds the new image; logins and sessions are kept.
OpenCode lists sessions by folder, so open `/workspace/NAME` to see earlier ones.

## Safe mode

```sh
dungeon --safe ~/src/app   # copy it once, then open the agent in the copy
dungeon diff               # A added, M modified, D deleted, C conflict
dungeon apply              # write those changes to ~/src/app after you type yes
dungeon discard            # delete the copy when you are done
```

When the agent exits, Dungeon lists what changed and offers to apply it.
Declining keeps the changes in the copy. Run `dungeon` in that directory, or
`dungeon --safe ~/src/app`, to reopen the same copy; files you changed on the
host that the agent left alone are brought in first.

Only files changed in the copy are written. A file changed on both sides is a
conflict and is left alone. `.git`, credential-like names and symlinks are
never copied back, so commits made there stay in the copy; commit on the host after
applying. `diff`, `apply` and `discard` take a copy name when a dungeon has
more than one. Copies made before this release have no recorded starting point and
cannot be applied.

`dungeon project add PATH --safe --name scratch` adds a copy without opening it or
restarting. Run `dungeon reload` to apply it.

## Connect apps and other computers

Every app connects the same way: over SSH. The name says which dungeon and
which computer it is on, `dungeon-NAME.COMPUTER`: `dungeon-work.xps15` is the dungeon `work`
on the computer `xps15`. So you can use dungeons on several computers side by side. The
prompt inside shows both too, as `dungeon-work-xps15`. Set the name up once per computer
you connect from:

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
| OpenCode, Claude Code or Codex in a terminal | `ssh -t dungeon-work.xps15 dungeon-session claude ~/src/app` | That agent, signed in |

Dungeon has not been tested with Claude Desktop or ChatGPT Desktop yet. Claude
Desktop from the Microsoft Store may not support the jump host this uses.

**Terminal sessions survive a dropped connection.** `dungeon-session` runs Claude
Code and Codex in tmux; run the same command again to return to the session.
OpenCode keeps its sessions in its own service. Existing dungeons need one
`dungeon reload` for this.

**Copy and paste.** Select with the mouse to copy, and paste as usual. Text goes to
the clipboard of the computer you are typing on through your terminal (OSC 52), so
the dungeon needs no `xclip` or `wl-clipboard`. If your terminal doesn't support OSC 52,
hold Shift while selecting to use its own selection. Pasting images isn't
supported this way; use a desktop app. tmux shows no status bar and has no prefix key.
Put your own settings in `~/.tmux.conf` in the dungeon.

On another computer (macOS, Linux, or Git Bash on Windows), the command:

1. sends that computer's Ed25519 public key to the dungeon through this host's
   SSH server, creating a key there first if it has none,
2. checks that the computer can log in to this host without a password, which desktop
   apps need. If not, it offers to add the key to your account here with `ssh-copy-id`.
   That key then opens your whole account on this host, not only the dungeon,
3. writes `dungeon-NAME.COMPUTER.conf` and `.known_hosts` in its `~/.ssh` and
   adds one `Include` line to `~/.ssh/config`.

If that computer already uses the name for a dungeon elsewhere, it stops and says so.
On the dungeon's own computer the short `dungeon-NAME` works as well.

It tries this host's DNS name first, if it has one that resolves back to it, and
then its IP address. The dungeon's own SSH port stays on host loopback. Running it again is safe,
and refreshes the port and host key. To undo it, delete the two files there and run
`dungeon -d NAME key --clear-extra` here, which revokes every added key. If you let it
add the key to your account, also remove that line from `~/.ssh/authorized_keys` here.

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
while the dungeon is stopped; the next `up` installs it. Connecting never adds projects
or signs in to a provider. On a terminal, the menu can create a missing dungeon
after you type `yes`. The new dungeon has no shared projects and its own generated
key. Named destinations refuse a missing dungeon.

`connect opencode` prints only `ssh -F …/envs/work/ssh_config dungeon-work.xps15` on
stdout, so you can pipe it to a clipboard tool, for example
`dungeon -d work connect opencode | wl-copy`. Paste it into OpenCode Desktop's
"Host or SSH command" field; `dungeon-work.xps15` is a suggested server name. The line
uses Dungeon's key and pinned host key and disables your SSH agent. This avoids
"Too many authentication failures" from a plain `ssh -p PORT dungeon@127.0.0.1`.
Dungeon doesn't register the server. If a client won't accept `-F`, run
`connect info`. It prints the host, port, user, key file and pinned host-key
fingerprint, plus an optional `Include` alias.

`connect key` shows the same fields for your own key, with the private key path
inferred from the `.pub` name and a self-contained `ssh` test command. On a
running dungeon it installs the key with `ssh-copy-id` when available, otherwise
through the engine.

Without VS Code's `code` command, `connect vscode` explains the setup instead.
Install Remote - SSH, then add the `Include` line below or set the extension's
**Remote.SSH: Config File** setting to `~/.config/dungeon/ssh_config`.

`attach` connects the host OpenCode UI to a separate, temporary server in the dungeon over
SSH. Plain `dungeon` doesn't need it. With host
npm, Dungeon installs its own stable client and refreshes it on a version
mismatch. It leaves your global installation alone. Attaching from a second
terminal replaces the first one's server.

For VS Code Remote SSH or plain `ssh`, add this line to
`~/.ssh/config` once, adjusting it if you use a custom `XDG_CONFIG_HOME`:

```text
Include ~/.config/dungeon/ssh_config
```

```sh
dungeon -d work ssh-config               # Print the private SSH configuration
dungeon -d work key --clear-extra        # Revoke additional keys
```

SSH is key-only and listens on host loopback. Additional keys grant access
to the same account in the dungeon, including its credentials and writable projects.

## Sign in

```sh
dungeon login opencode
dungeon login claude
dungeon login codex             # Device code
dungeon login codex --browser   # Browser redirect
```

`login` installs the agent if needed. Credentials stay in the dungeon's home.
Projects in the same dungeon share that account, so use separate dungeons
for work and personal logins.

For browser redirects, Dungeon forwards the sign-in callback to the agent while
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

## Preview a web app

For a web app listening on `127.0.0.1:3000` in the running dungeon named
`work`, open another host terminal:

```sh
dungeon -d work tunnel 3000 --local-port 13000
```

Open <http://127.0.0.1:13000> on the host. Keep that terminal open and
press Ctrl-C to stop forwarding. Omit `--local-port` to use the same port
on the host. If it's busy, pick a free host port. Each simultaneous
preview needs its own host port. A service already listening only on `::1`
when the tunnel starts is forwarded to `[::1]`. Otherwise the forward
targets `127.0.0.1` in the dungeon, so start the service first.

Other local users can connect to the forwarded port. Keep application
authentication enabled. See [how forwarding works](architecture.md#guest-services).

## Import OpenCode settings

| Launch option | Behavior |
| --- | --- |
| `--config follow` | Review changes to host settings at launch (default) |
| `--config copy` | Keep a one-time copy |
| `--config renew` | Review and replace the copy |
| `--config none` | Remove imported settings, keeping the dungeon's logins and sessions |

Dungeon mounts the approved copy read-only. The default selection includes
`AGENTS.md`, agents, commands, skills, and themes. It excludes host authentication
and session databases. Inside those directories it skips hidden directories
such as `.git`, `.github` and `.ruff_cache`, and `__pycache__`. Claude Code
and Codex settings aren't imported.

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

On a terminal, `import` then offers to restart an existing dungeon. Decline,
or use `--yes`, to apply it later with `dungeon reload`.

To drop imported plugins, rerun `dungeon import opencode` without entry names,
review the defaults, then reload.

## Defaults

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
only to a new dungeon and must derive from the [Dungeon image](../image/Containerfile),
built with `--build-arg DUNGEON_HOME=$HOME`.

Dungeon tries Podman before Docker. To choose explicitly, run
`dungeon -d work init --engine docker` before the first launch.

## Windows

Status: new, and tried on one Windows 11 computer. See
[validation](validation.md#windows-through-wsl-2026-12-23).

You need Windows 11 on x64 with WSL. If WSL is missing, Dungeon shows the command that
installs it. Unpack the Windows archive into a folder of its own, keep `dungeon.exe` and
`dungeon-linux` together, and add that folder to your `PATH`.

Then use `dungeon` in any terminal, as on Linux. The first run asks, then adds a WSL
distribution named `dungeon` with Podman, and an entry that starts it when you sign in.
Your other WSL distributions stay as they are; without any, plain `wsl` opens this one.
If Windows must restart first, Dungeon says so. Commands take Windows paths:

```powershell
dungeon share C:\src\app
dungeon                      # in C:\src\app
dungeon connect              # SSH names for OpenCode Desktop, VS Code and terminals
```

What differs from Linux:

- **Paths.** `C:\src\app` is `/mnt/c/src/app` in the dungeon. Folders in your home are
  also at `~`: `C:\Users\you\src` is `~/src`.
- **Speed.** Folders on Windows drives are slower (about 9 times when writing many small
  files), and agents can miss changes you make
  there. For big repositories, keep the code in `\\wsl.localhost\dungeon\home\dungeon`,
  which Explorer and editors can open.
- **Staying online.** Dungeons run while you are signed in to Windows and it is awake.
  After a restart they come back when you sign in, including ones you had stopped.
- **`connect`** writes the SSH settings itself, in `.ssh\dungeon`, and adds one `Include`
  line to `.ssh\config`. There is nothing to paste.
- **From another computer.** `dungeon connect remote` works as on Linux and goes through
  Windows' own SSH server, which you turn on under **Settings > System > Optional
  features > OpenSSH Server**. Keep Dungeon in a folder without spaces in its path. If you
  allow it, the other computer's key is added to your Windows account; for administrators
  Windows keeps those keys in `C:\ProgramData\ssh\administrators_authorized_keys`.
- **Tab completion.** `dungeon completion install` prints two lines to run in PowerShell.
- **`attach`** is not available. Plain `dungeon` opens OpenCode without it.

To remove everything, including all dungeons and any code kept in that distribution:

```powershell
wsl --unregister dungeon
reg delete HKCU\Software\Microsoft\Windows\CurrentVersion\Run /v Dungeon /f
Remove-Item -Recurse $env:LOCALAPPDATA\dungeon, $HOME\.ssh\dungeon
```

Then delete the `Include dungeon/config` line from `.ssh\config`.
