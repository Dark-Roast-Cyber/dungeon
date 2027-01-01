#!/bin/sh
set -eu
umask 077

usage() {
    cat <<'EOF'
Usage: scripts/install-local.sh [--gui] [--bin-dir ABSOLUTE_PATH] [--replace] [--dry-run]

Build this checkout's Rust binary with the locked dependency graph and install
it as dungeon in a user-owned bin directory (default: ~/.local/bin). Identical
installs are a no-op. A different existing binary requires --replace.

--gui also builds the optional desktop app in gui/ and installs it as dungeon-gui,
with an entry in your application menu. Later runs rebuild it without --gui.
scripts/install.sh --remove-gui removes it from ~/.local/bin.

This does not install prerequisites, set PATH, or touch engine images or guests.
EOF
}

fail() { printf '%s\n' "install-local: $*" >&2; exit 1; }

replace=false
dry_run=false
gui=false
bin_dir=${HOME:?HOME is required}/.local/bin
while [ "$#" -gt 0 ]; do
    case "$1" in
        --replace) replace=true ;;
        --dry-run) dry_run=true ;;
        --gui) gui=true ;;
        --bin-dir)
            [ "$#" -ge 2 ] || fail '--bin-dir requires an absolute path'
            bin_dir=$2
            shift ;;
        --help|-h) usage; exit 0 ;;
        *) fail "unknown option: $1" ;;
    esac
    shift
done

case "$bin_dir" in /*) ;; *) fail '--bin-dir must be absolute' ;; esac
[ "$(id -u)" != 0 ] || fail 'run as your normal user, not root'
root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd -P)
[ -f "$root/Cargo.toml" ] || fail 'run the helper from a Dungeon source checkout'
[ ! -L "$bin_dir" ] || fail 'bin directory must not be a symlink'
[ ! -e "$bin_dir" ] || [ -d "$bin_dir" ] || fail 'bin path is not a directory'

# As in install.sh: how the app got here, "release" or "source", and which folder has its menu
# entry and icon.
id=io.darkroastcyber.dungeon
app=$bin_dir/dungeon-gui
from=
data=
if [ -f "$app.install" ]; then
    [ ! -e "$app" ] || from=$(sed -n 1p -- "$app.install")
    data=$(sed -n 2p -- "$app.install")
fi
[ "$from" != source ] || gui=true
case "$data" in /*) ;; *) data=${XDG_DATA_HOME:-} ;; esac
case "$data" in /*) ;; *) data=$HOME/.local/share ;; esac
entry=$data/applications/$id.desktop
icon=$data/icons/hicolor/scalable/apps/$id.svg
if [ "$gui" = true ]; then
    [ -f "$root/gui/Cargo.toml" ] || fail 'this checkout has no desktop app in gui/'
fi

if [ "$dry_run" = true ]; then
    printf 'Would build %s with cargo build --release --locked and install in %s\n' "$root" "$bin_dir"
    [ "$gui" = false ] || printf 'Would do the same with %s/gui, and add a menu entry and icon in %s\n' "$root" "$data"
    printf '%s\n' 'No build, installation, or container changes made.'
    exit 0
fi

if [ ! -d "$bin_dir" ]; then
    mkdir -p -- "$bin_dir"
fi
bin_dir=$(CDPATH='' cd -- "$bin_dir" && pwd -P)
case "$bin_dir/" in "$root/"*) fail 'keep the installed binary outside the Dungeon checkout' ;; esac
[ "$(stat -c %u -- "$bin_dir")" = "$(id -u)" ] || fail 'bin directory must be owned by the current user'
destination=$bin_dir/dungeon
app=$bin_dir/dungeon-gui
text=$(mktemp "$bin_dir/.dungeon.XXXXXXXX")
temporary=
trap 'rm -f -- "$text" ${temporary:+"$temporary"}' EXIT
trap 'exit 1' HUP INT TERM

check_target() {
    [ ! -L "$1" ] || fail "refusing a symlink at $1"
    [ -e "$1" ] || return 0
    [ -f "$1" ] || fail "$1 is not a regular file"
    [ "$(stat -c %u -- "$1")" = "$(id -u)" ] || fail "$1 belongs to another user"
}

# approve BUILT TARGET: a different program is replaced only with --replace.
approve() {
    check_target "$2"
    if [ -e "$2" ] && [ "$replace" != true ] && ! cmp -s -- "$1" "$2"; then
        fail "different binary at $2; inspect it and rerun with --replace to approve replacement"
    fi
}

# put MODE FILE TARGET replaces TARGET in one step, which also works while it runs.
put() {
    mkdir -p -- "${3%/*}"
    temporary=$(mktemp "${3%/*}/.dungeon.XXXXXXXX")
    cp -- "$2" "$temporary"
    chmod "$1" -- "$temporary"
    mv -fT -- "$temporary" "$3"
    temporary=
}

# place BUILT TARGET
place() {
    if [ -e "$2" ] && cmp -s -- "$1" "$2"; then
        printf 'Already installed: %s\n' "$2"
        return
    fi
    approve "$1" "$2"
    put 755 "$1" "$2"
    printf 'Installed %s\n' "$2"
}

# build FOLDER NAME: cargo runs there, so that the folder's own Rust version applies.
build() {
    (cd -- "$1" && cargo build --release --locked)
    built=$1/target/release/$2
    [ -f "$built" ] && [ ! -L "$built" ] || fail "release build did not produce a regular $2"
    case "$("$built" --version)" in "$2 "[0-9]*) ;; *) fail "$2 failed its version check" ;; esac
}

check_target "$destination"
if [ "$gui" = true ]; then
    for file in "$app" "$app.install" "$entry" "$icon"; do check_target "$file"; done
fi

# Both before anything is replaced, so that they stay a matching pair.
build "$root" dungeon
approve "$root/target/release/dungeon" "$destination"
if [ "$gui" = true ]; then
    build "$root/gui" dungeon-gui
    approve "$root/gui/target/release/dungeon-gui" "$app"
fi

place "$root/target/release/dungeon" "$destination"
printf '%s' "$root" > "$text"
put 600 "$text" "$destination.source"

if [ "$gui" = true ]; then
    printf 'source\n%s\n' "$data" > "$text"
    put 644 "$text" "$app.install"
    place "$root/gui/target/release/dungeon-gui" "$app"
    put 644 "$root/gui/assets/icon.svg" "$icon"
    # The menu may not know this folder. These characters mean something else in an entry.
    case "$app" in
        *[\"\`\$\\%]*) cat -- "$root/gui/assets/$id.desktop" ;;
        *)
            sed '/^Exec=/d' -- "$root/gui/assets/$id.desktop"
            printf 'Exec="%s"\n' "$app" ;;
    esac > "$text"
    put 644 "$text" "$entry"
    # Menus read a new icon only when this folder is newer than their list of icons.
    touch -- "$data/icons/hicolor"
    printf 'Open Dungeon from your application menu, or run dungeon-gui.\n'
elif [ "$from" = release ]; then
    printf '%s\n' 'Your desktop app is from a release, so it was left as it was. Add --gui --replace to build it from here.'
fi
case ":$PATH:" in
    *":$bin_dir:"*) ;;
    *) printf 'Add %s to PATH, then run dungeon.\n' "$bin_dir" ;;
esac
# Read-only: a new build may come with a new guest image or settings.
"$destination" status --outdated 2>/dev/null || true
