# Validation

What has actually been exercised for the direct-container redesign. Unit and
synthetic-engine tests check arguments and state handling. They do not establish
live container, platform or containment behavior. OpenShell-era evidence is in git
history at `5c68719` and does not apply to this implementation.

## [0.4.0 engineering preview](https://github.com/Dark-Roast-Cyber/dungeon/releases/tag/v0.4.0)

The [release workflow](https://github.com/Dark-Roast-Cyber/dungeon/actions/runs/50560704667)
passed quality checks at `4e95dca`, built and version-checked Linux x64,
macOS arm64 and x64, and Windows x64 binaries, then published four archives
and `SHA256SUMS`. Guest lifecycle testing here covers Linux only.

On Fedora 45 x86-64 with rootless Podman 6.2.1, the Linux archive matched
`SHA256SUMS` and GitHub's asset digest. Installed into a temporary prefix,
`dungeon --version` reported 0.4.0. With an isolated configuration and two
synthetic projects:

- `up` published SSH on 127.0.0.1. SSH connected as `dungeon`.
- Podman reported `RW=false` for the read-only project and `RW=true` for
  the private copy. An edit to the copy left its source unchanged.
- The edit and a guest home marker survived `recreate` and `down` / `up`.
  After `destroy`, the container, home volume and environment directory were gone.

At that release, Docker CE, vendor login persistence and desktop clients were unverified.
The archive bundles the tagged README. Its source install command names a
retired branch; use the [current instructions](https://github.com/Dark-Roast-Cyber/dungeon#install).

### OpenCode terminal client after recreation

On 2026-12-20 UTC, the 0.4.0 Linux archive ran against rootless Podman 6.2.1.
The guest and host both ran OpenCode 2.6.5. The private host client was
preinstalled at `client/bin/opencode` with a wrapper to isolate its home and
XDG directories. This exercised version reuse, skipping installation and
refresh by Dungeon. The only project was a synthetic live mount.
The local guest image ID began with `e17420341643`; SELinux was enforcing.
Podman reported `no-new-privileges` and `label=disable` in `SecurityOpt`.

- `dungeon attach` opened the real TUI in `/workspace/project`. In shell mode,
  a user-entered command verified the fixture and wrote a marker visible on
  the host. The first client exited with `/exit`.
- After `recreate`, the guest still reported 2.6.5. A new attachment opened
  the prior session via `/sessions`, showing the original command and output.
  Two Ctrl-C presses exited the client.
- Both exits returned zero. The guest server PID file and `opencode` process
  were absent after each exit. After `destroy`, the environment directory,
  container and volume were absent.

This covers the terminal connection and session history only. No model
request, provider login or desktop client was exercised. The model-driven
edit/test and client-specific checks in [#30](https://github.com/Dark-Roast-Cyber/dungeon/issues/30)
remain open.

### Guest preview and SELinux observations

On the same host, the published CLI forwarded a disposable web app from
guest `127.0.0.1:3000` to host `127.0.0.1:13000`. An HTTP request returned
the expected marker. A second forward to that host port failed with status
255 and the original still worked. After Ctrl-C the connection was refused.
The engine published only SSH. In a fresh guest, PID 1's SELinux type was
`container_runtime_t` while the host reported `Enforcing`. This observation
is specific to this host and policy.

## Automated checks

CI runs `cargo fmt --check`, locked warnings-denied Clippy, `cargo test --locked`,
the npm launcher/staging/release-metadata Node tests, `npm pack`, native release
builds for four targets, and npm tarball assembly.

`tests/cli.rs` runs the real binary against a synthetic `podman`/`docker`,
`ssh-keygen` and `ssh` on `PATH`. It covers:

- auto engine selection (Podman, then Docker) and a refused unusable explicit override;
- no leaking of `DOCKER_HOST`/`CONTAINER_HOST` to the engine;
- create arguments: loopback-only publish, home volume, only explicit project binds,
  keep-id, cap-drop, no sockets or host home;
- host-key pinning;
- drift refused until `recreate`, and `recreate` keeping the volume;
- refusal of host home, its ancestors, `~/.ssh` and foreign same-named containers;
- read-only OpenCode snapshot without credentials (unit tests also refuse a symlink
  swapped in between review and copy);
- project modes in a named environment: a `--readonly` bind gets `,readonly`; a
  `--copy` mounts the private copy, skips symlinks, FIFOs, unsafe names and
  credential names (unit test), keeps guest edits across `recreate` after the source
  is deleted, never touches the source, and is deleted only with `--delete-copy`;
  `list`, `project list` and `status` show the mode;
- update harness/system, status guidance, destroy;
- private `ssh -F` usage and tunnels;
- quiet installs that replay output only on failure, `--verbose` streaming and
  untouched pass-through arguments (`ssh -vvv`, `run claude --verbose`);
- a failed build that reports its step and replays the output once, without
  escape codes or carriage returns when stderr is not a terminal;
- Codex `--auth browser`, and an import review that lists every nested file;
- `key --add`: refusal of RSA keys and of the chooser without a terminal,
  persistence while stopped, a synthetic `ssh-copy-id` given only the normalized
  key in a removed temporary file with the pinned config and Dungeon target, no
  duplicate copy, engine fallback for an `ssh-copy-id` without `-t`/`-F` or a
  failed presence check, unchanged stdout for an explicit file, an isolated test
  command, and revocation.

Unit tests cover build-step parsing, size formatting, control-character
replacement in displayed names, sign-in menu answers and the OAuth forward's
SSH options.

## Redesign checkpoint (2026-12-17, uncommitted working tree on `redesign/containers`)

Local results on Fedora 44, kernel 7.3.4:

- `cargo fmt --check` and `cargo clippy --locked --all-targets -- -D warnings` passed.
- `cargo test --locked`: 22 tests passed (13 unit, 7 CLI, 2 install helper).
- Node 22.23.4 (not the CI's Node 24): 11/11 launcher, staging and release tests passed.
  These ran with a scratch npm cache and an empty user config, because the sandbox
  blocks `~/.npm` and `~/.npmrc`. The first run failed only on that sandbox denial.
- `node scripts/check-release.mjs` and `sh -n` on the shell scripts passed.

### Live rootless Podman smoke test (passed)

Rootless Podman 5.8.11 with SELinux enabled. The release binary used a scratch
`XDG_CONFIG_HOME`, environment `smoke1`, port 42777 and synthetic project directories under `/tmp`:

- `init` recorded Podman. `up` built `localhost/dungeon-guest:0.3.0-u1000-g1000`
  from `debian:trixie-slim`, created the volume and container, installed the key
  and pinned the host key.
- `podman port` and `ss` showed only `127.0.0.1:42777`. Key SSH worked; password-only
  auth gave `Permission denied (publickey)`. A remote forward (`-R`) and a
  non-loopback `-W example.com:80` were refused.
- The guest ran as UID 1000 with `PATH` including `~/.local/bin`. Files created in the
  project from SSH and `exec` were owned by host UID 1000.
- **Defect found and fixed:** the entrypoint's `umask 077` leaked into SSH sessions
  (new project files were 0600). The umask is now scoped to key setup; after the fix
  the session umask was 0022 and files were 0644.
- `project add` followed by `up` refused with "run `dungeon recreate`". `update system`
  rebuilt with `--pull --no-cache` and recreated. The home marker file survived,
  `known_hosts` was byte-identical (stable host key), and both projects were mounted.
- `update harness opencode` installed OpenCode v2.6.3 into `~/.local`. It survived a
  later `recreate`, and `status` reported it.
- `attach`, with a synthetic host `opencode` stand-in (no TUI available): through the SSH
  tunnel, `/api/info` returned 200 with the generated password and 401 without it.
  The guest server PID file was gone afterward, and the server was not running.
- `key --rotate` installed the new key on the running guest, and SSH with it succeeded.
- `init --engine docker` succeeded, but `docker` here is the podman-docker shim, so this
  is **not** Docker CE evidence.

Not yet exercised live: `--readonly` and `--copy` project mounts, Docker CE, a real vendor login across recreation, the VS Code
Remote SSH GUI, a real OpenCode TUI attach,
and non-Fedora hosts.

### Named projects and SSH keys (2026-12-17)

The combined tree passed formatting, warnings-denied Clippy, 26 Rust tests
and 11 Node tests. On rootless Podman 5.8.11 a disposable named guest wrote
through a live mount, failed to write a read-only mount, and changed a private
copy without altering its source. The edit survived moving the source away
and recreating the container. An additional Ed25519 key worked before and
after recreation. Clearing additional keys refused that key while the generated
key still worked. `destroy --yes` removed this named guest.

### Launch shortcuts (2026-12-17)

Formatting, warnings-denied Clippy, all 34 Rust tests and 11 Node tests passed.
The installer test uses synthetic Cargo and verifies that `update` follows the
recorded checkout and preserves the binary on build failure.

With rootless Podman and synthetic guest CLIs, a named launch reused a project
after `down` and refused an unapproved mount. A pseudo-terminal exercised the
harness prompt, live mount approval, bare relaunch, and read-only `AGENTS.md`
snapshot. Follow picked up an approved same-size edit, copy retained the old
bytes, renew replaced them and none removed the mount. This tested the guest
CLI fallback with host OpenCode excluded from PATH, not a vendor UI or OAuth.

### Extension defaults (2026-12-17)

36 Rust and 11 Node tests passed, along with formatting and Clippy. A disposable
Podman guest with synthetic OpenCode files and a stand-in CLI showed the warning
during interactive setup. `AGENTS.md` was visible, `plugins/host.js` and
`tools/host.js` were absent, and an unchanged snapshot did not repeat the warning.
This does not diagnose a specific plugin failure.

### First-launch authentication

37 Rust and 11 Node tests passed. Synthetic CLI tests cover skipped setup,
independent harness choices and failed login. A disposable Podman guest with a
stand-in CLI confirmed the interactive prompt, skip and reuse across recreation.
This did not exercise provider credentials or a real OAuth flow.

### Login forwarding

39 Rust tests and 11 Node tests passed, plus formatting and Clippy. On
rootless Podman, synthetic browser logins for all three harnesses accepted
host HTTP callbacks over real SSH on dynamically allocated IPv4 ports.
An IPv6 loopback case also passed. Ports closed after the login commands
exited. With the real OpenCode 2.6.3 login command waiting for input, its
standalone API listener was present and Dungeon opened no forward. No vendor
authorization was completed. Busy-port and interruption behavior still need
live checks.

### Terminal output (2026-12-18)

46 unit and CLI tests, 3 install-helper tests and 11 Node tests passed. The host
has no rustfmt or Clippy, so `cargo fmt --check` and warnings-denied Clippy ran
in a `rust:1.98.1` container with the checkout mounted read-only.

On Fedora 45 with rootless Podman 6.2.1, a disposable named guest was driven
under a pseudo-terminal. A `podman` wrapper retagged the build so the existing
guest image was never replaced:

- `init` printed the banner and creation facts.
- `up` and `update system` built through the quiet runner. The live line
  advanced through `step 1/14` to `14/14` on real Podman output (cached and
  `--no-cache`, 34 s) and ended in one completion line.
- `update harness codex` showed a spinner and one result line on a terminal,
  plain text with no escape codes when piped, and npm's output with `--verbose`.
- `import opencode` listed all 53 files of a real configuration under their
  directory headings, and declining changed nothing.
- `destroy --yes` removed the guest.

Against a running guest, a host connection through the callback forward to a
port with no listener printed `channel 2: open failed: connect failed:
Connection refused`. With `LogLevel=ERROR` it printed nothing, and a busy host
port still reported `Address already in use`.

Not exercised live: a failing real build, BuildKit or Docker step output, the
restyled sign-in menu with a real vendor login, tunnel failure messages while
a vendor CLI holds the terminal, and `podman pull` of a custom image.

### SSH key helper (2026-12-19)

30 unit, 20 CLI and 3 install-helper tests passed. Under a pseudo-terminal with
synthetic keys and a stub engine (no guest), `key --add` listed only regular
Ed25519 `.pub` files with real `ssh-keygen` fingerprints. It skipped RSA keys
and a symlink to a private key, and replaced a control character in a name.
Enter cancelled without changes, invalid answers asked again, and a number
stored the key without its comment. The chooser prints the selected key's
details only, not Dungeon's own key path and fingerprint; an explicit
`--add FILE.pub` keeps those two stdout lines for scripts.

Live checks used a disposable rootless Podman guest, a pseudo-terminal,
two synthetic keys and the system `ssh-copy-id`:

- the printed SSH command logged in with the selected key and pinned host
  key, bypassing host SSH configuration and the agent;
- adding it again left the guest file at two lines;
- after `recreate` the selected key still logged in;
- after `key --clear-extra` the selected key was refused and the generated
  key still worked;
- with `ssh-copy-id` removed from `PATH`, the engine fallback installed a
  second key, which logged in and was revoked by `--clear-extra`.

No OpenCode, VS Code or other GUI client was tested.

### Connect menu (2026-12-19)

30 unit, 21 CLI and 3 install-helper tests passed. The synthetic CLI test
covers:

- refusal without a terminal and without a destination, with no lifecycle change;
- an unknown named dungeon refused;
- `connect info` starting an initialized guest with only its configured mount
  and no login, then printing Dungeon's key, port, pin, `Include` line and
  `ssh -F` fallback;
- `connect ssh` restarting a stopped guest and running the private `ssh -F`;
- `connect vscode` reusing `code`;
- `connect key FILE.pub` storing the key;
- `-d work connect opencode` printing manual details and `-d work` hints.

Under a pseudo-terminal with a stub engine, Enter cancelled the menu,
invalid answers asked again, and choice 6 opened the key picker, which also
cancelled without changing stored keys.

On a disposable rootless Podman dungeon, cancelling left the container
absent. Choosing OpenCode Desktop started it and printed the SSH details.
`connect info` showed the alias and config, `connect ssh id -un` returned
`dungeon`, and the menu authorized a synthetic key. After a stop,
`connect vscode` restarted the guest and passed the alias to a stand-in
`code` launcher that connected over real SSH. The guest was destroyed.
No GUI client or real OpenCode terminal UI was exercised in this run.

### Connect UX pass (2026-12-19)

31 unit, 21 CLI and 3 install-helper tests passed. Unit tests cover:

- number and case-insensitive name answers;
- menu order with a preferred client;
- `defaults.json` `connect` project precedence;
- name and serialization agreement.

The CLI test covers:

- a missing dungeon refused by a bare non-terminal `connect` and by a named
  destination, creating nothing;
- short generated-key details;
- the `connect ssh` test hint;
- VS Code guidance without `code` on `PATH`, which launches nothing.

Under a pseudo-terminal with a copy of the synthetic engine and a scratch
`HOME`, `-d fresh connect` on a missing dungeon behaved as follows:

- choosing `key` and then cancelling the picker, choosing `attach`, and
  answering `y` instead of `yes` each created nothing;
- `zzz` showed invalid-choice feedback;
- `INFO` matched case-insensitively;
- `yes` created the dungeon from defaults, built and started it with only
  the home volume, pinned the host key and printed the details;
- a `defaults.json` `connect` of `opencode` listed it first as preferred.

On rootless Podman, declining creation left no environment. After an invalid
answer, `OpenCode` followed by `yes` created a guest with no shared projects
or imported settings. `connect ssh id -un` and OpenSSH using the shared
`ssh_config` both returned `dungeon`. The scratch home had no `~/.ssh`.
The project preference took precedence over the user preference. With
`code` absent, the CLI printed setup instructions. No GUI was tested,
including VS Code's **Remote.SSH: Config File** setting.

During first-run key selection, replacing a synthetic public key file at
the creation prompt left the selected key unchanged. Creation saved the key
without starting a container. After `up`, only the original of the two keys
could log in. Adding the second key to the running guest enabled it, and
`key --clear-extra` revoked both while Dungeon's generated key still worked.

### Connect menu groups (2026-12-19)

The menu now lists terminal sessions (`ssh`, `attach`) under "Open a session
now" and client setup (`opencode`, `vscode`, `info`, `key`) under "Set up an
SSH client". A preferred client appears alone under "Preferred". `tui`
selects `attach`. `connect --help` uses the same order with "Session:" and
"Setup:" labels.

Unit and CLI tests cover:

- answer matching, including `TUI` in any case;
- session-first order;
- the help order and the updated non-terminal hint.

Under a pseudo-terminal with the synthetic engine:

- an invalid answer asked again;
- `TUI` reached the missing-dungeon `attach` refusal and created nothing;
- `"connect": "vscode"` showed VS Code alone under "Preferred";
- Enter cancelled.

### OpenCode Desktop paste line (2026-12-19)

`connect opencode` now writes exactly `ssh -F <quoted env ssh_config> dungeon-NAME`
and a newline to stdout. Hints go to stderr. The CLI test checks that stdout
byte for byte. A unit test checks quoting and that a path with a control
character is refused, in which case nothing goes to stdout and the exit is 1.
This follows a user report: `ssh -p 42022 dungeon@127.0.0.1` with the host
agent and config failed with "Too many authentication failures". The paste line
uses Dungeon's private config: `IdentitiesOnly`, `IdentityAgent none` and the
pinned `known_hosts`. The installed release binary emitted just the expected
command on stdout. OpenSSH connected as `dungeon` using that configuration.
OpenCode's upstream Desktop SSH parser accepts `-F` and passes it to OpenSSH
(`packages/desktop/plugins/ssh/command.js`, dev branch). The installed GUI's
add-server flow was not tested.

### Setup friction pass (2026-12-20)

31 unit, 21 CLI and 3 install-helper tests and 11 Node tests passed, with
formatting and warnings-denied Clippy. The synthetic CLI tests cover the
SSH-session sign-in text, the `[::1]` tunnel target, the import follow-up
lines without a terminal, and the note naming another dungeon that mounts
the current directory. A unit test covers skipped hidden and cache directories.

On Fedora with rootless Podman and an existing guest, a Node HTTP server
listened only on guest `[::1]:18555`. `tunnel 18555 --local-port 28555`
reported the `[::1]` target and a host request returned the marker. A port
with no listener kept the `127.0.0.1` target. A real 85-file configuration
review listed `.github`, `.opencode` and `.ruff_cache` as skipped, and
declining changed nothing.

Not exercised live: the interactive recreate prompt after `import`, the
SSH-session sign-in text with a real provider, and a wildcard IPv6 listener.

### Drift review, directory dungeons and remote Desktop setup (2026-12-21)

31 unit, 21 CLI and 3 install-helper tests and 11 Node tests passed, with
formatting and warnings-denied Clippy. The synthetic CLI tests cover the
`created.json` record, `import --add`, the collapsed and `--verbose` review,
the recorded directory dungeon with `-d` and `DUNGEON_ENV` precedence, and
the `connect opencode --remote` block on stdout.

On Fedora with rootless Podman and an isolated configuration directory, a
disposable dungeon was started and a read-only project added. Under a
pseudo-terminal, `dungeon` showed the one added mount argument and, after
`no`, stopped with the existing `recreate` error. With `created.json`
removed it listed the complete new arguments. `connect opencode --remote`
with a synthetic `SSH_CONNECTION` printed the block and the pinned key line.
The dungeon was destroyed.

Not exercised: accepting the drift prompt, an SSH connection through the
printed `ProxyJump` block, and OpenCode Desktop accepting the alias.

In an existing guest with imported plugins, OpenCode 2.6.6 logged "failed to
load plugin" for one plugin that imports an absolute host path. The other
imported plugins logged no load failure. Their behavior was not checked.

### Copy write-back and doctor (2026-12-21)

32 unit, 22 CLI and 3 install-helper tests and 11 Node tests passed, with
formatting and warnings-denied Clippy. One CLI run failed once in the
unrelated engine auto-selection test and passed on three reruns.

A unit test covers write-back with synthetic files: modified, added and
deleted files applied; a host-changed file reported as a conflict; `.git`,
a credential-like name and symlinks skipped; a directory replaced by a
symlink not treated as deletions; content swapped after review refused; and
the baseline advancing. The CLI tests cover `diff`, approval, `apply --yes`,
a conflict exit status, baseline removal with the copy, and the safe-mode
flow: `--safe PATH`, reopening from the directory with a host change brought
in, `status` counts and `discard`. The interactive offer after a session was
not exercised.

`doctor` ran against two existing rootless Podman guests. It reported one
plugin load failure in each and configuration drift in one, and made no
engine lifecycle call in the synthetic test. Write-back was not exercised
against a guest that had modified a mounted copy.

Safe mode then ran against a disposable rootless Podman guest: a guest
process modified, added and deleted files and planted a symlink in a mounted
copy; `diff` listed the three changes and skipped the symlink, `apply --yes`
wrote them, reopening brought a host edit into the copy, and `discard`
removed it. The typed-`yes` prompts were not exercised.

### Reload, running sessions and restart policy (2026-12-22)

33 unit, 24 CLI and 3 install-helper tests and 11 Node tests passed, with
formatting and warnings-denied Clippy.

On Fedora with rootless Podman 5.8.11 and OpenCode 2.6.7, under a
pseudo-terminal with a disposable dungeon: `dungeon -y PATH` created it and
opened OpenCode without a prompt. After that terminal closed, `reload --quick -y`
listed the leftover client and asked; `no` changed nothing and `yes` replaced the
container in 2.3 seconds with the service running again. With only the idle
service running it did not ask. A full `reload` took 46 seconds, including a
33-second image build before the old guest stopped. `update` replaced the
service process. Accepting and declining a settings change both worked.
Podman's `should-start-on-boot` filter listed the running guest and not the
stopped one.

Not exercised: an actual host reboot, accepting the start-at-boot offer, an agent
working in OpenCode during `reload`, and OpenCode Desktop reconnecting.

### Connecting Desktop from another computer (2026-12-22)

36 unit, 24 CLI and 3 install-helper tests passed, with formatting and
warnings-denied Clippy. A unit test runs the printed command against a fake
`ssh`: address fallback, a refused key changing nothing, and a second run
replacing the port without repeating the `Include`. CLI tests cover the DNS name
order and rejection of names that resolve elsewhere or are not host names.

On Fedora with rootless Podman, `dungeon` under a pseudo-terminal offered the
connection and then opened OpenCode. The printed command was pasted into an
interactive Bash in a separate container acting as the other computer, with a
temporary `sshd` on the host. It authorized the key through the DNS name, logged
in to the guest through `ProxyJump`, and kept the existing SSH config. A second
run with an unresolvable name used the IP address. Everything was removed.

Not exercised: a separate physical computer, the host's own `sshd`, macOS, Git
Bash on Windows, a passphrase-protected or newly created key, and OpenCode
Desktop itself accepting the server name.

### Connecting every agent, and tmux sessions (2026-12-22)

36 unit, 24 CLI and 3 install-helper tests passed, with formatting and
warnings-denied Clippy.

On Fedora with rootless Podman and tmux 3.5a in the guest, the `connect remote`
command was pasted into a container acting as the other computer, through a
temporary `sshd`. It listed the three installed agents. With an unknown terminal
type (`xterm-ghostty`), `dungeon-session` opened Claude Code and Codex to their
sign-in screens in the project folder. After the connection was killed, each process
kept running, and the same command returned to it. `reload` listed both sessions and
refused without a terminal. In tmux with the shipped configuration, a mouse
selection and a program's own OSC 52 sequence both reached the outer terminal as OSC 52,
including non-ASCII text, and a bracketed paste arrived.

Not exercised: Claude Desktop, ChatGPT Desktop, OpenCode Desktop or VS Code using the
name; a graphical terminal placing the text on a real clipboard; signed-in agents;
running the `connect local` command, which would edit `~/.ssh`.

### Reworded messages (2026-12-23)

41 unit, 36 CLI and 3 install-helper tests passed, with formatting and warnings-denied
Clippy. On Fedora with rootless Podman, sharing, a declined share, a read-only share
applied with `reload`, the settings import review, sharing a settings folder, `status`,
`doctor` and `destroy` were read on a pseudo-terminal with a disposable dungeon.

Not exercised live: the reworded safe mode, sign-in and `update` messages.

### Default dungeon, completion and review fixes (2026-12-23)

41 unit, 36 CLI and 3 install-helper tests passed, with formatting and warnings-denied
Clippy.

On Fedora with rootless Podman and OpenCode 2.6.7, a disposable dungeon was driven through
a pseudo-terminal: agent menu, sharing the current folder, image build, skipped sign-in and
OpenCode opening in the shared folder at its host path. `dungeon update` then rebuilt the
image and updated the agent on that running dungeon in under a minute, and OpenCode's
service was running again afterwards. Zsh completed commands, dungeon names and options.

The adversarial review's fixes and the split of `src/cli.rs` came after that run and are
covered by the synthetic-engine tests only.

Not exercised: Bash and fish completion in a real shell, `update` with work running,
linked dotfiles on a live engine, Docker, and desktop apps.

### Simpler commands, status and first run (2026-12-23)

41 unit, 31 CLI and 3 install-helper tests and 11 Node tests passed, with
formatting and warnings-denied Clippy.

On Fedora with rootless Podman and OpenCode 2.6.7, using a temporary host home and a
pseudo-terminal, a first run chose an agent, shared the current folder, built, installed
and opened OpenCode. `share --read-only` restarted the dungeon, blocked writes and
brought OpenCode's service back. With a process running, `share -y` without a terminal saved
the change without restarting, `reload` stopped nothing after `no`, and applied it after
`yes`. `unshare` removed the folder from the guest. `--safe` opened a private copy.

Not exercised: `update` against a live guest, `config boot` enabling anything on a real host,
Docker, and desktop apps.

### Guest home at the host path, and shared settings (2026-12-22)

40 unit, 28 CLI and 3 install-helper tests and 11 Node tests passed, with
formatting and warnings-denied Clippy.

On Fedora with rootless Podman and OpenCode 2.6.7, using a temporary host home, a
dungeon with one session was created by the previous build and moved with
`reload --quick`. OpenCode's own folder list for `~` then included the project, which it
had left out before; the session, guest files and Git worked. A synthetic
`~/.config/opencode` was shared: edits appeared on both sides, the private service file
was mounted over the shared one, and OpenCode's service ran. Removing both
projects brought back the guest's own settings and removed the empty mount point. A
full `reload` ran with image cleanup, and images used by other containers stayed.

Not exercised: a real settings directory, whether the private service file survives a host
rewrite, `opencode service set` in the guest, Docker, custom images, homes outside
`/home`, and desktop apps.

### Host paths in the guest, and plugin imports (2026-12-22)

39 unit, 25 CLI and 3 install-helper tests and 11 Node tests passed, with
formatting and warnings-denied Clippy.

On Fedora with rootless Podman and OpenCode 2.6, a disposable dungeon was created
with the previous build, with a Git worktree that failed in the guest and one
OpenCode session. After a full `reload` with the new build, `git status` worked in the
worktree, `~/PROJECT` and `/workspace/PROJECT` led to the project, and the
session was listed under its old `/workspace` folder but not under the new path. Links
survived a second reload. A real host selection of five plugins was imported: the one
importing a host-only file was left out, the other four logged no load failure,
and a skill script kept its executable bit.

Not exercised: Docker, homes outside `/home`, safe copies at the host path in a live
guest, and desktop apps using the new paths.

### Windows through WSL (2026-12-23)

46 unit, 39 CLI, 3 Windows-command and 3 install-helper tests and 11 Node tests passed,
with formatting and warnings-denied Clippy for Linux and `x86_64-pc-windows-gnu`.

On Windows 11 Pro (10.0.26300, x64) without WSL at first, over SSH:

- Without WSL, `dungeon` named the command to install it. That command only repeated
  "not installed" over SSH, so WSL 3.0.5 was installed from Microsoft's signed package.
  Before the required restart, setup stopped and asked for it.
- The first `share` took 68 seconds including setup, and the first `up` 63 seconds. An
  update of `dungeon.exe` refreshed the Linux program without a new setup.
- Files, the executable bit and Git worked in a folder on `C:`, in both directions. Writing
  2,000 small files took 4.7 seconds there and 0.5 in the dungeon's home.
- `AppData`, `.ssh` and `C:\` were refused, in other letter cases too.
- After `connect local`, Windows' own `ssh dungeon-default` logged in.
- With every SSH login closed and nobody signed in to Windows, the dungeon was still
  reachable after ten minutes. After `wsl --terminate`, the sign-in command alone brought
  it back in 2 seconds.
- Exit codes, quotes, empty arguments, Ctrl-C and terminal size came through. OpenCode was
  installed, opened, ran a shell command in the shared folder and exited.

This found that `keep-awake` ended with the SSH session that started it, and that it kept
scripts waiting that read Dungeon's output. Both are fixed and were checked again.

Before that, `dungeon.exe` ran under Wine with a fake `wsl.exe`, and `setup.sh` in an Ubuntu
26.04 container with systemd. This found that Ubuntu's Podman lacks `catatonit` by default
and does not restart `unless-stopped` containers; `setup.sh` handles both.

Not exercised: signing in to Windows after a restart, days of use, sleep, OpenCode
Desktop, VS Code, an agent's sign-in, other WSL distributions next to it, the WSL
install command in a desktop terminal, and the `Windows live` workflow.

The `connect remote` command was run on 2026-12-26 on a terminal in an Ubuntu 26.04
container with a real SSH server that accepts passwords, on ports 22 and 2200: declining and
accepting the key login, running again without a password, and a key with a passphrase.
This found that repeated checks made the server refuse the computer for a while, so the
command now checks once.

It was then run over the network on macOS 27.2 and in Git Bash on Windows 11, against a new
dungeon behind a temporary SSH login on its host. Accepting worked on both, and declining
was tried in Git Bash. Afterwards the system's own `ssh` (`ssh.exe` on Windows) reached the
dungeon without asking for anything. No desktop app was opened.

The dungeon on that Windows computer was still running after two days and 20 hours.

### Every command, Docker and older Podman (2026-12-27)

51 unit, 41 CLI, 4 Windows-command, 3 install-helper and 11 Node tests passed, with formatting
and warnings-denied Clippy for Linux and Windows. A test that rarely failed was traced to
fake programs being run while Linux still counted them as open for writing; 480 runs under
load then passed.

On Fedora 44 with rootless Podman 5.8.11, on a real terminal with separate settings and
disposable folders:

- First run, choosing an agent, sharing, signing in and cancelling it for each agent.
- An OpenCode model wrote, ran and tested a script in a shared folder, and changed a safe
  copy. `diff`, `apply` and `discard` handled added, changed, deleted and conflicting files,
  and a credentials file stayed out of the copy.
- Read-only folders, `reload` with work running, `stop`, `update`, keys, `tunnel`, `import` with a
  broken plugin, `attach` and its cleanup, several dungeons, and `destroy`.
- Claude Code in `dungeon-session` survived losing its SSH connection.
- Completion in Bash, and in fish on Ubuntu 26.04.

**Docker 29.1.3** (rootful, `docker.io` in a disposable Ubuntu 26.04 system): image build,
file ownership, read-only and safe copies, SSH, installing OpenCode, key rotation, `reload`
and `destroy` passed. A running dungeon came back after the Docker service restarted.

**Podman 4.9.3** (Ubuntu 24.04 system): its restart service ignored a container with
Dungeon's label and policy. After `config boot` it came back when the system restarted, and
one without the label did not. The guest image could not be built in that nested system.

**Windows 11** (the computer used on 2026-12-23): Tab completion in PowerShell 5.1 answered in about 0.3
seconds. Another computer reached the dungeon through `connect remote` and Windows' SSH
server, with only its own key after `--allow-login`. The computer's DNS name came first. The
OpenCode settings of the Windows home, shared read-only, were the ones the dungeon used.

Not exercised: a completed vendor login, desktop apps, VS Code, `connect remote` typing a
Windows password, a Windows account that is no administrator, PowerShell 7, and restarting a
physical computer.
