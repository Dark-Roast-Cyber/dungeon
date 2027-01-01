#!/bin/sh
# Install or upgrade Dungeon on Linux from its newest release:
#   curl -fsSL https://raw.githubusercontent.com/Dark-Roast-Cyber/dungeon/main/scripts/install.sh | sh
# DUNGEON_VERSION=0.4.4 picks a release. It writes only ~/.local/bin/dungeon.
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

# What `dungeon` needs to run dungeons. Only reported: installing it is up to you.
missing() {
    command -v podman >/dev/null || command -v docker >/dev/null || printf ' podman'
    if ! command -v ssh >/dev/null || ! command -v ssh-keygen >/dev/null; then
        if command -v dnf >/dev/null; then printf ' openssh-clients'; else printf ' openssh-client'; fi
    fi
}

main() {
    docs=https://github.com/Dark-Roast-Cyber/dungeon
    [ "$(uname -s)" = Linux ] || fail "this installs on Linux only. For Windows, see $docs/blob/main/docs/guide.md#windows"
    case "$(uname -m)" in
        x86_64 | amd64) ;;
        *) fail "there is no release for $(uname -m) yet. Build it from source: $docs#install" ;;
    esac
    [ "$(id -u)" != 0 ] || fail 'run this as your normal user, without sudo'
    for tool in curl tar sha256sum; do
        command -v "$tool" >/dev/null || fail "$tool is needed. Install it and try again"
    done

    bin=${HOME:?HOME is not set}/.local/bin
    if [ -e "$bin/dungeon.source" ] || [ -L "$bin/dungeon.source" ]; then
        fail "$bin/dungeon was built from source. Update it with: dungeon update self"
    fi
    if [ -L "$bin/dungeon" ] || { [ -e "$bin/dungeon" ] && [ ! -f "$bin/dungeon" ]; }; then
        fail "$bin/dungeon is not a regular file, so it was left alone"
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
    trap 'rm -rf "$tmp"' EXIT
    trap 'exit 1' HUP INT PIPE TERM
    archive=dungeon-$version-linux-x64.tar.gz
    paint 1 2 "Downloading Dungeon $version ..."
    printf '\n'
    for file in "$archive" SHA256SUMS; do
        fetch -o "$tmp/$file" "$docs/releases/download/v$version/$file" || fail "could not download $file"
    done
    awk -v f="$archive" '$2 == f' "$tmp/SHA256SUMS" >"$tmp/sum"
    [ -s "$tmp/sum" ] || fail "the release has no checksum for $archive"
    (cd "$tmp" && sha256sum -c sum >/dev/null 2>&1) || fail 'the download is damaged: its checksum is wrong. Try again'
    tar -xzf "$tmp/$archive" -C "$tmp" dungeon
    chmod 0755 "$tmp/dungeon"
    # Releases before 0.4.2 need glibc 2.39.
    "$tmp/dungeon" --version >/dev/null 2>&1 ||
        fail "Dungeon $version does not run on this system. Build it from source: $docs#install"
    mv -f "$tmp/dungeon" "$bin/dungeon"
    paint 1 32 '[ok]'
    printf ' Installed %s in %s\n' "$("$bin/dungeon" --version)" "$bin/dungeon"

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
            printf ' Dungeon needs more programs. Install them with:\n'
            command_line "$how"
        else
            printf " Dungeon needs more programs. Install them with your system's package manager:\n "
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
    printf ' in a project folder.\n'
}

# Last, so that a download that was cut off does nothing.
main "$@"
