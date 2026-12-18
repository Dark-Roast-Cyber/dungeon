# Distribution

The Rust `dungeon` binary is the only implementation. Every distribution path runs
that binary and must not reimplement configuration, lifecycle or SSH behavior.

## Availability

- **Source:** `scripts/install-local.sh` builds with `cargo build --release --locked`
  and installs `dungeon` into `~/.local/bin`. It refuses to replace a different
  binary without `--replace`. It records the trusted checkout path next to the
  binary in `dungeon.source`. `dungeon update` rebuilds from that checkout using
  the locked dependencies and replaces the installed CLI after a successful build.
  Fetch and review source changes there first. Keep that checkout outside any
  writable guest mounts. The current project is never used to locate an updater.
  An older source install needs one `./scripts/install-local.sh --replace` to
  record the path. Archive and npm installs use their own distribution channel.
- **Release archives:** CI builds native archives for Linux, macOS and Windows.
  Only Linux hosts can run guests; the other builds only show that the code compiles.
- **npm:** `npm/launcher` selects a platform package and executes its binary.
  Platform packages are private templates staged by `npm/stage-packages.mjs`.
  Do not publish under the `@agent-archaeology` scope until scope ownership,
  provenance and publishing credentials are validated.

The previous OpenShell-based 0.3.0 and the Python v0.0.1 release are separate
historical releases. This redesign has not been tagged or published.

## Uninstall

There is no `uninstall` command. For each environment:

```sh
dungeon -e NAME destroy      # container, home volume (logins, sessions), private config
```

Then remove the binary and its `dungeon.source` receipt. Optionally remove the image
(`podman image rm localhost/dungeon-guest:...`) and the
`${XDG_CONFIG_HOME:-~/.config}/dungeon` directory. Project directories are never touched.
Old OpenShell-era guests (`openshell-*`, `dungeon-*` without a `dev.dungeon.env`
label) and the `dungeon-local` gateway must be removed with the engine, OpenShell, or the
previous release's `uninstall`.
