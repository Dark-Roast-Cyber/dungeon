# Plan: direct-container redesign

Branch `redesign/containers`, started from `5c68719`. The OpenShell-era plan and
evidence remain in git history at that revision.

## Goal

Replace OpenShell with a direct Podman/Docker flow and remove most of the code,
while keeping:

- one Rust CLI, one engine command boundary, and npm as a launcher only;
- a persistent guest home (log in once per guest);
- explicit live projects and a reviewed read-only static config snapshot;
- loopback key-only SSH, VS Code Remote SSH, tunnels and OpenCode attach;
- easy lifecycle, harness and system updates, and status with guidance.

## Implemented on the redesign branch

- New `src/{cli,env,engine,ssh,import}.rs` and `image/` recipe. Old OpenShell
  modules, tests, image recipe and docs have been deleted.
- Docs, CI and package metadata are aligned.
- Unit and synthetic-engine CLI tests pass, and a live rootless Podman smoke test passed
  (see [validation](docs/validation.md)).

## Open

- Authentication: use the persistent guest home as the default identity. A
  second named dungeon gives a separate login, session history and SSH identity.
  Verify automatic SSH callbacks with real providers, cancellation, occupied
  ports and cleanup. Never log callback URLs.
- Before sharing a login across dungeons, verify the harness has a supported
  credential-only path, separate from sessions and mutable state. Test refresh,
  concurrent use and revocation. Do not share a native database or host home.
  A shared profile would give every participating guest that account's access.

- Docker CE live run; real vendor login across `recreate`; VS Code GUI check.
- Decide the version number for the first redesign release (currently still 0.3.0).
- Decide whether removing the machine JSON interface affects external harnesses
  such as Switchboard. It was removed as out of scope for this redesign.
- `cli.json` preference seeding was dropped. OpenCode preferences are guest-owned
  from first use. Reintroduce seeding only with native save evidence.
