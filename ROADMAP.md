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

1. **Docker CE live validation.** Run the same lifecycle on standard Docker CE
   (rootful, host UID mapping); only Podman has been exercised live.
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

7. **Windows on a real computer.** Run the `Windows live` workflow, then check a dungeon
   that stays online for days, sign-in after a restart, OpenCode Desktop, and the speed of
   a repository on `C:`. After that: connecting from another computer, PowerShell
   completion and live OpenCode settings.
8. **Restart with Podman before 5.8.** Its `podman-restart.service` starts only `always`
   containers, so dungeons there stay stopped after a reboot although `config boot`
   reports success. The Windows setup works around it; Linux hosts need a check.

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
