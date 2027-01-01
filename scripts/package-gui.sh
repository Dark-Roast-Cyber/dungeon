#!/bin/sh
# Build the desktop app in gui/ and pack it as in a release. Publishes nothing:
#   package-gui.sh linux-x64|win32-x64|darwin-arm64|darwin-x64 OUTPUT_FOLDER
# Needs Node for the license texts. Linux also needs Podman or Docker: the app is built in
# Ubuntu 22.04, because a program runs only where glibc is as new as where it was built.
set -eu
glibc=2.35
image=docker.io/library/ubuntu:22.04@sha256:f8094bc50f643efc04935a4bc01e4050c7e117cfaefc6653c8215aa876f7762f
id=io.darkroastcyber.dungeon

fail() { printf '%s\n' "package-gui: $*" >&2; exit 1; }

target=$1
mkdir -p "$2"
out=$(CDPATH='' cd -- "$2" && pwd -P)
root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd -P)
cd "$root/gui"
version=$(sed -n 's/^version = "\([^"]*\)".*/\1/p' ../Cargo.toml | head -n 1)
suffix=
case "$target" in
    linux-x64) triple=x86_64-unknown-linux-gnu ;;
    win32-x64) triple=x86_64-pc-windows-msvc suffix=.exe ;;
    darwin-arm64) triple=aarch64-apple-darwin ;;
    darwin-x64) triple=x86_64-apple-darwin ;;
    *) fail "unknown target $target" ;;
esac

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
trap 'exit 1' HUP INT TERM

# Apart from other builds: build scripts made on a newer system do not run in the container.
set -- cargo build --release --locked --target "$triple" --target-dir target/package
case "$target" in
    linux-x64)
        cargo fetch --locked --target "$triple"
        engine=$(command -v docker || command -v podman) || fail 'Podman or Docker is needed'
        builder=localhost/dungeon-gui-build
        printf 'FROM %s\nRUN apt-get update && apt-get install -y --no-install-recommends build-essential pkg-config git\n' "$image" |
            "$engine" build -t "$builder" -
        user=--user=$(id -u):$(id -g)
        case "$("$engine" --version)" in podman*) user=--userns=keep-id ;; esac
        cargo_home=${CARGO_HOME:-$HOME/.cargo}
        rustup_home=${RUSTUP_HOME:-$HOME/.rustup}
        # Dependencies run code while they are built; here they have no network.
        "$engine" run --rm "$user" --network none --security-opt label=disable \
            -v "$root:$root" -v "$cargo_home:$cargo_home" -v "$rustup_home:$rustup_home:ro" -w "$PWD" \
            -e HOME=/tmp -e CARGO_HOME="$cargo_home" -e RUSTUP_HOME="$rustup_home" -e CARGO_NET_OFFLINE=true \
            -e PATH="$cargo_home/bin:/usr/bin:/bin" "$builder" "$@"
        ;;
    # No Visual C++ runtime to install.
    win32-x64) RUSTFLAGS='-C target-feature=+crt-static' "$@" ;;
    darwin-*) MACOSX_DEPLOYMENT_TARGET=13.0 "$@" ;;
esac
program=target/package/$triple/release/dungeon-gui$suffix
case "$("$program" --version)" in
    "dungeon-gui $version" | "dungeon-gui $version "*) ;;
    *) fail "dungeon-gui --version must say: dungeon-gui $version" ;;
esac

mkdir "$tmp/files"
cp ../LICENSE "$tmp/files/"
node ../scripts/third-party.mjs "$triple" >"$tmp/files/THIRD-PARTY-NOTICES.txt"

number() { od -An -v -t "u$3" -j "$2" -N "$3" "$1" | tr -d ' \r\n'; }

case "$target" in
    linux-x64)
        newest=$(objdump -T "$program" | sed -n 's/.*(\{0,1\}GLIBC_\([0-9.]*\).*/\1/p' | sort -uV | tail -n 1)
        printf 'Needs glibc %s\n' "$newest"
        [ -n "$newest" ] || fail 'found no glibc version'
        [ "$(printf '%s\n' "$newest" "$glibc" | sort -V | tail -n 1)" = "$glibc" ] || fail "needs glibc newer than $glibc"
        # Other libraries must be loaded at run time, so that a missing one can be explained.
        other=$(readelf -d "$program" | sed -n 's/.*(NEEDED).*\[\(.*\)\]/\1/p' |
            grep -Ev '^(libc|libm|libdl|libpthread|librt|libgcc_s|ld-linux-x86-64)\.so') || other=
        [ -z "$other" ] || fail "does not start without: $other"
        cp "$program" "$tmp/files/"
        cp "assets/$id.desktop" "$tmp/files/"
        cp assets/icon.svg "$tmp/files/$id.svg"
        archive=$out/dungeon-gui-$version-$target.tar.gz
        tar -C "$tmp/files" --owner=0 --group=0 --numeric-owner -czf "$archive" dungeon-gui "$id.desktop" "$id.svg" LICENSE THIRD-PARTY-NOTICES.txt
        ;;
    win32-x64)
        header=$(number "$program" 60 4)
        # In the PE header: which subsystem, and how large the resources are, which hold the icon.
        [ "$(number "$program" $((header + 92)) 2)" = 2 ] ||
            fail 'would open a console window: src/main.rs needs windows_subsystem = "windows"'
        [ "$(number "$program" $((header + 156)) 4)" -gt "$(wc -c <assets/icon.ico)" ] ||
            fail 'has no icon: build.rs must add assets/icon.ico'
        cp "$program" "$tmp/files/"
        archive=$out/dungeon-gui-$version-$target.zip
        rm -f "$archive"
        (cd "$tmp/files" && 7z a -tzip -bd "$(cygpath -w "$archive")" ./*)
        ;;
    darwin-*)
        app=$tmp/Dungeon.app/Contents
        mkdir -p "$app/MacOS"
        mv "$tmp/files" "$app/Resources"
        cp "$program" "$app/MacOS/"
        cp assets/icon.icns "$app/Resources/"
        cat >"$app/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleDevelopmentRegion</key><string>en</string>
	<key>CFBundleExecutable</key><string>dungeon-gui</string>
	<key>CFBundleIconFile</key><string>icon</string>
	<key>CFBundleIdentifier</key><string>$id</string>
	<key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
	<key>CFBundleName</key><string>Dungeon</string>
	<key>CFBundlePackageType</key><string>APPL</string>
	<key>CFBundleShortVersionString</key><string>$version</string>
	<key>CFBundleVersion</key><string>$version</string>
	<key>LSMinimumSystemVersion</key><string>13.0</string>
	<key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
        plutil -lint "$app/Info.plist"
        # No one's identity ("-"), but Apple silicon starts nothing without a signature.
        codesign --force --sign - "$tmp/Dungeon.app"
        codesign --verify --strict "$tmp/Dungeon.app"
        archive=$out/dungeon-gui-$version-$target.zip
        rm -f "$archive"
        ditto -c -k --keepParent "$tmp/Dungeon.app" "$archive"
        ;;
esac
printf 'Packed %s\n' "$archive"
