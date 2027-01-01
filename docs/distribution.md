# Distribution

The Rust `dungeon` binary is the only implementation. Every distribution path runs
that binary and must not reimplement configuration, lifecycle or SSH behavior.

## Availability

- **Release archives:** [v0.4.4](https://github.com/Dark-Roast-Cyber/dungeon/releases/tag/v0.4.4)
  is published as a GitHub prerelease. The release workflow builds Linux x64,
  macOS (arm64, x64) and Windows x64 archives and a separate `SHA256SUMS`. Each
  Unix tar holds `dungeon`, `README.md` and `LICENSE`. The Windows zip also
  holds `dungeon-linux`, which `dungeon.exe` runs in WSL; 0.4.0 predates that and does
  not work on Windows. Since 0.4.2 the Linux program is static and runs on any distribution.
  macOS is experimental: its program is only built and asked for its version, and a release goes
  out without it when GitHub has no Mac free or the build fails.
- **Install script:** `scripts/install.sh` installs or upgrades the Linux archive in
  `~/.local/bin`. It checks the archive against `SHA256SUMS`, which catches a bad download but not
  a compromised release, and runs the program once before replacing the old one. It changes
  nothing else, apart from the [desktop app](#desktop-app) if you have it, and leaves source
  installs alone. `dungeon update self` runs the copy of this script inside the program. Releases since 0.4.2 also carry a copy.
  To switch from source to releases, remove `~/.local/bin/dungeon.source` first.
- **Where a file was built:** releases since 0.4.3 are signed by the release workflow. With the
  GitHub CLI, `gh attestation verify FILE -R Dark-Roast-Cyber/dungeon` checks that a downloaded
  archive or `install.sh` came from it. The install script does not check this itself.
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

## Desktop app

An optional window for your dungeons. It only runs `dungeon`, which never needs it. Releases since
the app was added have these files. One that GitHub could not build is missing, and the release
notes say so:

| System | File | To install |
| --- | --- | --- |
| Linux x64, glibc 2.35 or newer (Ubuntu 22.04, Debian 12) | `dungeon-gui-VERSION-linux-x64.tar.gz` | the install script with `--gui` |
| Windows x64 | `dungeon-gui-VERSION-win32-x64.zip` | unpack it next to `dungeon.exe` |
| macOS 13 or newer, experimental | `dungeon-gui-VERSION-darwin-arm64.zip` or `-darwin-x64.zip` | move `Dungeon.app` to Applications |

The Windows and macOS files have no publisher's signature, so those systems warn before the first
start. Check where a file came from with `gh attestation verify`, as above.

On Linux, `--gui` adds `~/.local/bin/dungeon-gui`, a menu entry and an icon in
`${XDG_DATA_HOME:-~/.local/share}`, and `dungeon-gui.install`, which records where they are. From
then on, the install script and `dungeon update self` update the app too, also while it is open;
open it again to use the new version. If a release has no app, only `dungeon` is updated.
`--remove-gui` removes those four files:

```sh
curl -fsSL https://raw.githubusercontent.com/Dark-Roast-Cyber/dungeon/main/scripts/install.sh | sh -s -- --remove-gui
```

`scripts/install-local.sh --gui` does the same from a checkout, and later source updates rebuild
the app. `scripts/package-gui.sh` makes the release files.

On Windows and macOS, `dungeon update self` changes nothing and says what to download.

## Uninstall

There is no `uninstall` command. For each dungeon:

```sh
dungeon -d NAME destroy      # container, home volume (logins, sessions), private config
```

Then remove the desktop app, if you have it, with `--remove-gui` as above. Remove the binary and, for a source install, its `dungeon.source` receipt.
Optionally remove the image (`podman image rm localhost/dungeon-guest:...`) and the
`${XDG_CONFIG_HOME:-~/.config}/dungeon` directory. Project directories are never touched.
Old OpenShell-era guests (`openshell-*`, `dungeon-*` without a `dev.dungeon.env`
label) and the `dungeon-local` gateway must be removed with the engine, OpenShell, or the
previous release's `uninstall`.
