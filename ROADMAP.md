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

## Next

1. **Docker CE live validation.** Run the same lifecycle on standard Docker CE
   (rootful, host UID mapping); only Podman has been exercised live.
2. **Real login persistence.** Complete a vendor login for each harness, then
   `recreate` and `update system`, and confirm the guest stays authenticated.
   Check browser callback forwarding with real providers, cancellation and
   occupied ports. Confirm temporary forwards close. Never log callback URLs.
3. **Native remote clients ([#30](https://github.com/Dark-Roast-Cyber/dungeon/issues/30)).**
   Validate one client at a time (VS Code Remote SSH GUI, OpenCode Desktop, real
   OpenCode TUI attach, others only with a vendor-supported protocol). Record
   missing prerequisites as unverified. Check VS Code server installation and
   forwarding under the existing loopback limits.
4. **Guest service access ([#57](https://github.com/Dark-Roast-Cyber/dungeon/issues/57)).**
   Choose how users reach a service the agent runs in the guest, beyond a
   foreground `dungeon tunnel PORT`. Host loopback only, user-approved ports,
   no daemon.
5. **Security controls guide ([#49](https://github.com/Dark-Roast-Cyber/dungeon/issues/49)).**
   Explain what rootless engines, dropped capabilities, `no-new-privileges`,
   loopback SSH and `label=disable` do and don't protect, with SELinux
   troubleshooting. Decide whether to offer an opt-in private-label mode.
6. **Egress control ([#31](https://github.com/Dark-Roast-Cyber/dungeon/issues/31), open question).**
   Whether to offer opt-in `offline` or `restricted` networking without a
   policy language. A requested mode never falls back to wider access, and
   `status` shows the effective mode.
7. **Claude Code / Codex static imports.** Only after a per-harness audit of
   native write paths and a review against the [security boundary](SECURITY.md).

New options follow [#19](https://github.com/Dark-Roast-Cyber/dungeon/issues/19):
closed, typed fields in the existing configuration, shown before they apply and
never granted by project content.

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
