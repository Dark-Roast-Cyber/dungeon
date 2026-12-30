# Distribution

The Rust `dungeon` binary is the only implementation. Every distribution path runs
that binary and must not reimplement configuration, lifecycle or SSH behavior.

## Availability

- **Release archives:** [v0.4.1](https://github.com/Dark-Roast-Cyber/dungeon/releases/tag/v0.4.1)
  is published as a GitHub prerelease. The release workflow builds Linux x64,
  macOS (arm64, x64) and Windows x64 archives and a separate `SHA256SUMS`. Each
  Unix tar holds `dungeon`, `README.md` and `LICENSE`. The Windows zip also
  holds `dungeon-linux`, which `dungeon.exe` runs in WSL; 0.4.0 predates that and does
  not work on Windows. Follow the [install instructions](../README.md#install) to verify
  the checksum and avoid reusing a source install's `dungeon.source` receipt.
  Without that receipt, `dungeon update self` refuses to rebuild the CLI.
  Upgrade by installing a newer archive.
- **Source:** `scripts/install-local.sh` builds with `cargo build --release --locked`
  and installs `dungeon` into `~/.local/bin`. It refuses to replace a different
  binary without `--replace`. It records the trusted checkout path next to the
  binary in `dungeon.source`. `dungeon update self` rebuilds from that checkout using
  the locked dependencies and replaces the installed CLI after a successful build.
  Fetch and review source changes there first. Keep that checkout outside any
  writable guest mounts. The current project is never used to locate an updater.
  An older source install needs one `./scripts/install-local.sh --replace` to
  record the path.
- **npm:** not published. `npm/launcher` selects a platform package and executes
  its binary. Platform packages are private templates staged by
  `npm/stage-packages.mjs`. Do not publish under the `@agent-archaeology` scope
  until scope ownership, provenance and publishing credentials are validated.

The previous OpenShell-based 0.3.0 and the Python v0.0.1 release are separate
historical releases.

## Uninstall

There is no `uninstall` command. For each dungeon:

```sh
dungeon -d NAME destroy      # container, home volume (logins, sessions), private config
```

Then remove the binary and, for a source install, its `dungeon.source` receipt.
Optionally remove the image (`podman image rm localhost/dungeon-guest:...`) and the
`${XDG_CONFIG_HOME:-~/.config}/dungeon` directory. Project directories are never touched.
Old OpenShell-era guests (`openshell-*`, `dungeon-*` without a `dev.dungeon.env`
label) and the `dungeon-local` gateway must be removed with the engine, OpenShell, or the
previous release's `uninstall`.
