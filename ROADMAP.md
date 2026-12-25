# Roadmap

Dungeon provides persistent Podman/Docker development guests for coding agents. It
should stay small: one Rust binary, one engine boundary, and guest state that
survives recreation. Agents and external harnesses own orchestration.

## Current: 0.4.0 Linux engineering preview

[v0.4.0](https://github.com/Dark-Roast-Cyber/dungeon/releases/tag/v0.4.0) is a
GitHub prerelease with release archives; npm is not published. It provides engine
auto-selection and override, a persistent guest home, live, read-only and copied
projects, reviewed OpenCode static snapshots, loopback key-only SSH, `connect`,
VS Code Remote SSH setup, port tunnels, OpenCode attach, harness and system updates,
and status with login guidance. See [validation](docs/validation.md) for what has
been exercised live.

[Guest previews](README.md#preview-a-guest-service) use a foreground command.
On `main`, `dungeon tunnel --help` includes a worked example and guidance
for host port conflicts ([#61](https://github.com/Dark-Roast-Cyber/dungeon/issues/61)).

## Next

1. **Docker CE live validation.** CI now creates a Docker CE guest and checks its
   settings, the Git guard and a preview ([live check](docs/validation.md#live-project-git-guard-and-process-limit-unreleased)).
   Still to run: `recreate`, `down`/`up` persistence and read-only and copied
   projects on Docker CE; extending `scripts/live-check.sh` covers both engines.
2. **Real login persistence.** Complete a vendor login for each harness, then
   `recreate` and `update system`, and confirm the guest stays authenticated.
   Check browser callback forwarding with real providers, cancellation and
   occupied ports. Confirm temporary forwards close. Never log callback URLs.
3. **Native remote clients ([#30](https://github.com/Dark-Roast-Cyber/dungeon/issues/30)).**
   [OpenCode terminal attachment and history](docs/validation.md#opencode-terminal-client-after-recreation)
   passed. Validate a model-driven edit and test, OpenCode Desktop, and VS Code
   Remote SSH installation and automatic forwarding under the existing loopback limits.
   Check other clients only through vendor-supported protocols.
4. **Private SELinux labeling ([#49](https://github.com/Dark-Roast-Cyber/dungeon/issues/49), deferred).**
   The controls guide and SELinux troubleshooting are in [SECURITY.md](SECURITY.md#container-settings).
   Revisit private labels for Dungeon-owned storage only after verifying
   persistence and engine support without changing host project labels.
5. **Egress modes ([#31](https://github.com/Dark-Roast-Cyber/dungeon/issues/31), deferred).**
   Open outbound stays the explicit default. `offline` waits until it fits
   key-only loopback SSH and the setup, login and update lifecycle; `restricted`
   waits for an enforceable engine contract without a proxy or policy language.
   Both follow the [fail-closed option rules](docs/architecture.md#container-options).
6. **Claude Code / Codex static imports.** Only after a per-harness audit of
   native write paths and a review against the [security boundary](SECURITY.md).

New options follow [#19](https://github.com/Dark-Roast-Cyber/dungeon/issues/19):
closed, typed fields in the existing configuration, shown before they apply and
never granted by project content.

## Experimental

An experimental feature is off by default and labeled "Experimental" in `--help`,
`status` and the docs. While it is off, the guest image, engine arguments and behavior are
the same as without it. It may change or be removed in any release. There is no
separate labs switch: each feature has its own option.

It becomes a normal feature once it has been used with real agents on rootless Podman and
Docker, the results are in [validation](docs/validation.md), and its options are settled.
Otherwise it is removed, and existing configurations keep loading.

- **[Background sessions](README.md#setup-and-troubleshooting)**
  (`init --background`, `recreate --background`, `session`).
  Still to check: a signed-in agent finishing a task unattended, logout from a
  headless host with rootless Podman, and Shift+Enter in common terminals.

## Open questions

- **Shared logins across dungeons.** Only through a harness's supported
  credential-only path, separate from sessions and mutable state, after testing
  refresh, concurrent use and revocation. Never share a native database or the
  host home. A shared login gives every participating guest that account's access.
- **Machine-readable interface.** The OpenShell-era JSON interface was removed.
  Decide whether external harnesses such as Switchboard need one.
- **OpenCode preference seeding.** `cli.json` seeding was dropped; preferences
  are guest-owned from first use. Reintroduce only with native save evidence.

## Not planned

Daemons, backend traits, remote engines, credential synchronization, host-home
sharing, engine sockets in the guest, agent orchestration. Telltale and Sandcastle
integration remain separate projects.

## Later

Alternative containment backends (OpenShell, a Docker VM, KVM) may return once
Dungeon can support its features through them nearly invisibly to users. Until
then, rootless Podman or Docker guests are the only backend.
