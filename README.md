# Dungeon

Persistent Podman or Docker development guests for coding agents. Run OpenCode,
Claude Code and Codex inside a container with explicit live project directories
and a home volume that survives container recreation, so you log in once per
guest. Connect with the guest CLI, loopback key-only SSH, VS Code Remote SSH or
the host OpenCode UI through an SSH tunnel.
Part of [Agent Archaeology](https://agentarchaeology.ai/).

**Engineering preview, not audited isolation.** The supported host is Linux with
rootless Podman (preferred) or Docker CE. This release replaces the earlier
OpenShell-based implementation; old configurations and guests are not migrated.

## What it is

- **One guest per environment.** `dungeon up` builds a small local image,
  creates the container and starts key-only `sshd` as the unprivileged guest user.
- **Persistent home.** `/home/dungeon` is a named volume. Harnesses, logins,
  sessions and editor servers survive `down`, `recreate` and image updates.
  `destroy` deletes it.
- **Explicit projects.** Only directories you add appear at `/workspace/NAME`:
  live read/write (default), live read-only, or a one-time isolated copy.
  Host home, engine sockets and credential stores are never mounted.
- **Reviewed static config.** `dungeon import opencode` copies selected static
  OpenCode files into a private snapshot mounted read-only. Credentials and native
  databases are never copied.
- **One Rust binary.** It drives the engine CLI directly. There is no daemon, and the npm package only launches the binary.

See [architecture](docs/architecture.md) and [security](SECURITY.md).

## Install

Install Git, Rust (via rustup), an OpenSSH client and either rootless Podman or Docker CE.

```sh
git clone https://github.com/Dark-Roast-Cyber/dungeon.git
cd dungeon
./scripts/install-local.sh
export PATH="$HOME/.local/bin:$PATH"
```

For a trial without installing, run `cargo build --release --locked` and use
`target/release/dungeon`. See [distribution](docs/distribution.md).

## Quick start

```sh
dungeon                    # create or resume the default dungeon
dungeon ~/src/app          # approve a new live mount, then open the project
dungeon ~/src/app          # reuse it
dungeon -d work ~/src/app  # separate home, account, projects and SSH key
```

Choose your harness on first launch. With npm on the host, Dungeon installs
its own stable OpenCode client and connects over a tunnel. Claude Code and
Codex run in the guest terminal. You can use
the default dungeon indefinitely without naming it. A new live mount needs
approval because guest edits immediately change the host files. Applying a
mount to an existing container interrupts its processes but keeps its home.

```sh
dungeon status
dungeon -d work shell
dungeon -d work exec -- git status
dungeon -d work down
dungeon -d work up
```

From a directory inside a project, `run`, `exec`, `shell` and `code` start in the
matching `/workspace/NAME` path. `run`, `exec`, `shell`, `login` and `update harness`
start a stopped guest first.

## Commands

| Task | Command |
| --- | --- |
| Create an environment | `dungeon init [--engine auto\|podman\|docker] [--project PATH]... [--ssh-port N] [--image REF]` |
| Add or remove a project | `dungeon project add PATH [--name NAME] [--copy\|--readonly]` / `project remove NAME [--delete-copy]` / `project list` |
| Start / stop | `dungeon up` / `dungeon down` |
| Apply project, import or image changes | `dungeon recreate` (keeps the home volume) |
| Delete container, home volume and config | `dungeon destroy` |
| Inspect | `dungeon status`, `dungeon list` |
| Guest shell / command / harness | `dungeon shell`, `dungeon exec -- CMD`, `dungeon run opencode\|claude\|codex [ARGS]` |
| Log in inside the guest | `dungeon login opencode\|claude\|codex` |
| Rebuild the installed Dungeon CLI | `dungeon update` (from the [recorded source checkout](docs/distribution.md)) |
| Install or update harnesses | `dungeon -d work update` or `dungeon update harness [opencode\|claude\|codex]...` |
| Update guest system packages | `dungeon update system` (rebuilds with `--pull --no-cache`, then recreates) |
| Copy reviewed OpenCode config | `dungeon import opencode [ENTRY...]` / `--remove` |
| SSH / config / key | `dungeon ssh [-- ARGS]`, `dungeon ssh-config`, `dungeon key [--rotate]` |
| VS Code Remote SSH | `dungeon code [GUEST_PATH]` |
| Forward a guest port | `dungeon tunnel PORT [--local-port N]` |
| Host OpenCode UI on the guest server | `dungeon attach [--port 4096]` |

Select a dungeon with `-d NAME`, `-e NAME` or `DUNGEON_ENV` (default `default`).
For `update`, only an explicit name selects harness updates. Use
`dungeon -d default update` for the default dungeon. `dungeon update` always
targets the CLI, even with `DUNGEON_ENV` set.

### User and project defaults

The first choice is saved in `${XDG_CONFIG_HOME:-~/.config}/dungeon/defaults.json`.
Edit that file to change your default or add project overrides:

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

Use absolute, canonical paths. The closest matching directory wins. `harness`
selects what opens; `harnesses` adds tools to install if missing. Project lists
add to the user list. `image` selects a Dungeon-compatible image for a **new**
dungeon only. To try another harness once, run `dungeon --harness codex`.
Without an existing default, that choice becomes the default. In scripts,
`--yes` approves only the requested live mount.

### Projects: live, read-only or copied

```sh
dungeon -e work init --project ~/src/app            # live read/write at /workspace/app
dungeon -e work project add ~/src/docs --readonly   # live, guest cannot write
dungeon -e work project add ~/src/app --copy --name app-scratch
dungeon -e work recreate                            # apply project changes (home is kept)
dungeon -e work project list                        # /workspace/NAME  MODE  HOST_SOURCE
```

| Mode | Guest sees | Guest writes reach | Lifetime |
| --- | --- | --- | --- |
| live (default) | the host directory | the host directory, immediately | host directory |
| `--readonly` | the host directory | nothing (read-only mount) | host directory |
| `--copy` | a private copy made once at `project add` | only the copy | until `project remove NAME --delete-copy` or `destroy` |

A copy is taken once into `envs/NAME/copies/PROJECT` and mounted read/write in
place of the source. It survives `down`, `recreate` and `update system`, is never
refreshed, and is never written back. It keeps working if the source moves or is
deleted. Symlinks, sockets, FIFOs, devices, names with control characters and
credential-like names (`.env*`, `*.env`, `.ssh`, `.aws`, `.gnupg`, `.npmrc`,
`.netrc`, `auth.json`, `credentials*`, `id_rsa`/`id_ed25519`-style keys, `*.pem`,
`*.key`) are skipped and listed. Everything else, including `.git`, is copied as is;
this is not a secret scanner. Dungeon has no sync or export; to keep guest
changes, copy them out of the copy directory yourself. The current-directory mapping
only follows live projects, so from a copy's source directory `run`, `exec` and
`shell` do not start in the copy; use `dungeon code /workspace/NAME` or `cd` in the guest.

`project remove NAME` refuses a copy, because its guest changes exist nowhere
else. `--delete-copy` removes it and deletes its data. Removing a live or read-only
project never touches host files. A host directory can be one live project and
any number of copies under different names.

### Engine selection

`init --engine auto` (default) records the first usable engine: rootless Podman,
then Docker. `--engine podman|docker` or `DUNGEON_ENGINE` overrides it. The choice
is saved; to switch engines, `destroy` and `init` again. Dungeon clears engine host
overrides (`DOCKER_HOST`, `CONTAINER_HOST`) and uses Docker's `default` context, so
only the local engine is used.

### Harnesses and login

The first interactive launch of each harness in each dungeon asks whether to
sign in or skip setup. Enter skips and preserves any existing guest login.
`--auth login` and `--auth skip` select the same actions explicitly. Without
a terminal, launch leaves the choice pending unless a flag is set. To sign
in later, use `dungeon login opencode`, `dungeon login claude` or
`dungeon login codex`. These commands install the requested harness if missing
and include it in future `dungeon -d NAME update` runs. Host credentials are not linked.

`update harness` runs `npm install --global PACKAGE@latest` inside the guest with the
prefix `~/.local`, for `@opencode/cli`, `@anthropic-ai/claude-code` and
`@openai/codex`. The installs persist in the home volume. Login uses each vendor's own flow inside the guest:

| Harness | `dungeon login` runs | `status` reports login from |
| --- | --- | --- |
| OpenCode | `opencode auth login --standalone` | not checked; use `/connect` or `opencode auth list` |
| Claude Code | `claude auth login` | `claude auth status` exit code |
| Codex | `codex login --device-auth` | `codex login status` exit code |

Open the vendor URL on your host and paste any code only into the guest terminal.
Credentials stay in the guest home. Dungeon never reads, copies or synchronizes them.

**Use one dungeon per account boundary.** If several projects use the same
account, open them in the default dungeon and sign in once. For separate work
and personal accounts, use `dungeon -d work login claude` and
`dungeon -d personal login claude` after setting up those dungeons.
Each has independent credentials and session history. All projects and tools
inside a dungeon can use that dungeon's credentials.

**Remote terminal:** If your browser runs on a different machine than Dungeon,
the browser's `localhost` points to that machine. Prefer device codes or paste
the redirected URL directly into the guest prompt when offered.

**Browser login:** Dungeon watches for a loopback listener during login and
temporarily forwards the matching port over SSH. Use the login command in a
terminal, then open the vendor URL on the same host. For a localhost redirect,
wait for the forwarding message before completing sign-in.

```sh
dungeon -d work login opencode
dungeon -d work login claude
dungeon -d work login codex --browser   # omit --browser for device code
```

The tunnel closes when login exits. OpenCode's [OpenAI flow](https://github.com/anomalyco/opencode/blob/v2.6.3/packages/core/src/plugin/provider/openai.ts)
uses 1455 or 1457; other providers can choose a random port. Device codes and
paste-back flows don't need a callback tunnel.

Automatic forwarding applies to Dungeon's login commands and setup, not
`/connect` inside an existing UI. If detection is ambiguous, run
`dungeon -d work tunnel PORT` in another terminal using the actual callback
port, then Ctrl-C when done. If that host port is busy, stop and free it or
use device authentication. Keep callback URLs private.

### SSH, VS Code and tunnels

`up` generates an ed25519 client key under
`${XDG_CONFIG_HOME:-~/.config}/dungeon/envs/NAME/`. It installs the public key in
the guest and pins the guest host key, which lives in the persistent home and
stays stable across recreation. The port is published on `127.0.0.1` only.

```sh
dungeon ssh                                  # uses only Dungeon's private ssh_config
dungeon ssh-config                           # print the Host block
dungeon -e work key --add ~/keys/laptop.pub  # authorize another Ed25519 public key
dungeon -e work key --clear-extra            # revoke all additional keys
dungeon tunnel 3000                          # http://127.0.0.1:3000 -> guest 127.0.0.1:3000
```

Additional keys survive recreation and rotation of the generated key. They grant
the same guest access, including guest logins and writable projects. Changes apply
immediately when running, otherwise on the next `up`.

For VS Code or plain `ssh dungeon-NAME`, add this line once to `~/.ssh/config`
(Dungeon never edits it):

```text
Include ~/.config/dungeon/ssh_config
```

Then `dungeon code` opens `code --remote ssh-remote+dungeon-NAME /workspace/PROJECT`.
VS Code installs its server in the guest home, so it persists.

### Host OpenCode UI

`dungeon attach` starts `opencode serve` on guest loopback with a fresh random
password and opens an SSH tunnel to a random host loopback port. It then runs the
host `opencode --server URL` with that password. Leaving the UI stops the tunnel and the guest
server. On first attach or a version mismatch, Dungeon installs `@opencode/cli@latest`
in `${XDG_CONFIG_HOME:-~/.config}/dungeon/client` using host npm. It reuses that
client when versions match and leaves your global OpenCode installation alone.
Run `dungeon update harness opencode` to refresh the guest; the client follows
on the next attach. With no host npm, Dungeon can use OpenCode on `PATH`.
If neither is available, bare launch uses the guest CLI.

### Static OpenCode configuration

| Launch option | What happens |
| --- | --- |
| `--config follow` (default) | Interactive OpenCode launches offer to refresh changed static files after review. |
| `--config copy` | Review and copy once. Keep that snapshot across launches. |
| `--config renew` | Replace the snapshot after review. If previously disabled, switch to copy. |
| `--config none` | Remove the imported snapshot. Keep guest preferences, logins and sessions. |

The mode is saved per dungeon. Declining the first import disables further
offers until `--config follow`. Approved changes recreate the container.
For a fresh guest home, choose a new name: `dungeon -d clean --config none`.

```sh
dungeon import opencode                 # AGENTS.md + agents/commands/skills/themes
dungeon import opencode opencode.json   # JSON config only when named (it can embed provider keys)
dungeon recreate                        # mount the approved snapshot read-only
```

The review lists every file. Symlinks, `node_modules`, `.git`, `auth.json`,
environment files, key files and database files are skipped. After approval the
bytes are copied to `envs/NAME/import/opencode` and mounted read-only at
`~/.config/opencode/ENTRY`. The source is not mounted, and nothing is written back.
Claude Code and Codex configuration imports are not supported.

**Plugins and custom tools are opt-in.** Setup warns about `plugin`, `plugins`,
`tool` and `tools` and skips them. To include one, name every entry you want
to keep, for example `dungeon import opencode AGENTS.md agents plugins`.
Each import replaces the snapshot. Run `dungeon recreate` to apply it.
To drop previously imported plugins, rerun `dungeon import opencode` without
entry names, review the list, then recreate. Guest-installed and project-local
extensions are separate.

### What may need guest setup

- **OpenCode:** `/plugins` distinguishes server failures from client plugins.
  [TUI plugins](https://opencode.ai/docs/cli/plugins) can run on the host;
  server plugins need compatible guest dependencies and the
  [OpenCode 2 plugin API](https://opencode.ai/docs/build/plugins/migrate-v1).
- **Commands, skills, hooks and MCP:** host paths and binaries may be absent,
  and `localhost` inside the guest refers to the guest. Check project-local
  [Claude Code settings](https://code.claude.com/docs/en/settings) and
  [Codex configuration](https://developers.openai.com/codex/config-basic)
  when opening a mounted repository. They can still apply after project trust.
- **Git and login:** host SSH agents, signing keys and keyrings are not shared.
  Check guest authentication and Git identity before pushing or signing.

### System packages and custom images

Anything installed outside `/home/dungeon` is lost on `recreate`. Use home-local
installs (npm prefix `~/.local`, rustup, uv) for durable tools. For system
packages, build an image `FROM localhost/dungeon-guest:VERSION-uUID-gGID` and
select it with `init --image REF`. `update system` then pulls that reference
instead of rebuilding.

## Development

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
node --test npm/launcher/test/platform.test.mjs npm/test/stage-packages.test.mjs scripts/check-release.test.mjs
node scripts/check-release.mjs
```

The guest recipe is in [`image/`](image/). [Validation](docs/validation.md) records
what has been exercised on real engines.

Apache-2.0. Third-party engines, images and agents keep their own licenses and terms.
