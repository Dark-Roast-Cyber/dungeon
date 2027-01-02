# Architecture

Dungeon manages persistent development guests for coding agents. It owns guest
lifecycle, project mounts, reviewed config snapshots, SSH access and a few
connection helpers. Agents own prompts, models, sessions and orchestration. The
container engine owns isolation.

```text
developer / desktop apps / VS Code
  -> dungeon (one Rust binary)
     -> podman|docker CLI (one command boundary)        -> guest container
     -> ssh / ssh-keygen (private config, loopback only) -> guest sshd :2222
```

## Modules

- `cli`: command dispatch and which dungeon a command means. Below it: `args`, `open`,
  `login`, `lifecycle` (install, reload, update, destroy), `folders` (sharing and safe
  copies), `connect` (also `key`), `config`, `status` (also `doctor`), `facts` (`status --json`), `usage`,
  `versions` (`update --check`) and `completion`.
- `env`: private per-environment configuration, project validation and cwd mapping.
- `engine`: engine selection, the single engine command boundary, image build,
  container create arguments, lifecycle and guest exec.
- `ssh`: client key, host-key pinning, private `ssh_config`, `ssh` invocation,
  validation of additional public keys and their `ssh-copy-id` install.
- `import`: reviewed OpenCode static-config snapshot.
- `packages`: which npm packages the `plugins` list of an OpenCode configuration names. `cli/lifecycle`
  installs the approved ones with the guest's own `opencode plugin add`; nothing is recorded.
- `update`: rebuild the source-installed CLI using its installer receipt.
- `copy`: safe-mode project copy (`--safe`), its hash baseline, refresh and reviewed write-back, all walked without following symlinks.
- `usage`: reading what a container uses from its cgroup, and measuring folders.
- `ui`: stderr rendering only: headings, progress for long commands, the import review.
- `windows/`: Dungeon on Windows; see [below](#windows). It holds all of `dungeon.exe`.
- `image/`: the guest recipe (`Containerfile`, `sshd_config`, `entrypoint`, `session`, `tmux.conf`),
  embedded in the binary and written to a temporary build context.

There is no backend trait, daemon, plugin ABI, policy language or compatibility layer.
The npm package is a launcher for the native binary and implements no behavior.

`dungeon list --json` is for other programs. It prints an array with, for each dungeon:
`name`, `default` (commands use it outside shared folders), `engine`, `state`
(`not started yet`, `running`, `stopped` or the engine's own word),
`restart_needed` (changes are waiting), `folders` (`path`, `name` and `mode` as in
`config.json` below), `agents`, `ssh_port` and `error`. What could not be found out is null
or empty, and `error` says why. It contains no logins or keys. Treat paths and names as
untrusted text.

It is cheap enough to ask for every few seconds. Three other commands say more: two slower ones, and
`usage`. They print one line with `"format": 1`; fields may be added to a format. They exit with 0 even if something could not be found
out, but like every command they stop at a mistake in `config.toml`. Here too null is unknown, and all
text is as it was found: the reader must clean it before showing it.

`dungeon status --json` describes one dungeon, also one that does not exist (`state` is null and
`error` says so). `problems` has the reasons for other nulls:

```text
{"format", "name", "engine", "state", "error",
 "image":    {"name", "custom", "present"},             the image the next restart uses
 "restart":  {"needed", "changes": [TEXT], "exact"},    exact is false if changes cannot name them
 "folders":  [{"path", "local_path", "name", "mode", "inside", "exists", "settings_folder", "pending"}],
 "network":  {"localhost", "local_network", "internet", "allow", "block", "in_effect"},
 "limits":   {"git_guard", "no_nested_containers", "pids_limit", "nesting_blocked"},
 "agents":   [{"agent", "name", "selected", "installed", "version", "signed_in"}],    always all three
 "running":  [TEXT],                                    what a restart would stop
 "opencode": {"mode", "imported", "shared", "outdated", "available"},
 "ssh":      {"name", "port", "user", "key_file", "host_key", "extra_keys", "reachable"},
 "problems": [TEXT]}
```

- `local_path` and `key_file` are spelled for programs on this computer: behind `dungeon.exe` the
  Windows way. There `key_file` is the copy that `connect local` makes, and null before that.
- `inside` is the folder's path in the dungeon. `pending` counts a safe copy's changes, and is null for
  other folders. `extra_keys` is a number, `host_key` a fingerprint.
- `in_effect`, `nesting_blocked` and `reachable` are checked in the running dungeon, otherwise null.
  `nesting_blocked` is also null without that limit, and `pids_limit` if the engine's own applies.
- OpenCode's `signed_in` is always null: it has no command that tells. Its `available` names what
  `import opencode` can copy from the user's own settings.

`dungeon usage --json` tells what every dungeon uses of this computer, or with `-d` only one. It is as
cheap as `list --json`; with `--disk` it can take a minute:

```text
{"format", "time",                                     seconds since 1970, with a fraction
 "computer": {"processors", "memory"},
 "dungeons": [{"name", "state", "cpu_seconds", "memory", "processes",
               "disk": null or {"home", "copies", "image"}, "error"}]}
```

- `cpu_seconds` is the processor time since the dungeon started, and `time` is when it was read, for all
  dungeons at once. How busy one was between two answers is the growth of `cpu_seconds` divided by that of
  `time`: 1 is one processor. If `cpu_seconds` shrank, it was restarted.
- Sizes are in bytes. `memory` leaves out `inactive_file`, as `docker stats` does. The three live numbers
  are null unless it is running, and where they cannot be read: with cgroup v1 or Docker Desktop. They
  come from the kernel here, never from the dungeon or from the engine's own statistics.
- `disk` is null without `--disk`. `copies` is the sum of its safe copies. `image` is the system image, which
  dungeons can share, so do not add it up. A number is null if it could not be measured in time.
  Docker itself says how large `home` is, because only root can read it there.

`dungeon update --check --json` compares versions for Dungeon and every dungeon:

```text
{"format",
 "self":     {"installed", "newest", "available", "install", "can_update", "notes", "error"},
 "agents":   {"opencode" | "claude" | "codex": {"newest", "error"}},
 "dungeons": [{"name", "state", "agents": [{"agent", "installed", "available"}],
               "image_built", "restart_needed", "error"}]}
```

- `install` is `release` (`scripts/install.sh` put it there), `source` or `other`. `available` is null
  for `source`, because `update self` rebuilds whatever the checkout has. `can_update` is true for the
  first two on Linux. `notes` is the address of the newest release.
- A running dungeon lists the agents it has, another one those chosen for it, with `installed` null.
- `image_built` is the time its system image was built, null if there is no image yet.

`dungeon config --json` shows `config.toml` the same way:

```text
{"format": 1, "file": PATH, "error": null or TEXT,
 "settings": [{"key", "type", "choices", "scopes", "default", "value", "effective", "applies", "title", "help"}],
 "dungeons": [{"name", "exists", "settings": [{"key", "general", "own", "effective"}]}],
 "folders": [{"key", "path", "own": {"dungeon", "agent", "agents", "image"}}],
 "boot": {"on": true, false or null, "commands": [TEXT]}}
```

- `type` is `bool`, `choice`, `choices`, `number`, `text` or `addresses`; the two agent types have `choices`.
  `scopes` are `general`, `dungeon` (`-d`) and `folder` (`--folder`). `applies` is `now`, `next_open`,
  `restart` or `new_dungeons`.
- `value`, `general` and `own` are what the file has at that place, null if nothing. `effective` is what
  the file comes down to, not whether a running dungeon has it: see `restart_needed` above. For
  `limits.pids_limit`, 0 in the file and null in `effective` are the engine's own limit.
- `dungeons` are all that exist and all that the file names. A folder's `dungeon` is set with
  `config set default_dungeon NAME --folder PATH`; `dungeon` works there as the key too.
- If the file has a mistake, `error` says so, the exit code is still 0, each `value` and `effective` is null
  and `folders` is empty. `boot.on` is null where the engine decides or it is not known; `commands` are
  what `dungeon config boot` would run.

To change a setting, run `dungeon [-d NAME] config set KEY VALUE... [--folder PATH]`, or `unset`. For
lists, `--add` and `--remove` leave entries of other writers alone. The keys are in one table,
`SETTINGS` in `src/settings.rs`; `help` is the comment above the key in `src/config.toml`.

With the hidden `--ask TOKEN`, a command sends its yes-or-no questions to the program that started
it instead of needing a terminal. `src/question.rs` has the format. They are the same questions:
`--yes` still does not answer for stopping running work. The error that a command ends with is then also
JSON, with the token, so that output of a dungeon cannot pass for it.

[`gui/`](../gui/README.md) is the optional desktop app. It reads this JSON, runs `dungeon` commands and
shows their questions, on this computer or through the user's own `ssh` on another one. It decides
nothing itself and never passes `--yes`; what it can do, commands can too. What needs a terminal, such
as an agent, opens in one. It is a separate crate with its own lockfile, and no part of the main binary.

## State

| What | Where | Lifetime |
| --- | --- | --- |
| Your settings: defaults, limits for all or one dungeon, folders | `${XDG_CONFIG_HOME:-~/.config}/dungeon/config.toml` | a dungeon's own part until `destroy` |
| What Dungeon records (`config.json`), SSH key, `known_hosts`, `ssh_config`, import snapshot | `${XDG_CONFIG_HOME:-~/.config}/dungeon/envs/NAME/` (0700) | until `destroy` |
| Project copies (guest-writable) | `envs/NAME/copies/PROJECT` | until `discard` or `destroy` |
| Copy baselines (path to SHA-256 at copy time, advanced by `apply` and reopen) | `envs/NAME/baselines/PROJECT.json` | with the copy |
| Guest home: harnesses, logins, sessions, sshd host key, VS Code server | volume `dungeon-NAME-home` at the host home's path | until `destroy` |
| Guest system files | container `dungeon-NAME` | until `reload` |
| Image | `localhost/dungeon-guest:VERSION-uUID-gGID-HASH` (or `--image`) | engine cache |

`config.json` schema 3:

```json
{
  "schema": 3,
  "engine": "podman",
  "ssh_port": 42022,
  "harnesses": ["opencode", "codex"],
  "auth_setup": ["opencode"],
  "opencode_config": "copy",
  "projects": [
    { "path": "/home/me/src/app", "name": "app", "mode": "live" },
    { "path": "/home/me/src/app", "name": "app-scratch", "mode": "copy" }
  ],
  "opencode_import": ["AGENTS.md", "agents"]
}
```

`config.toml` is for people; `config.json` is Dungeon's own. `src/settings.rs` reads the first,
combines the general and the dungeon's own limits when an `Env` is loaded, and edits the file in
place. The limits are not copied to `config.json`: the container's spec digest already tells
whether they are in effect. A command that saves `config.json` keeps what another one changed in it
since it was read, and refuses if both changed the same thing (`Env::save`).

`auth_setup` names harnesses whose setup was skipped or whose login command
succeeded. It does not record credentials or indicate current login status.

`mode` is `live` (default when absent), `readonly` or `copy`. For a copy, `path`
records the original folder, which is compared on reopening, `diff` and `apply` and never
mounted; the mount source is `envs/NAME/copies/NAME`. A missing copy stops `up` with a message and is never recopied.

`Env::guest_path` decides where a project appears: its host path, or `/workspace/NAME` when
that would hide guest system files or, for a copy, overlap another project. `up` links
`/workspace/NAME` to it. `env::guest_home` is the host home's path, or `/home/dungeon` when
an image cannot use that; then `up` also adds `~/PATH` links. Links and mount points made
are listed in `~/.dungeon/` in the guest, so those of removed projects go away.

A project that supplies `~/.config/opencode` replaces the import mounts, and
`envs/NAME/opencode-service.json` is mounted over its `service.json`. It is created with a
password because OpenCode replaces the file by renaming, which a mount prevents.

Older OpenShell-era configurations (`dungeon/projects/...`, schema 2) are neither
read nor migrated. Remove old guests with the engine or with the previous release.

## Lifecycle

`dungeon [PATH]` resolves the harness from `--agent`, the most specific
`folder` entry, `agent` in `config.toml` or a prompt. It creates a missing dungeon,
asks before sharing a new path, and combines approved mount and static
snapshot changes into one recreation. Otherwise it reuses the guest.
Missing harnesses are installed using fixed npm package mappings. Every harness
opens with its guest CLI. OpenCode's uses the guest's shared background service.

`up`:

1. Inspect `dungeon-NAME`. A same-named container without the env label is refused.
2. If the container exists but its `dev.dungeon.spec` digest differs from the
   current create arguments, it stops with "apply them with `dungeon reload`". Interactive
   `dungeon` first shows the difference from `created.json`, the arguments
   recorded at creation, and recreates after a typed answer. If declined, it
   opens the running guest with its old settings.
3. If absent: build the image if missing, create the labeled volume if missing,
   create the mount points inside it with a short-lived container, then create the
   container. `reload` and `update` do this before removing the old one.
4. Start the container if it is not running.
5. Install the public key in `~/.dungeon/authorized_keys` through `engine exec`.
   Read and validate the guest host key, then write `known_hosts` and `ssh_config`.

`update`:

1. Show changed create arguments; on a terminal, ask unless `--yes`.
2. Rebuild with `--pull --no-cache` (or pull a custom image) while the guest runs.
3. List running work and ask before stopping it. `--yes` does not answer this.
4. Install the selected harnesses into the home volume.
5. Stop OpenCode's service and the container, remove it, then `up`.
6. Start the service again if it was running, and remove unused older images
   carrying Dungeon's image label.

`reload` skips steps 2 and 4, and prunes only when Dungeon's own image changed. The hidden `recreate` is `reload --yes`, and
`update system` skips step 4. `share` and `unshare` save the change, then do steps 3, 5
and 6; while work is running and nobody can answer, they leave it for `reload`. `update agent`
restarts the OpenCode service unless an agent is working.

Running work is every top-level guest process except init, sshd, the OpenCode
service and an SSH tunnel's `cat`, plus the agents `/api/session/active` reports and tmux
sessions. `image/session` names those after the agent and a hash of the folder's path and
inode. It is also the command `dungeon` runs with `keep_running`, passed along so that the
image's version does not matter.
`destroy` removes container, volume and the env directory after confirmation.

## Container options

Security create arguments are fixed (see
[container settings](../SECURITY.md#container-settings)). There is no SELinux label
field, and `config.json` and `config.toml` reject unknown fields.
Private labeling ([#49](https://github.com/Dark-Roast-Cyber/dungeon/issues/49))
is deferred, not implemented. The optional `pids_limit`, `git_guard` and
`no_nested_containers` limits in `config.toml` (`init --pids-limit`, `--git-guard`,
`--no-nested-containers`) only narrow the guest and are off by default. A future option that changes containment must fail closed:

- a closed, typed field in `config.toml`; absent means today's behavior;
- shown for review before it applies, never granted by project content;
- part of `create_args`, so the spec digest reports drift and only `reload`
  applies it;
- checked against the recorded engine before create, refusing an unsupported
  combination instead of falling back to wider access;
- confirmed from engine inspect after create, stopping with an error when the
  effective setting differs from the request;
- shown in `status` as requested and effective;
- documented as available only after live validation is recorded in
  [validation](validation.md).

### Network limits

The `network` field ([what it covers](../SECURITY.md#network-limits)) is turned into a list of
IPv4 routes by `src/network.rs`, which does no I/O. `engine.rs` makes a Podman network
`dungeon-NAME-net-HASH` with those routes, no default route and `isolate=strict`, without which
the guest could reach containers on Podman's other networks. HASH covers the rules, so changing them
changes the create arguments and needs a reload. This computer's addresses are not part of it:
a laptop changing networks should not ask for a restart. A stopped guest whose network no
longer fits is made again on the next start, and `status` reports a running one.

Routes are used because Podman keeps them with the network and applies them at each start. A
firewall in the guest's network namespace would be gone after a restart by the engine, and a proxy
would need a process of its own.

## Windows

`dungeon.exe` is a front end for the same Linux program. `src/windows/mod.rs` has the
overview. `front.rs` creates the WSL distribution `dungeon` from Ubuntu 26.04, runs
`setup.sh` in it, and repeats that script whenever the shipped files change, without
restarting anything. It passes each command on as one encoded word holding the arguments,
the folder and the Windows home. The Linux program decodes it and starts itself again
with `DUNGEON_WINDOWS_HOME` set, which is how the rest of the code knows about Windows:

- `cli/args.rs` translates path arguments only; arguments for an agent stay untouched.
- `paths::user_home` is the Windows home. It is `~` in messages, the source of imports, and
  protected like the Linux home.
- `connect` writes `~/.ssh/dungeon` in the Windows home, and `up`, `key` and `destroy`
  keep it current.

WSL stops a distribution shortly after its last `wsl.exe` ends, even with services running.
So each command leaves a windowless `wsl.exe` running `keep-awake`, of which one stays
until no container and no command runs. WSL's own idle timeouts are not changed because
they apply to all distributions.

The alternative, WSL's built-in containers (`wslc`), would be a second engine with
unconfirmed support for the options Dungeon needs.

## Guest image

Based on `debian:trixie-slim` with bash, git, curl, Node.js/npm, OpenSSH, ripgrep and
basic tools. The `dungeon` user gets the host UID/GID and home path from build arguments,
and `/home/dungeon` links to that home. The image tag includes a hash of the recipe, so a
changed one is rebuilt. A custom image needs a matching `dev.dungeon.home` label. The home
skeleton includes `~/.config/opencode` and `~/.local/bin`, so read-only snapshot
mount points sit inside a guest-owned, writable parent. The entrypoint creates the
sshd host key in the home volume once, then execs key-only `sshd` as that user.
`npm_config_prefix=~/.local` makes `npm install --global` land in the home volume.

## Engine selection

At `init`, `auto` probes `podman info`, then `docker version` (each with a 20-second
deadline) and records the first that succeeds. An explicit `--engine` or `DUNGEON_ENGINE`
must succeed. The recorded engine is used from then on, with no fallback.

## Connect

Apps reach a guest through the SSH name `dungeon-NAME.COMPUTER` (`ssh::name`), so dungeons of the
same name on two computers stay apart. Dungeon's own commands use the short `dungeon-NAME`
(`ssh::alias`) with its private config. The container's hostname has the computer too, but
is left out of the spec digest, so renaming a computer needs no restart. `src/remote.rs` renders the
script that sets this name up on this or another computer and lists how to
open each selected harness, and the line with which another computer fetches it; that list and `src/apps.sh`, which offers to set apps up, are the only per-app knowledge. `src/access.rs` limits what the other computer's key may do on this host. The host's own
SSH server is the entry point for other computers, so there is no Dungeon service.

`connect` offers those two places and nothing else; `ssh`, `code` and `key --add` are commands of
their own, and `status -v` prints the SSH details. It runs `up` when the guest is not running,
which creates or starts the configured container and refuses configuration drift. It adds no
mounts and performs no login. Only the interactive menu creates a missing dungeon, after the
user agrees, through the same `create` path as `init`.

## Guest services

[Decision for #57](https://github.com/Dark-Roast-Cyber/dungeon/issues/57):
keep one foreground `dungeon tunnel` per TCP service. The host user chooses
the port and starts the forward. Dungeon does not start preview forwards
from project files or guest output. No watcher, background service, persistent approval or
additional engine publish is needed. The guest end connects to `localhost`,
so services bound to guest `127.0.0.1` or `::1` both work. See the [preview example](guide.md#preview-a-web-app).

- The host port defaults to the guest port. On a collision SSH exits; choose
  a free `--local-port` explicitly. Use a different host port per dungeon.
  A startup message alone does not confirm that the service is ready.
- The SSH connection carries TCP, including WebSockets and database connections.
  A restart or recreation breaks active connections. Restart the forward and
  reconnect the client. `status` gives a command hint; it tracks no listeners.
- SSH authenticates the forward to the guest. Any local user can connect to
  its host socket. Keep service authentication in place, treat preview content
  as untrusted and stop the forward when done. Cookies for `127.0.0.1` can
  span ports. Use a separate browser profile for untrusted previews.
- [CLI guidance](https://github.com/Dark-Roast-Cyber/dungeon/issues/61) is
  separate from editor-managed forwards and the temporary forwards used
  by [login](../SECURITY.md#credentials-and-configuration-imports).

## Browser login

`login` runs interactively through the engine. A guest-side Node probe matches
Linux `/proc` listening socket inodes to that command and its descendants.
For OpenCode the first standalone service listener is the baseline; a second
listener can be a callback. For Claude and Codex browser login a single
listener qualifies. Ambiguous results select no port. A temporary SSH local
forward follows the selected loopback address and closes with login. Codex
device authentication bypasses the probe. The forwarded port is printed only
with `--verbose`.
