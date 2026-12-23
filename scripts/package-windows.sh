#!/bin/sh
# Make the Windows archive. It carries the Linux program too, because dungeon.exe
# runs that one in WSL.
#   package-windows.sh DUNGEON_EXE LINUX_DUNGEON OUTPUT.zip
set -eu
exe=$1 linux=$2
out=$(realpath -m "$3")
cd "$(dirname "$0")/.."
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cp "$exe" "$tmp/dungeon.exe"
cp "$linux" "$tmp/dungeon-linux"
cp LICENSE README.md "$tmp/"
mkdir -p "$(dirname "$out")"
rm -f "$out"
(cd "$tmp" && zip -q "$out" dungeon.exe dungeon-linux LICENSE README.md)
