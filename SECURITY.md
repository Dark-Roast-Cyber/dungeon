# Security boundary

## Reporting

Do not disclose a suspected vulnerability in a public issue, pull request, or discussion. Use [private vulnerability reporting](https://github.com/Dark-Roast-Cyber/dungeon/security/advisories/new). If that form is unavailable, send the report privately to `public@christiant.io`, the maintainer contact on the [Dark Roast Cyber profile](https://github.com/Dark-Roast-Cyber). Include a minimal synthetic reproduction, the affected commit or tag, and the impact. Do not send credentials, tokens, session stores, or live project data. No response deadline is promised.

Dungeon is an engineering preview and has not had an independent security audit.

## What Dungeon is

A guest is an ordinary rootless-Podman or Docker container. Its isolation is the
engine's standard namespace and cgroup isolation, on this computer's own kernel. The engine's
default seccomp profile applies; [one option](#nested-containers) narrows it. Outbound
network access is the engine default, which is unrestricted, unless you
[limit it](#network-limits).
Treat the agent, project content, downloaded code and guest-written files as untrusted.
Trust the host administrator, the Dungeon binary and its private configuration,
the engine, and the selected base image.

Docker daemon access is effectively host-root authority. Rootless Podman is preferred.

## Container settings

Dungeon includes its container settings in a spec digest. If the requested
settings change, check `dungeon status` and review the shared folders before
running `dungeon reload`.

- **User mapping.** Dungeon refuses host root and sets the guest UID and GID to
  match the host user. Rootless Podman also uses `--userns=keep-id` and runs
  without a root daemon. The supported Docker CE configuration has a root
  daemon; access to it gives the host user root-level authority. Neither setup
  protects writable mounts from the agent or guarantees safety from kernel bugs.
- **Process privileges.** `--cap-drop=ALL` drops Linux capabilities.
  `no-new-privileges` prevents gaining privileges through setuid, setgid or
  file capabilities on exec. Neither removes permissions the user already has.
  `--init` reaps orphaned processes and forwards signals. Dungeon sets no
  resource limits by default, so the engine's own defaults apply (Podman's
  `containers.conf` usually caps processes; Docker does not). `dungeon init
  --pids-limit N` caps a new guest's processes and threads, so a runaway build or
  fork loop cannot exhaust the host's process table. Memory and CPU are not limited.
- **SELinux.** `label=disable` disables the engine's normal SELinux confinement
  for this guest, including container type and per-container label separation.
  This trades isolation for usability. On the Fedora host in
  [validation](docs/validation.md#what-the-checks-found) the
  guest's PID 1 ran as `container_runtime_t`, the engine's own domain, so
  SELinux adds little beyond ordinary file permissions. A kernel or engine escape
  lands with the host user's full rights. Dungeon leaves host enforcement
  unchanged and does not request relabeling of bind sources. Use a disposable
  copy for untrusted changes, and keep secrets out of everything the guest can read.
- **Mounts.** Dungeon mounts one home volume at the path of the host home, explicitly
  selected projects and optional read-only snapshots. It shares no host home,
  engine socket, SSH agent or credential store. With Podman every mount from the host is
  `nosuid,nodev`, so set-user-ID programs and device files in it have no effect. Docker
  has no such option for bind mounts; there `no-new-privileges` and the missing
  capabilities do that work alone, as they also do with Podman.
- **Networking.** The engine publishes only `127.0.0.1:PORT -> 2222`.
  Other local users can reach that socket; [SSH](#ssh) requires a key.
  Without [network limits](#network-limits), nothing restricts outbound traffic. That includes your local
  network, host services that listen on a non-loopback address (Docker's bridge
  gateway, Podman's `host.containers.internal`), and a cloud instance's metadata
  address. Exact reach depends on the engine's network mode; host services on
  `127.0.0.1` are normally out of reach.

### Nested containers

With Podman, a program in the guest can by default create a user namespace, and in it
its own mount and network namespaces. It gains no rights on the host that way, but it is
root inside them and can use parts of the kernel that are otherwise closed to it, such as
mounting file systems, nftables and raw sockets. Many kernel vulnerabilities need exactly that.
Docker's default profile refuses namespaces.

Podman, and so Dungeon itself, does not work inside a dungeon: it needs rights that the guest is
denied. In a test on 2026-12-29 it only worked with `--privileged`, so there is no option for it.
For a separate environment, use another dungeon: `dungeon -d NAME`.

`dungeon init --no-nested-containers` (stored as `"no_nested_containers": true`) refuses
them with both engines:

- Podman gets a copy of its own seccomp profile, made when the container is, that refuses
  `unshare`, `clone` with a namespace flag, and `clone3`, whose flags a filter cannot
  read. If the profile cannot be read, or allows calls it does not name, no container is made.
- Docker is told to use its built-in profile, even if its daemon is set to another one.
- After each start by Dungeon it tries to make a user namespace in the guest. If that works or
  cannot be checked, it stops the dungeon with an error. `status` checks again.
  An engine that restarts the container by itself keeps the profile but skips this check.

It is off by default because it breaks programs that sandbox themselves: Codex runs
commands in a sandbox made this way and fails without it. Turning Codex's sandbox off leaves the
dungeon as the only boundary. It lowers the exposure to kernel bugs and does not replace
kernel updates: install them, and restart into them, whether it is on or not.

### Network limits

`dungeon network` limits what a guest can reach, with Podman only. Everything is allowed by default.

| Setting | Covers |
| --- | --- |
| `localhost` | Services on this computer that listen on more than `127.0.0.1`. Those on `127.0.0.1` are out of reach either way |
| `local_network` | `10/8`, `172.16/12`, `192.168/16`, `100.64/10` (carriers, Tailscale) and `169.254/16`, which includes cloud metadata services |
| `internet` | Every other address |
| `allow`, `block` | IPv4 addresses and ranges. `block` wins over `allow`, which wins over the three settings |

As soon as one is limited, the guest gets a Podman network of its own that has routes only
to what is allowed. The guest has no right to change routes, also not from a user namespace
it makes. Podman applies them at every start, also one Dungeon has no part in. After each start
by Dungeon it compares the routes in the guest's kernel with the rules, and stops the dungeon if
they differ; `status` compares them again. SSH to the guest works whatever the limits.

What it does not do:

- It filters addresses, not names, ports or content. Anything allowed can be used to send
  data out, and one allowed address can serve many sites. There is no proxy.
- With `internet` on, names are looked up through Podman, so a guest can look up names in your local
  network. With it off, only DNS servers you allow answer.
- With `localhost` off, every address this computer has when the network is made is left out.
  If it gets another one while `local_network` is on, that address is reachable until the
  next `reload`; `status` then says the limits are not in effect. Allowing a range does not
  open this computer's address in it; allowing that exact address does.
- A local network that uses public addresses counts as internet. Block its range.
- There is no IPv6 in a dungeon with limits. Other containers of yours are unreachable
  except through ports they publish.
- Docker dungeons refuse limits: Docker has no routes to set, and rules added from outside would
  be gone after a restart.

### SELinux troubleshooting

1. Check `dungeon -d NAME status` for configuration drift and project mode.
   A read-only mount rejects writes. A copy takes in host changes only when
   `dungeon` or `--safe` reopens it, and only for files unchanged in the copy.
2. Check numeric owners, permissions and ACLs on the path and its parents
   (`ls -ln`, `getfacl`). Host supplementary groups may differ from the guest's.
3. Check `getenforce` and `ls -Z`. On Podman, confirm the requested options with
   `podman container inspect --format '{{.HostConfig.SecurityOpt}}' dungeon-NAME`.
   This shows configuration, not proof of enforcement.
4. If authorized, check the host audit log for a matching AVC denial at the
   time of failure. Missing audit access leaves the cause uncertain. Share
   only a redacted summary. Avoid changing enforcement, recursively changing
   permissions or relabeling a project to get past a denial.

**Decision ([#49](https://github.com/Dark-Roast-Cyber/dungeon/issues/49)).**
Keep private labels off for now. `:Z` changes labels on the host, even for a
read-only bind, and files moved in later may retain incompatible labels.
Revisit for Dungeon-owned storage only after verifying that labels survive
recreation without losing edits, relabeling user paths or silently falling
back on unsupported engines.

## Projects and configuration

Projects are canonicalized and must not be `/`, the host home or any of its ancestors,
Dungeon's configuration directory, or a directory of logins, keys or program data:
`~/.ssh`, `~/.gnupg`, `~/.aws`, `~/.docker`, `~/.kube`, `~/.cache`, the `gh`, `gcloud` and
`containers` directories in `~/.config`, OpenCode's data, keyrings, and any directory
containing one of these. `~/.claude` and `~/.codex` are refused as a whole. Paths with commas, quotes or control characters
are refused rather than escaped. Guest writes to live projects reach the host
immediately. `--read-only` mounts the live directory read-only.

### Git in live projects

Host Git runs commands named in a repository's configuration and hooks, for
example `core.fsmonitor` on every `git status`, which shell prompts and editors
run on their own. By default the guest can write a live project's `.git`
directory like any other file, so code running in the guest can plant a command
that host Git later runs as you, outside the container. The default assumes you
run agents on repositories you trust and want them to manage Git fully.

For repositories you don't trust, create the dungeon with `dungeon init
--git-guard`, or set `git_guard = true` in `config.toml` and run `dungeon reload`. Dungeon then mounts each live repository's
`.git/config`, `.git/config.worktree` (when present) and `.git/hooks` read-only
and makes `.git` a separate mount point, so the guest cannot change them or swap
`.git` for its own. A missing `.git/hooks` is created empty, as `git init` does.
A `.git` file (worktree or submodule checkout) is mounted read-only. Symlinks in
these places are refused, because a bind mount would follow them to their host
targets. A repository created after the guest (`git init` on either side)
changes the spec digest, so the next `up` asks for `reload`.

With the guard, everything that does not change repository configuration works
in the guest: commit, branch, switch, merge, rebase, cherry-pick, stash, tag, fetch, pull,
push, reset, `worktree add`, `gc`, and global settings (`git config --global`,
which live in the guest home). Commands that write `.git/config` fail with
"Resource busy" and run on the host instead: `git remote add`, a local
`git config`, `submodule add`, and recording an upstream (`git push -u` pushes,
then warns). Hook installers that write `.git/hooks` or set `core.hooksPath` fail too.

Guarding only the dangerous keys is not possible at the mount level. Git rewrites
the whole `.git/config` file on every change, and many keys run commands on the
host (`core.fsmonitor`, `core.hooksPath`, `core.sshCommand`, `core.pager`,
`core.editor`, `diff.external`, filter drivers, `credential.helper`,
`gpg.program`, `include.path`), so a writable file cannot be partly trusted.

The guard closes the direct path, not every way host tools can run project
content. Even with it, treat a live project as untrusted on the host:

- nested repositories the guest creates (`sub/.git`), and submodule
  repositories under `.git/modules`, are not guarded;
- an `include` in `.git/config` that points into the project reads a
  guest-writable file;
- editor tasks and workspace settings, `direnv`, package-manager scripts, Makefiles
  and test runners execute project files when you run them on the host.

### Safe copies

`--safe` applies the same path checks, then copies the source once
into `envs/NAME/copies/PROJECT` and mounts that copy read/write instead of the
source. The walk opens each directory without following symlinks and resolves
children through the open descriptor, so a path swapped for a symlink during the
copy is skipped, not followed. Symlinks, special files, names with control
characters and credential-like names are skipped. Other content, including `.git`
and any secrets under ordinary names, is copied; it is not a secret scanner. The
source is never mounted. Reopening a copy brings in host changes to files the
guest has not touched, under the same copy rules. Nothing reaches the source
unless the host user runs `dungeon apply` or accepts the offer shown when a
`--safe` session ends. It compares the copy with
hashes recorded at copy time, lists added, modified and deleted files, and
writes after a typed answer or `--yes`. It applies the copy rules again and also
skips `.git`, so hooks and repository configuration never come back. A path
the guest replaced with a symlink is not treated as a deletion. Each file is
written through a temporary file whose hash must match the reviewed one, and
host directories are opened without following symlinks. A file that changed
on the host since the copy is reported as a conflict and left alone. The
listing shows names and `dungeon diff` shows contents. Applied files can
contain anything the agent wrote, including build scripts that later run on
the host.

Commits made in a copy reach the host only as a new branch `dungeon/NAME`, after a typed answer.
Git in the guest packs them into one file, at most 1 GB. Dungeon checks that it is a Git bundle,
and the host's Git takes only the commit that was shown from it, so it never opens the guest's
repository, its hooks or its settings. An existing branch with other commits is not
overwritten. The copy rules do not apply to commits: a branch can hold symlinks and any file name.
Review it before you check it out or merge it, as you would a stranger's pull request.

The copy directory is guest-writable inside Dungeon's private directory; Dungeon only
mounts it and deletes it (`discard`, `destroy`) without
following guest-created symlinks.

Configuration lives under `${XDG_CONFIG_HOME:-~/.config}/dungeon/envs/NAME` with
mode 0700. Nothing is read from project checkouts. Dungeon only acts on
containers and volumes that carry its `dev.dungeon.env=NAME` label, and it refuses a
same-named resource it does not own. Configuration changes are detected via a
digest label and require an explicit `reload`, `share` or `unshare`. `dungeon` can also recreate
after describing what changed and receiving a typed answer or `--yes`. The description always
names the folders agents can edit, and the SSH port when it changes, and shows any other changed
container option as it is; `--verbose` shows the raw create arguments. If work is running in the guest, stopping it always needs the
whole word `yes`, typed on a terminal, or its own button in the optional desktop app, where the
default is to cancel. So does deleting a dungeon or a safe copy, unless `--yes`
is given. For everything else `y` is enough. The list of running work comes from guest processes and
OpenCode's own API, so a guest can misreport it. Dungeon records those arguments in the private environment
directory at creation. For a container created before that record existed
it says that the exact changes are unknown; `--verbose` then lists all new arguments.

`config.toml` in `${XDG_CONFIG_HOME:-~/.config}/dungeon` holds the limits of all dungeons. An agent
that could write it could loosen its own, so Dungeon refuses it when it is a symlink, and that
directory cannot be shared. Unknown or invalid settings stop every command except
`dungeon config edit`, and `dungeon config --json` and `dungeon doctor`, which report them, so a
misspelled limit is never silently missing. `dungeon config set` and `unset` only write this file. Changes reach an existing dungeon
only through a restart that shows them. `destroy` also removes the dungeon's own limits: a
new dungeon of that name has only the general ones.

The file may name the dungeon that commands without `-d` use in a
directory. Dungeon writes that entry only when the host user names a dungeon
and a path together. This includes `destroy`, which still needs `--yes`.

## Engine boundary

All engine calls go through one function, which clears the environment and keeps
only a fixed allowlist (`PATH`, `HOME`, `XDG_*`, locale and terminal variables).
`DOCKER_HOST`, `CONTAINER_HOST` and similar overrides are dropped, and Docker is invoked with
`--context default`, so remote engines are not used. Guest scripts are fixed strings
in the binary. Untrusted values are passed as arguments, never interpolated into
host shell commands. Configuration and engine output are never evaluated.

## SSH

- `sshd` runs as the unprivileged guest user with public-key authentication only.
  Password and keyboard-interactive auth, root login, agent, X11, stream-local
  and remote forwarding, tunnels and gateway ports are disabled. Local forwarding
  is limited to guest loopback (`PermitOpen localhost/127.0.0.1/[::1]`).
- The engine publishes the port on host `127.0.0.1` only. Other local users and
  processes on the host can reach that port but cannot authenticate without the key.
- Each environment has its own passphrase-less ed25519 client key (file mode 0600
  under Dungeon's private directory). Anyone who can read that file can enter the
  guest. `dungeon key --rotate` replaces the key and installs it immediately when the
  guest is running. `key --add [FILE.pub]` authorizes additional Ed25519 keys for
  the same account. Without a file it lists regular `~/.ssh/*.pub` Ed25519 keys
  (symlinks skipped, private keys never opened) and authorizes only a numbered
  choice. Only the normalized `ssh-ed25519 KEY` line is stored, without the comment.
  On a running guest Dungeon first checks the guest file through the engine. It
  appends the key with the system `ssh-copy-id -f -t .dungeon/authorized_keys -F`
  (Dungeon's pinned config, no agent) only when that check reports the key absent,
  the tool's help offers those options and the paths need no quoting. Any other
  result installs it through the engine. Every `up` rewrites the file from the
  generated and stored keys. The printed private key path is inferred from the
  `.pub` name and never opened. The printed test command uses only that identity
  and the pinned `known_hosts` (`-F /dev/null`, no agent). It is omitted when the
  path cannot be shown as a shell word. Rotation leaves those keys in place;
  `key --clear-extra` removes them. Revocation affects new connections, not existing sessions.
- The guest host key is created in the persistent home and read through the engine
  (not over the network), then pinned in a private `known_hosts` file with
  `StrictHostKeyChecking yes`. The guest user can replace its own host key. The next `up`
  re-pins whatever the guest publishes, so this protects against network spoofing,
  not against the guest itself.
- Dungeon's SSH commands use `ssh -F` with a private configuration
  (`IdentitiesOnly`, `IdentityAgent none`, `ForwardAgent no`). Of `~/.ssh`
  Dungeon itself edits only `authorized_keys`, as described below. Adding `Include ~/.config/dungeon/ssh_config` is the user's choice.
- `connect remote` and `connect local`, also offered once by `dungeon`, only print a
  command. The line `remote` prints fetches a script from this host over SSH and runs it on
  the other computer, which therefore trusts this host's account; `connect remote --script`
  shows that script. `local` adds one `Include` line to this user's `~/.ssh/config` when the
  user runs it. The user runs `remote` on the other computer, where it edits that user's
  `~/.ssh`, makes a key pair for this dungeon alone and sends the public key through the
  host's own SSH server to `key --add - --via-host`. It publishes no port and copies no
  private key. The guest host key is pinned; that computer's SSH checks the host's own key
  as usual.
- `key --via-host` also adds one line to this user's `~/.ssh/authorized_keys` (`src/access.rs`):
  `restrict,port-forwarding`, `permitopen` for the dungeon's loopback port, an unusable
  `permitlisten`, and a forced `echo`. So the key gives no shell, command, file copy, agent
  or other port on this host. It has no passphrase: whoever takes the file reaches the
  dungeon, with its logins and shared folders, until it is revoked. A computer that also has
  a normal login here keeps that. `key --remove`, `key --clear-extra` and `destroy` remove
  only lines written this way.
  This limits what a compromised computer can do here. It does not contain the dungeon: the
  guest only ever sees public keys, and an escape would have this user's rights anyway.
  On Windows, `dungeon.exe --allow-login NAME PORT` writes the same line for the account it
  runs as: in `.ssh\authorized_keys`, or for administrators in the file Windows' SSH server
  reads for them, which only they and the system can change. There only `connect remote
  --undo` removes it; `key` and `destroy` revoke the key in the dungeon.
- The script changes desktop apps only after a typed answer: one entry in Claude's
  `settings.json` (`src/claude.pl` refuses a file it cannot edit exactly), a VS Code
  extension and the clipboard (`src/apps.sh`). It does not touch the apps' private databases.
- For that line, a DNS name is used only if it is a plain host name that resolves back to
  the host's address, and a wrong answer still meets that SSH host key check.
- Over SSH, guest programs can write to the clipboard of the connecting computer
  if its terminal allows OSC 52. The guest's tmux configuration passes this on so
  copying works. Check pasted commands that an agent copied.

### Desktop app

The optional app has no rights of its own. It runs `dungeon` as you, never with `--yes`, and shows each
of its questions with the dungeon and computer it is about. Only the button that says what happens
agrees, and not in the first half second, so that a click meant for something else does not. Questions
and the reason of a failure carry a token made for that one command, so text from an agent or a build
cannot pass for either: it is shown as output. Text from dungeons is cleaned before it is shown, and
where it is too long to show, the app says so.

For another computer it runs your own `ssh` with your configuration and keys, without asking for a
password, and accepts no unknown host key, whatever your SSH configuration says. To accept one, you
connect in a terminal, where `ssh` shows it and asks. Whoever can use that login can do everything you can there,
as in a terminal. It stores only the names of the computers you add.

## Project paths

Projects are mounted at their host path, which shows the guest the host user name and
directory layout above them. Only the named directories are mounted. Paths that would
cover guest system files use `/workspace/NAME` instead.

The guest home is a separate volume mounted at the host home's path. Matching paths do
not mean shared content: only named directories are shared, and `status` says so. Before
the container is replaced, a short-lived container without network access creates the
mount points in the volume as the guest user.

**Shared settings directories** such as `~/.config/opencode` are an explicit choice that
weakens isolation. Host programs load plugins, commands and MCP servers from them, so a
guest that can write there can run code on the host. It can also read stored keys.
Dungeon warns about both when one is added. OpenCode's `service.json` is covered by a
private file with its own password, so the guest does not learn the host service's
password. There are two gaps: a host without that file has nothing to cover until the
next `reload`, and when the host rewrites it, the guest may see the host's file until then.

## Credentials and configuration imports

During browser login Dungeon infers a callback from a single loopback TCP
listener in the guest login process tree. For OpenCode it first excludes the
standalone API listener. This is a heuristic, not verification of an OAuth
endpoint. Guest code can cause a temporary listener on the same unprivileged
host loopback port. Other local processes can connect to it. No wildcard
addresses, privileged ports or SSH service port are eligible. Dungeon does
not parse the login terminal stream or log redirect URLs.

- Harness logins run the vendor's own CLI inside the guest. The resulting tokens live
  in the guest home volume, which persists across recreation and is deleted by `destroy`.
  Dungeon does not read, copy, refresh or synchronize them. `status` uses only the
  vendor CLIs' status exit codes.
- Git in the guest gets the user's Git name and email, unless `git_identity = false`. Commits by
  agents then look like the user's, and agents can send both anywhere. Nothing else from the host's
  Git settings is passed, and no signing key, so agents' commits are unsigned.
- Anything running in the guest, including the agent, can read the guest's
  credentials and everything in mounted projects.
- `dungeon import opencode` copies only allowlisted static entries after explicit
  approval. It skips symlinks, `node_modules`, hidden directories such as `.git`,
  `__pycache__`, `auth.json`, environment files, key/certificate files and
  database files. Hidden files under other names are still copied. JSON config files that may embed
  provider keys are copied only when named explicitly. The snapshot is not a secret
  scanner. Review the listing. It names every plugin, tool and other
  non-document file. Markdown, JSON, YAML and text files in other entries are
  counted per directory unless `--verbose` is given, and they can still carry
  instructions or secrets. Plugins and custom tool directories require
  explicit selection by name, even with `--yes`. They execute inside the guest.
  Those with a literal import of an unshared file under the host home are left out;
  this finds broken plugins, not malicious ones. Owner-executable files stay executable.
  Instructions, skills and mounted projects may still reference executable code.
  Interactive OpenCode launch can propose updating the snapshot when the static
  files change. That covers the default entries and those imported before, also plugins and tools,
  with the same review and typed answer. It never reads the host's `opencode.json` or installs packages.
  `status` makes the same comparison and changes nothing. There is no live mount of host
  configuration, authentication or sessions. A host process can replace a file between listing and approval.
- `dungeon import opencode` also reads the `plugins` list in the host's `opencode.json` and
  `opencode.jsonc`, without following links: to count npm packages for the default import's hint, and to
  install them when that command names `plugins`. At most 100 entries per file are accepted, and only
  registry package names with at most one version or tag, so no address, path, archive, alias
  or option reaches npm. A package that the list switches off by its name is not installed. Plugin files
  are copied even if switched off on the host, because only their code says which plugin they are;
  the review says so. Plain folder paths are named as left out; other entries only by their
  position, because an address can hold a password. Plugin options and everything
  else in these files are neither shown, recorded nor copied, unless you choose to copy the file.
  After approval, or with `--yes` and `plugins` named, the guest's own `opencode plugin add`
  downloads each package from npm and runs it in the guest, with the guest's logins, shared folders
  and network. Without a version that is the latest one. This starts a stopped guest and installs
  OpenCode if it is missing; the review says so. Packages the guest's own list names are skipped, and if
  that list cannot be read nothing is installed. Nothing is pinned, checked or attested,
  later host changes are not followed, and removing the import does not uninstall them.
- Snapshots are mounted read-only and the original source is never mounted. The guest
  can still shadow a read-only path by writing elsewhere in its writable home, so a read-only
  mount does not guarantee trusted execution.
- Claude Code and Codex configuration imports are not supported. Their native write
  paths have not been audited.

Containers use the `unless-stopped` restart policy. Starting them after a host
reboot also needs the user's `podman-restart.service` and lingering. `dungeon config boot`
enables whichever is missing, only after a typed answer. They apply to all of the
user's containers with a restart policy, not only Dungeon's.

## Windows

`dungeon.exe` runs the Linux program in a WSL distribution used only for Dungeon, so the
container settings above apply there unchanged. Additionally:

- The distribution cannot start Windows programs (`interop` is off). It does see the
  Windows drives with your rights, as any WSL distribution does. Containers see only the
  folders you share.
- WSL distributions run in one virtual machine. Another distribution's root user can
  reach this one, so they are not a boundary against each other.
- Your Windows home, `AppData` and login folders such as `.ssh` cannot be shared, in any
  letter case.
- `connect` copies Dungeon's own private key for each dungeon to `.ssh\dungeon` in your
  Windows home, because Windows' SSH refuses keys inside WSL. It opens only that dungeon.
- Setup adds a `Run` entry for your user, which starts `dungeon.exe --at-sign-in`. It
  downloads Ubuntu through `wsl.exe` and packages from Ubuntu. No administrator rights
  are used, except by you to install WSL itself.

## OpenCode's service

`dungeon` runs the guest's own OpenCode client on the guest's background service.
The service listens on guest loopback and its password stays in the guest.

## Remaining risks

- Container escape via kernel or engine bugs is out of scope for this boundary. Keep the
  host kernel updated; [`--no-nested-containers`](#nested-containers) closes a common way to them.
- Without `--git-guard`, guest code can plant commands in a live repository's
  `.git` that host Git runs as you ([Git in live projects](#git-in-live-projects)).
- By default the agent can send project data or guest credentials anywhere reachable,
  including your local network and cloud metadata addresses. Open outbound access is the
  deliberate default; [network limits](#network-limits) narrow it by address, not by site or content.
- `update --check` asks `api.github.com` for Dungeon's releases and `registry.npmjs.org` for the agents'
  newest versions, with this computer's `curl` over HTTPS. Like any request these show your address; they
  name no dungeon, folder or installed version. Answers that are not plain version numbers are dropped.
- `update`, `update agent` and imported npm plugins install the latest packages from the npm registry, and
  `update` and `update system` pull the latest `debian:trixie-slim` and packages. Nothing is pinned or attested.
- Docker rootless, Docker userns-remap, remote engines and macOS hosts are not supported. Windows support is new and was validated on one computer.
- Live validation is limited to the combination recorded in [validation](docs/validation.md).
