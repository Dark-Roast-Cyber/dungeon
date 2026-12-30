# Roadmap

Dungeon provides persistent Podman/Docker development guests for coding agents. It
should stay small: one Rust binary, one engine boundary, and guest state that
survives recreation. Agents and external harnesses own orchestration.

## Current: 0.4.0 Linux engineering preview

[v0.4.0](https://github.com/Dark-Roast-Cyber/dungeon/releases/tag/v0.4.0) is a
GitHub prerelease with release archives; npm is not published. It provides engine
auto-selection and override, a persistent guest home, live, read-only and copied
projects, reviewed OpenCode static snapshots, loopback key-only SSH, `connect`,
VS Code Remote SSH setup, port tunnels, harness and system updates,
and status with login guidance. See [validation](docs/validation.md) for what has
been exercised live.

[Guest previews](docs/guide.md#preview-a-web-app) use a foreground command.
On `main`, `dungeon tunnel --help` includes a worked example and guidance
for host port conflicts ([#61](https://github.com/Dark-Roast-Cyber/dungeon/issues/61)).

## Next

1. **Docker on a real host.** The lifecycle passed with Docker 29.1 inside a disposable
   Ubuntu system, and CI checks a Docker CE dungeon's settings, Git guard and preview on
   every change (`scripts/live-check.sh`). A host with Docker as its daily engine has not
   been tried.
2. **Real login persistence.** Complete a vendor login for each harness, then
   `reload` and `update`, and confirm the guest stays authenticated.
   Check browser callback forwarding with real providers, cancellation and
   occupied ports. Confirm temporary forwards close. Never log callback URLs.
3. **Native remote clients ([#30](https://github.com/Dark-Roast-Cyber/dungeon/issues/30)).**
   A [model-driven edit and test](docs/validation.md#results) passed in a terminal. Validate OpenCode Desktop, and VS Code
   Remote SSH installation and automatic forwarding under the existing loopback limits.
   Check other clients only through vendor-supported protocols.
4. **Private SELinux labeling ([#49](https://github.com/Dark-Roast-Cyber/dungeon/issues/49), deferred).**
   The controls guide and SELinux troubleshooting are in [SECURITY.md](SECURITY.md#container-settings).
   Revisit private labels for Dungeon-owned storage only after verifying
   persistence and engine support without changing host project labels.
5. **Network limits ([#31](https://github.com/Dark-Roast-Cyber/dungeon/issues/31)).**
   `dungeon network` limits addresses with Podman; open outbound stays the default. Open:
   Docker, and a check on Windows. Limits by site
   name would need a proxy and are not planned.
6. **Claude Code / Codex static imports.** Only after a per-harness audit of
   native write paths and a review against the [security boundary](SECURITY.md).

New options follow [#19](https://github.com/Dark-Roast-Cyber/dungeon/issues/19):
closed, typed fields in the existing configuration, shown before they apply and
never granted by project content.

7. **Windows, daily use.** Check signing in after a restart, OpenCode Desktop and an
   agent's sign-in, and run the `Windows live` workflow.

## Experimental

- **Delegated tasks.** `dungeon task` runs an agent's command in a throwaway container and lets it
  follow up ([guide](docs/guide.md#let-agents-run-commands-in-a-container-of-their-own)). Off unless
  `config.toml` allows it. Open: a real agent using it, SELinux hosts, a signed-in agent inside a
  task, network limits by address, and whether tasks stay at all.

## Open questions

- **Shared logins across dungeons.** Only through a harness's supported
  credential-only path, separate from sessions and mutable state, after testing
  refresh, concurrent use and revocation. Never share a native database or the
  host home. A shared login gives every participating guest that account's access.
- **Machine-readable interface.** The OpenShell-era JSON interface was removed.
  `dungeon list --json` now shows what exists and its state. Decide whether external
  harnesses such as Switchboard need more.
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
