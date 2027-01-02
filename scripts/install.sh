#!/bin/sh
# Install or upgrade Dungeon on Linux from its newest release:
#   curl -fsSL https://raw.githubusercontent.com/Dark-Roast-Cyber/dungeon/main/scripts/install.sh | sh
# With the optional desktop app, or to remove that again:
#   curl -fsSL https://raw.githubusercontent.com/Dark-Roast-Cyber/dungeon/main/scripts/install.sh | sh -s -- --gui
#   curl -fsSL https://raw.githubusercontent.com/Dark-Roast-Cyber/dungeon/main/scripts/install.sh | sh -s -- --remove-gui
# DUNGEON_VERSION=0.5.0 picks a release. It writes only ~/.local/bin/dungeon, and for the app
# ~/.local/bin/dungeon-gui, dungeon-gui.install next to it, a menu entry and an icon.
# `dungeon update self` runs the copy of this script inside the installed program.
set -eu

# paint FD STYLE TEXT, in color when FD is a terminal. The same styles as src/ui.rs in Dungeon.
paint() {
    if [ -t "$1" ] && [ -z "${NO_COLOR+set}" ] && [ "${TERM:-}" != dumb ]; then
        printf '\033[%sm%s\033[0m' "$2" "$3"
    else
        printf '%s' "$3"
    fi
}
warn() { paint 1 33 'warning:'; }
command_line() { printf '  '; paint 1 36 "$1"; printf '\n'; }

fail() {
    { paint 2 '1;31' 'dungeon install:'; printf ' %s\n' "$*"; } >&2
    exit 1
}

fetch() { curl -fsSL --retry 2 --proto '=https' --tlsv1.2 "$@"; }

# The optional desktop app. dungeon-gui.install says how it got here, "release" or "source" (by
# install-local.sh), and on a second line which folder has its menu entry and icon.
find_app() {
    app=$bin/dungeon-gui
    receipt=$app.install
    from=
    data=
    if [ -f "$receipt" ]; then
        # Without the app, someone removed it by hand.
        [ ! -e "$app" ] || from=$(sed -n 1p "$receipt")
        data=$(sed -n 2p "$receipt")
    fi
    case "$data" in /*) ;; *) data=${XDG_DATA_HOME:-} ;; esac
    case "$data" in /*) ;; *) data=$HOME/.local/share ;; esac
    entry=$data/applications/$id.desktop
    icon=$data/icons/hicolor/scalable/apps/$id.svg
}

remove_app() {
    if [ ! -f "$receipt" ]; then
        [ ! -e "$app" ] || fail "$app was not installed by this script, so it was left alone"
        printf 'The desktop app is not installed here.\n'
        return
    fi
    for file in "$entry" "$icon" "$app" "$receipt"; do
        # A link is not what was installed.
        [ -L "$file" ] || rm -f "$file"
    done
    paint 1 32 '[ok]'
    printf ' Removed the desktop app. `dungeon` and your dungeons are as they were.\n'
}

regular() {
    if [ -L "$1" ] || { [ -e "$1" ] && [ ! -f "$1" ]; }; then
        fail "$1 is not a regular file, so it was left alone"
    fi
}

writable() {
    mkdir -p "$1" 2>/dev/null && part=$(mktemp "$1/.dungeon-install.XXXXXXXX" 2>/dev/null) ||
        fail "the desktop app needs to write to $1, and cannot. Nothing was changed"
    rm -f "$part"
    part=
}

# put MODE FILE TARGET replaces TARGET in one step, which also works while it runs.
put() {
    mkdir -p "${3%/*}"
    part=$(mktemp "${3%/*}/.dungeon-install.XXXXXXXX")
    cp "$2" "$part"
    chmod "$1" "$part"
    mv -f "$part" "$3"
    part=
}

install_app() {
    printf 'release\n%s\n' "$data" >"$tmp/receipt"
    # The menu may not know ~/.local/bin. These characters mean something else in an entry.
    case "$app" in
        *[\"\`\$\\%]*) ;;
        *)
            sed '/^Exec=/d' "$tmp/$id.desktop" >"$tmp/entry"
            printf 'Exec="%s"\n' "$app" >>"$tmp/entry"
            mv -f "$tmp/entry" "$tmp/$id.desktop"
            ;;
    esac
    put 0644 "$tmp/receipt" "$receipt"
    put 0644 "$tmp/$id.svg" "$icon"
    put 0755 "$tmp/dungeon-gui" "$app"
    put 0644 "$tmp/$id.desktop" "$entry"
    # Menus read a new icon only when this folder is newer than their list of icons.
    touch "$data/icons/hicolor"
    paint 1 32 '[ok]'
    printf ' Installed %s in %s\n' "$("$app" --version)" "$app"
}

download() {
    fetch -o "$tmp/$1" "$docs/releases/download/v$version/$1" || fail "could not download $1"
}

# Is FILE in the release's list of checksums?
listed() {
    awk -v f="$1" '$2 == f' "$tmp/SHA256SUMS" >"$tmp/sum"
    [ -s "$tmp/sum" ]
}

# After `listed`.
verify() { (cd "$tmp" && sha256sum -c sum >/dev/null 2>&1) || fail 'the download is damaged: its checksum is wrong. Try again'; }

# What `dungeon` needs to run dungeons, and the app to open a window. Only reported: installing it
# is up to you.
missing() {
    command -v podman >/dev/null || command -v docker >/dev/null || printf ' podman'
    if ! command -v ssh >/dev/null || ! command -v ssh-keygen >/dev/null; then
        if command -v dnf >/dev/null; then printf ' openssh-clients'; else printf ' openssh-client'; fi
    fi
    [ "$with_app" = true ] || return 0
    libraries=$(PATH="$PATH:/usr/sbin:/sbin" ldconfig -p 2>/dev/null) || return 0
    for library in libxkbcommon libwayland-client; do
        case "$libraries" in
            *"$library.so.0 (libc6,x86-64"*) ;;
            *) if command -v apt-get >/dev/null; then printf ' %s0' "$library"; else printf ' %s' "$library"; fi ;;
        esac
    done
}

main() {
    docs=https://github.com/Dark-Roast-Cyber/dungeon
    id=io.darkroastcyber.dungeon
    gui=false remove=false
    for option; do
        case "$option" in
            --gui) gui=true ;;
            --remove-gui) remove=true ;;
            *) fail "unknown option $option. Use --gui to also install the desktop app, or --remove-gui to remove it" ;;
        esac
    done
    [ "$(uname -s)" = Linux ] || fail "this installs on Linux only. For Windows, see $docs/blob/main/docs/guide.md#windows"
    [ "$(id -u)" != 0 ] || fail 'run this as your normal user, without sudo'
    bin=${HOME:?HOME is not set}/.local/bin
    find_app
    if [ "$remove" = true ]; then
        [ "$gui" = false ] || fail 'use either --gui or --remove-gui'
        remove_app
        return
    fi
    case "$(uname -m)" in
        x86_64 | amd64) ;;
        *) fail "there is no release for $(uname -m) yet. Build it from source: $docs#install" ;;
    esac
    for tool in curl tar sha256sum; do
        command -v "$tool" >/dev/null || fail "$tool is needed. Install it and try again"
    done

    if [ -e "$bin/dungeon.source" ] || [ -L "$bin/dungeon.source" ]; then
        fail "$bin/dungeon was built from source. Update it with: dungeon update self"
    fi
    regular "$bin/dungeon"
    with_app=$gui
    # An app from a release stays at the same version as `dungeon`.
    [ "$from" != release ] || with_app=true
    if [ "$with_app" = true ]; then
        for file in "$app" "$receipt" "$entry" "$icon"; do regular "$file"; done
        [ ! -e "$app" ] || [ -e "$receipt" ] ||
            fail "$app was not installed by this script, so it was left alone. Move it away first"
    fi

    version=${DUNGEON_VERSION:-}
    version=${version#v}
    if [ -z "$version" ]; then
        # GitHub's "latest" leaves out previews, which all releases are for now.
        version=$(fetch 'https://api.github.com/repos/Dark-Roast-Cyber/dungeon/releases?per_page=20' |
            sed -n 's/.*"tag_name": *"v\([0-9][0-9.]*\)".*/\1/p' | head -n 1) || version=
        [ -n "$version" ] || fail "could not find the newest release. GitHub limits lookups to 60 an hour for each network. Try again later, or name one from $docs/releases: DUNGEON_VERSION=X.Y.Z"
    fi
    case "$version" in *[!0-9.]*) fail "$version is not a version" ;; esac

    mkdir -p "$bin"
    # Next to the program, so that it is replaced in one step.
    tmp=$(mktemp -d "$bin/.dungeon-install.XXXXXXXX")
    part=
    trap 'rm -rf "$tmp" ${part:+"$part"}' EXIT
    trap 'exit 1' HUP INT PIPE TERM
    archive=dungeon-$version-linux-x64.tar.gz
    paint 1 2 "Downloading Dungeon $version ..."
    printf '\n'
    download "$archive"
    download SHA256SUMS
    listed "$archive" || fail "the release has no checksum for $archive"
    verify
    tar -xzf "$tmp/$archive" -C "$tmp" dungeon
    chmod 0755 "$tmp/dungeon"
    # Releases before 0.4.2 need glibc 2.39.
    "$tmp/dungeon" --version >/dev/null 2>&1 ||
        fail "Dungeon $version does not run on this system. Build it from source: $docs#install"

    # Before anything is replaced, so that a bad download leaves a matching pair.
    no_app=
    archive=dungeon-gui-$version-linux-x64.tar.gz
    if [ "$with_app" = true ] && ! listed "$archive"; then
        no_app="Dungeon $version comes without the desktop app"
    elif [ "$with_app" = true ]; then
        download "$archive"
        verify
        tar -xzf "$tmp/$archive" -C "$tmp" dungeon-gui "$id.desktop" "$id.svg"
        chmod 0755 "$tmp/dungeon-gui"
        "$tmp/dungeon-gui" --version >/dev/null 2>&1 ||
            no_app='The desktop app does not run on this system. It needs glibc 2.35 or newer'
    fi
    if [ "$with_app" = true ] && [ -z "$no_app" ]; then
        for file in "$entry" "$icon"; do writable "${file%/*}"; done
    fi

    mv -f "$tmp/dungeon" "$bin/dungeon"
    paint 1 32 '[ok]'
    printf ' Installed %s in %s\n' "$("$bin/dungeon" --version)" "$bin/dungeon"
    if [ -n "$no_app" ]; then
        with_app=false
        printf '\n'
        warn
        printf ' %s, so only `dungeon` was installed.\n' "$no_app"
        [ -z "$from" ] || printf '         The app you have was left as it was and may not work with it.\n'
    elif [ "$with_app" = true ]; then
        install_app
    elif [ "$from" = source ]; then
        printf '\n'
        warn
        printf ' Your desktop app was built from source, so it was left as it was.\n'
        printf '         To replace it with the one from the release, run this again with --gui.\n'
    fi

    next=Next:
    need=$(missing)
    if [ -n "$need" ]; then
        if command -v apt-get >/dev/null; then
            how="sudo apt-get install$need"
        elif command -v dnf >/dev/null; then
            how="sudo dnf install$need"
        else
            how=
        fi
        printf '\n'
        warn
        if [ -n "$how" ]; then
            printf ' Dungeon needs more software. Install it with:\n'
            command_line "$how"
        else
            printf " Dungeon needs more software. Install it with your system's package manager:\n "
            printf '%s\n' "$need"
        fi
        next='After that,'
    fi
    case ":$PATH:" in
        *":$bin:"*) ;;
        *)
            printf '\n'
            warn
            printf ' %s is not on your PATH.\n' "$bin"
            printf '         Add this line to your shell settings, such as ~/.profile:\n'
            command_line 'export PATH="$HOME/.local/bin:$PATH"'
            next='After that,'
            ;;
    esac
    found=$(command -v dungeon) || found=
    case "$found" in
        '' | "$bin/dungeon") ;;
        *)
            printf '\n'
            warn
            printf ' `dungeon` still starts %s, which comes first on your PATH.\n' "$found"
            ;;
    esac
    printf '\n%s run ' "$next"
    paint 1 36 '`dungeon`'
    if [ "$with_app" = true ]; then
        printf ' in a project folder, or open Dungeon from your application menu.\n'
    else
        printf ' in a project folder.\n'
    fi
}

# Last, so that a download that was cut off does nothing.
main "$@"
