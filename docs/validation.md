# Validation

What has actually been exercised for the direct-container redesign. Unit and
synthetic-engine tests check arguments and state handling. They do not establish
live container, platform or containment behavior. OpenShell-era evidence is in git
history at `5c68719` and does not apply to this implementation.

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
- private `ssh -F` usage and tunnels.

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
