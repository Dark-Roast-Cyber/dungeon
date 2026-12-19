# Roadmap

Dungeon provides persistent Podman/Docker development guests for coding agents. It
should stay small: one Rust binary, one engine boundary, and guest state that
survives recreation. Agents and external harnesses own orchestration.

## Current (unreleased redesign)

Existing capability: engine auto-selection and override, persistent guest home,
live, read-only and copied projects, reviewed OpenCode static snapshots, loopback key-only SSH,
VS Code Remote SSH, port tunnels, OpenCode attach, harness and system updates,
status with login guidance. See [validation](docs/validation.md) for what has
been exercised live.

## Next

1. **Docker CE live validation.** Run the same lifecycle on standard Docker CE
   (rootful, host UID mapping); only Podman has been exercised live.
2. **Real login persistence.** Complete a vendor login for each harness, then
   `recreate` and `update system`, and confirm the guest stays authenticated.
3. **VS Code Remote SSH GUI check.** Confirm the server install and forwarding
   work with `AllowTcpForwarding local` and `PermitOpen` loopback limits.
4. **Egress control (open question).** Whether to offer an opt-in restricted
   network (for example `--network none` plus an explicit proxy) without a
   policy language.
5. **Claude Code / Codex static imports.** Only after a per-harness audit of
   native write paths, per the guest harness configuration policy.

## Not planned

Daemons, backend traits, remote engines, credential synchronization, host-home
sharing, engine sockets in the guest, agent orchestration. Telltale and Sandcastle
integration remain separate projects.

## Later

Alternative containment backends (OpenShell, a Docker VM, KVM) may return once
Dungeon can support its features through them nearly invisibly to users. Until
then, rootless Podman or Docker guests are the only backend.
