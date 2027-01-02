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

### Which dungeon a command uses

In a shared folder, `dungeon`, `dungeon shell` and the other commands use the dungeon that
shares it. Anywhere else, or if several dungeons share the folder, they use your default one
(`dungeon config default NAME`). `-d NAME` always wins, and [settings](#settings) can name a
dungeon for a folder.

### Repositories you don't trust

Agents can change a shared repository's `.git`, and your own Git runs commands named in its
settings and hooks. To keep those read-only, create the dungeon with the guard:

```sh
dungeon -d untrusted init --git-guard
```

Agents can still commit, branch, fetch and push. `git remote add` and local `git config` run
on the host. See [what it covers](../SECURITY.md#git-in-live-projects). `init --pids-limit N`
also caps how many processes the dungeon may run. To set either for an existing dungeon or for
all of them, see [settings](#settings).

### Exposing less of your computer's kernel

A dungeon shares your computer's kernel. With Podman, programs in it can make containers and
sandboxes of their own, which opens more of that kernel to them. If you don't need that:

```sh
dungeon -d untrusted init --no-nested-containers
```

For an existing dungeon, set `no_nested_containers = true` with
[`dungeon config edit`](#settings) and run `dungeon -d NAME reload`. `dungeon status` shows
whether it is in effect.

It is off by default because some programs need it. **Codex cannot run commands** until you turn
its own sandbox off, for example with `codex --sandbox danger-full-access`; the dungeon
is then all that contains it. Podman or Docker inside the dungeon stops working too. Docker dungeons have
this limit anyway. See [what it does](../SECURITY.md#nested-containers).

## Limit the network

A dungeon can reach what your computer can: the internet, your local network and servers on
this computer. With Podman you can turn each off:

```sh
dungeon network                                        # show the settings
dungeon network --localhost off --local-network off    # only the internet
dungeon network --allow 192.168.1.50                   # but this one, always
dungeon network --block 203.0.113.0/24                 # and these never
dungeon network --remove 192.168.1.50                  # take it off its list
dungeon network --reset                                # as for every dungeon
```

A change restarts the dungeon. If work is running, Dungeon asks first or waits for the next
`dungeon reload`. `dungeon status` shows the limits. To limit a dungeon before it first starts, run
`dungeon -d NAME network ...` with a new name.

- **localhost** means servers on this computer, at `host.containers.internal` in the dungeon. A
  server must listen on more than `127.0.0.1`: for Ollama, set `OLLAMA_HOST=0.0.0.0`, which
  also opens it to your local network unless a firewall stops that.
- **internet off** also stops agents from being installed, updated, signed in and, unless their
  model runs somewhere the dungeon can reach, from working. Names such as `example.com` stop working
  unless you allow a DNS server's address.
- Lists take IPv4 addresses and ranges, not names. A dungeon with limits has no IPv6.
- Connecting to the dungeon, with `ssh`, `connect` or `tunnel`, works whatever the limits.

These commands are for one dungeon. To limit all of them, use
[`dungeon config set`](#settings), for example `dungeon config set network.local_network off`.
Docker dungeons cannot be limited. See [what this does not stop](../SECURITY.md#network-limits).

## Safe mode

```sh
dungeon --safe ~/src/app   # copy it once, then open the agent in the copy
dungeon diff               # what changed: A added, M modified, D deleted, C conflict
dungeon apply              # write those changes to ~/src/app, after asking
dungeon discard            # delete the copy when you are done
```

When the agent exits, Dungeon lists what changed and offers to apply it. `dungeon diff`
also shows what is in the files, if Git is installed.
Declining keeps the changes in the copy. Run `dungeon` in that directory, or
`dungeon --safe ~/src/app`, to reopen the same copy; files you changed on the
host that the agent left alone are brought in first.

Only files changed in the copy are written. A file changed on both sides is a
conflict and is left alone. `.git`, credential-like names and symlinks are
never copied back. `diff`, `apply` and `discard` take a copy name when a dungeon has
more than one. Copies made before 0.4.1 have no recorded starting point and
cannot be applied.

**With Git:** if the agent made commits, `dungeon apply` first offers them as a branch, such as
`dungeon/app`. Your files and current branch stay as they are, so you can review, merge or open a
pull request as you would for anyone's work. Answer `n` to write the files instead.
`dungeon apply --yes` always writes the files. Only commits on the branch the copy is on are
offered, so `discard` also deletes those on its other branches. Commits in copies of linked worktrees and
submodules, and in copies made with 0.4.1 or earlier, are not offered.

### Your name on commits

Git in a dungeon uses the name and email from your own Git settings on this computer, nothing else
from them. A name set in a project, or in the dungeon with `git config --global`, wins. Changes
arrive the next time you run `dungeon`.

- To keep them out, run `dungeon config set git_identity off`. Git in dungeons then asks for them.
- Names that your Git settings choose by folder (`includeIf`) are not used.
- On Windows, Dungeon does not see your Windows Git settings. Set the name in the dungeon.
- Images of your own need a rebuild for this.

## Close the terminal and come back

OpenCode keeps working when you close the terminal. To have Claude Code and Codex do the same, turn
on `keep_running` with [`dungeon config edit`](#settings). It needs no restart.

- Run `dungeon` in the same folder to return. Each agent and folder, and each safe copy, has its own
  session. `dungeon-session` over SSH reaches the same ones, and two terminals can show one at once.
- `dungeon run claude` always starts a separate agent, which ends with its terminal.
- `dungeon status` lists agents still running. Quit the agent to end it. `dungeon stop` and
  `dungeon reload` name running agents and ask first.
- If you move a folder away and put another in its place, that one starts its own session. The old
  agent keeps running in the moved folder.
- In safe mode, changes are offered when you quit the agent. If you closed the terminal, use
  `dungeon diff` and `dungeon apply`, or return and quit.
- An agent that stops with an error leaves its message on the screen until you press Enter. After a
  normal quit its last words are not shown. `dungeon` reports success either way.
- In a folder the dungeon cannot see, the agent opens as if this were off.
- **Logging out of this computer** stops Podman dungeons, and agents in them, unless your account
  may keep programs running. `dungeon config boot` sets that up.

## Connect apps and other computers

Every app connects the same way: over SSH. The name says which dungeon and
which computer it is on, `dungeon-NAME.COMPUTER`: `dungeon-work.xps15` is the dungeon `work`
on the computer `xps15`. So you can use dungeons on several computers side by side. The
prompt inside shows both too, as `dungeon-work-xps15`. Set the name up once per computer
you connect from:

```sh
dungeon -d work connect          # choose: another computer or this one
dungeon -d work connect remote   # print one line to paste on another computer
dungeon -d work connect local    # print a block to paste on this computer
```

The pasted command sets up SSH, tests it and shows the SSH name and folder to copy, with
how to open each agent in this dungeon. `dungeon` offers it once when you first open a dungeon.

| App | How to connect | Needs in the dungeon |
| --- | --- | --- |
| OpenCode Desktop | Add an SSH server | OpenCode, signed in |
| Claude Desktop | Code tab, environment menu, **Add SSH connection** | Nothing: it installs Claude Code and signs in itself |
| ChatGPT Desktop | **Settings > Connections** | Codex, signed in |
| VS Code | Remote - SSH | Nothing |
| OpenCode, Claude Code or Codex in a terminal | `ssh -t dungeon-work.xps15 dungeon-session claude ~/src/app` | That agent, signed in |

Dungeon has not been tested with Claude Desktop or ChatGPT Desktop yet. Claude
Desktop from the Microsoft Store may not support the jump host this uses.

**OpenCode Desktop needs the same version as the dungeon.** If they differ, it says "Server
update required". **Update and reconnect** then puts the app's own version in the dungeon, even
if that is older, and restarts OpenCode there, which can interrupt running work. To avoid that,
update the app and run `dungeon update agent opencode` when nothing is running.

**Terminal sessions survive a dropped connection.** `dungeon-session` runs Claude
Code and Codex in tmux, one session for each agent and folder; run the same command again
to return to it. OpenCode keeps its sessions in its own service. Existing dungeons need one
`dungeon reload` for this. For `dungeon` itself, see
[closing the terminal](#close-the-terminal-and-come-back).

**Copy and paste.** Select with the mouse to copy, and paste as usual. Text goes to
the clipboard of the computer you are typing on through your terminal (OSC 52), so
the dungeon needs no `xclip` or `wl-clipboard`. If your terminal doesn't support OSC 52,
hold Shift while selecting to use its own selection. Pasting images isn't
supported this way; use a desktop app. tmux shows no status bar and has no prefix key.
Put your own settings in `~/.tmux.conf` in the dungeon.

On another computer (macOS, Linux, or Git Bash on Windows), the line fetches a setup
script from this host over SSH and runs it. To read the script first, run
`dungeon connect remote --script` here. The script:

1. makes an SSH key there for this dungeon only, `~/.ssh/dungeon-NAME.COMPUTER.key`. It
   has no passphrase, because desktop apps cannot type one,
2. sends the public half here with your normal login. The dungeon accepts it, and one line
   in `~/.ssh/authorized_keys` lets it through this host's SSH server to that dungeon. The
   key cannot open a shell, run commands, copy files or reach anything else on this host,
3. writes `dungeon-NAME.COMPUTER.conf` and `.known_hosts` in its `~/.ssh`, adds one
   `Include` line to `~/.ssh/config` and tests the login,
4. offers to set up the desktop apps it finds, and changes nothing unless you type `y`:

   | App | What it does |
   | --- | --- |
   | Claude Desktop | Adds the connection to `~/.claude/settings.json`, after saving a copy as `settings.json.before-dungeon` |
   | VS Code | Installs the Remote - SSH extension if it is missing |
   | OpenCode Desktop | Copies the name, for you to paste under **Add SSH server** |
   | ChatGPT Desktop | Nothing: it lists the name under **Settings > Connections**, where you turn it on |

The offer lists only apps that are installed and still need something. To add one later:

1. Install [Claude Desktop](https://claude.com/download) or
   [VS Code](https://code.visualstudio.com/download). Open Claude once. For VS Code, check
   that `code --version` works in a terminal.
2. Paste the same line again and type `y`.

If that computer already uses the name for a dungeon elsewhere, it stops and says so.
On the dungeon's own computer the short `dungeon-NAME` works as well.

It tries this host's DNS name first, if it has one that resolves back to it, and
then its IP address. The dungeon's own SSH port stays on host loopback. Running it again is safe,
and refreshes the port and host key.

To disconnect a computer, run `dungeon -d NAME connect remote --undo` here and paste its
line there. It revokes the key and removes what was set up. `key --clear-extra` and
`destroy` here also revoke the keys of all connected computers.

Computers connected before this version used their own SSH key, which may open your whole
account here. Paste the new line on them, then run `key --clear-extra` here, paste the line
once more, and remove their old lines from `~/.ssh/authorized_keys` if you added any.

Connecting starts the dungeon if needed. It never shares folders or signs in to a
provider. If the dungeon does not exist, `dungeon connect` on a terminal offers to create
an empty one.

### SSH details

```sh
dungeon -d work ssh                      # a shell, or: dungeon -d work ssh -- uname -a
dungeon -d work code                     # open VS Code in the shared folder you are in
dungeon -d work status -v                # address, key file, host key and an `ssh -F` line
```

To use OpenCode Desktop on this computer without changing `~/.ssh`, paste the `ssh -F` line
from `status -v` into its "Host or SSH command" field. That line uses Dungeon's key and
pinned host key and leaves your SSH agent out, which avoids the "Too many authentication
failures" of a plain `ssh -p PORT dungeon@127.0.0.1`.

`dungeon code` needs VS Code's `code` command and the Remote - SSH extension. Then add the
line below, or set the extension's **Remote.SSH: Config File** setting to
`~/.config/dungeon/ssh_config`.

For VS Code Remote SSH or plain `ssh`, add this line once near the top of `~/.ssh/config`,
before any `Host` or `Match` block. Adjust it if you use a custom `XDG_CONFIG_HOME`:

```text
Include ~/.config/dungeon/ssh_config
```

SSH keeps the first value it reads for each setting, so after a `Host *` block that block's
settings, such as `ForwardAgent`, override Dungeon's.

```sh
dungeon -d work ssh-config               # print the SSH configuration
dungeon -d work key --add [FILE.pub]     # allow your own Ed25519 key
dungeon -d work key --clear-extra        # revoke additional keys
```

`key --add` without a file lets you choose from `~/.ssh`, then prints the settings for an SSH
app that uses that key. A stopped dungeon accepts the key the next time it starts.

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
preview needs its own host port. The server may
listen on `127.0.0.1` or `::1` in the dungeon.

Other local users can connect to the forwarded port. Keep application
authentication enabled. See [how forwarding works](architecture.md#guest-services).

## Import OpenCode settings

| Launch option | Behavior |
| --- | --- |
| `--config follow` | Review changes to host settings when OpenCode opens (default) |
| `--config copy` | Keep a one-time copy |
| `--config renew` | Review and replace the copy |
| `--config none` | Remove imported settings, keeping the dungeon's logins and sessions |

Dungeon mounts the approved copy read-only. The default selection includes
`AGENTS.md`, agents, commands, skills, and themes. It excludes host authentication
and session databases. Inside those directories it skips hidden directories
such as `.git`, `.github` and `.ruff_cache`, and `__pycache__`. Claude Code
and Codex settings aren't imported.

Following covers the default selection and whatever else you imported, such as `plugins`. If you
don't open OpenCode through `dungeon`, `dungeon status` says when the copy is out of date.
An import that leaves out some of the default selection, or includes `opencode.json` or
`opencode.jsonc`, is a one-time copy. So is every import into a dungeon that already has one, which
includes all imports made with 0.4.2 or older. To follow from then on:

```sh
dungeon --agent opencode --config follow
```

A copy with `opencode.json` or `opencode.jsonc` in it is never followed.

Plugins and custom tools may depend on missing host packages or services.
A plugin or tool that loads a file from your home that isn't shared with the
container is left out, and the review names it. Paths built at run time and missing
packages aren't detected.
They’re opt-in, as are `opencode.json` and `opencode.jsonc`, which can contain
API keys. Add them to the current selection with `--add`:

```sh
dungeon import opencode --add plugins
```

`plugins` covers your files in `plugins/` and the plugins that are npm packages, which
`opencode.json` and `opencode.jsonc` name in their `plugins` list. After the same review Dungeon
installs those in the dungeon with `opencode plugin add`. OpenCode uses them within seconds, without a restart.

- Plugins from a folder on this computer, Git or a web address are left out, and the review says so.
- An entry such as `-NAME` switches a plugin off by the ID in its code. A package of exactly that name
  is not installed. Dungeon cannot tell which file in `plugins/` has that ID, so files are copied anyway and
  run in the dungeon. To switch one off there, add the same entry to `plugins` in the dungeon's own
  `~/.config/opencode/opencode.json`, or move the file out of `plugins/` here.
- Options are not copied, because they can hold keys. Set them in the dungeon if a plugin needs them.
- Plugins the dungeon already has are skipped, in whatever version. Later changes to your list do
  not follow by themselves: run the command again to add new ones.
- Only naming `plugins` installs them. `--add agents`, for example, never does.
- A stopped dungeon is started, and OpenCode is added if it is missing, as for signing in. If changes are waiting for a restart, run
  `dungeon reload` first.
- If you copy `opencode.json` itself, the dungeon gets the list with it and nothing is installed separately.
- `dungeon import opencode --remove` leaves them installed. Remove one with
  `dungeon exec -- opencode plugin remove NAME`, with its name as you added it.

Without `--add`, the named entries replace the selection. The review lists
plugin and tool files, scripts and other code in full. It counts Markdown,
JSON, YAML and text files per directory; `dungeon --verbose import opencode`
lists every file.

On a terminal, `import` then offers to restart an existing dungeon. Decline,
or use `--yes`, to apply it later with `dungeon reload`.

To drop copied plugin files, rerun `dungeon import opencode` without entry names,
review the defaults, then reload.

## Settings

You don't need a settings file: `dungeon` works without one. To change something for every
dungeon, or to see all there is to change, open it:

```sh
dungeon config edit
```

This makes `~/.config/dungeon/config.toml` the first time. It lists every setting with an
explanation, all commented out. Remove the `#` in front of a line to use it:

```toml
[network]

# Servers on this computer. Those listening only on 127.0.0.1 are never reachable.
#localhost = false

# Devices near you: private, VPN (Tailscale) and link-local addresses.
local_network = false
```

When you close the editor, Dungeon checks the file. If there is a mistake, it says where and
lets you correct it at once. Then it shows what changes in each running dungeon and offers to
restart it. `dungeon config` shows your settings in short.

To change one without an editor, name it. `dungeon config set --help` lists them all:

```sh
dungeon config set network.local_network off             # for every dungeon
dungeon -d work config set network.local_network on      # only for "work"
dungeon config set network.allow --add 192.168.1.50      # keep the rest of the list (--remove)
dungeon config set agent claude --folder ~/src/api       # only in that folder
dungeon config unset network.local_network               # back to the default
```

These only write the file and restart nothing. They say which running dungeons need a
`dungeon reload` for the change, or when else it counts. Without `-d` or `--folder` they are for
everything, also inside a shared folder.

One dungeon or folder can differ:

```toml
[dungeon]
work.network.local_network = true      # only the dungeon "work"

[folder]
"~/src/api".dungeon = "work"           # this folder and those in it
"~/src/api".agent = "claude"
```

- **The most specific setting wins.** What `[dungeon]` has for a dungeon wins over `[network]` and
  `[limits]`. Addresses in `allow` and `block` are added together instead. For folders, the
  closest one wins.
- **Limits belong to dungeons.** Folders in one dungeon share its limits. A project that needs
  its own gets its own dungeon.
- **Nothing changes by itself.** A dungeon that exists keeps its limits until it restarts, for
  example with `dungeon reload`. If another command, such as `share`, needs a restart, it shows these changes
  too and asks. `dungeon status` shows what would change, and `dungeon network` where each
  network setting comes from.
- **Mistakes stop Dungeon.** A misspelled setting is an error, not ignored. Until it is corrected,
  only `dungeon config edit` works, and `dungeon doctor`, which says what is wrong.
- **Commands write here too** and keep your comments: `dungeon config set`, `dungeon network`,
  `dungeon config agent`, `dungeon config default`, and `dungeon -d work ~/src/api`, which makes that folder open in
  `work`. `dungeon destroy` removes what is set for that dungeon.

`-d` and `DUNGEON_ENV` win over the file. Dungeon reads no settings from project folders, because
agents can change those: a repository cannot choose its own dungeon, image or limits. For the
same reason `config.toml` cannot be a link.

`image` applies only to new dungeons. The image must derive from the
[Dungeon image](../image/Containerfile), built with `--build-arg DUNGEON_HOME=$HOME`.

If you have a `defaults.json` from an earlier version, Dungeon turns it into `config.toml` once
and keeps the old file as `defaults.json.old`.

Dungeon tries Podman before Docker. To choose explicitly, run
`dungeon -d work init --engine docker` before the first launch.

## Desktop app

The app is optional: everything it does is also a command. It can:

- create, start, restart and delete dungeons, share folders with them, and show what they use;
- show and apply what changed in a [safe copy](#safe-mode);
- connect [apps and other computers](#connect-apps-and-other-computers), and add SSH keys;
- copy [OpenCode settings](#import-opencode-settings), change [Dungeon's](#settings) and find updates.

Agents, shells, sign-in, your own commands and [previews](#preview-a-web-app) open in your terminal
program. [Install it](distribution.md#desktop-app) and open **Dungeon** from your application menu.

It can also show the dungeons of another computer. Choose **Add or remove computers** at the top left and give
the name you use with `ssh`, such as `me@desktop`. This uses your own SSH login to that computer, not
the limited key that `dungeon connect` makes. That computer has to run Linux, with Dungeon on it, and
let you in without a password (a key, or an SSH agent). A Windows computer does not work for this. On
a Mac, which cannot run dungeons itself, this is what the app is for.

If something fails, the app shows Dungeon's reason first. Below it, under **Output**, is what the
command printed, which can come from an agent or a build.

## Look for updates

```sh
dungeon update --check
```

This shows which newer versions there are of Dungeon and of the agents in each dungeon, how old each
system image is, and the command for each update. It changes nothing and starts nothing, so the
agents of a stopped dungeon are not checked. It asks GitHub and npm for the newest versions, using
`curl`, and sends them nothing about you or your dungeons. Dungeon never looks by itself.

## Windows

Status: new, and tried on one Windows 11 computer. See
[validation](validation.md#results).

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
  features > OpenSSH Server**. Keep Dungeon in a folder without spaces in its path. The
  other computer logs in twice, once for the dungeon and once to let its key through your
  Windows account to that dungeon; for administrators Windows keeps those keys in `C:\ProgramData\ssh\administrators_authorized_keys`.
- **Tab completion.** `dungeon completion install` prints two lines to run in PowerShell.

To remove everything, including all dungeons and any code kept in that distribution:

```powershell
wsl --unregister dungeon
reg delete HKCU\Software\Microsoft\Windows\CurrentVersion\Run /v Dungeon /f
Remove-Item -Recurse $env:LOCALAPPDATA\dungeon, $HOME\.ssh\dungeon
```

Then delete the `Include dungeon/config` line from `.ssh\config`.
