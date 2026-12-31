# How this looks: as src/ui.rs in Dungeon, in ASCII, with color only on a terminal. No
# single quotes, and backslashes only before letters, so awk makes the escape character.
# Text goes through printf: some versions of echo act on backslashes in it.
bold= dim= red= green= yellow= cyan= off=
if [ -t 1 ] && [ -z "${NO_COLOR+set}" ] && [ "${TERM:-}" != dumb ] &&
  esc=$(awk -v c=%c "BEGIN { printf c, 27 }" 2>/dev/null); then
  bold="${esc}[1m" dim="${esc}[2m" red="${esc}[1;31m" green="${esc}[32m" yellow="${esc}[33m"
  cyan="${esc}[36m" off="${esc}[0m"
fi
heading() { printf "\n%s--%s %s%s%s\n" "$dim" "$off" "$bold" "$1" "$off"; }
step() { printf "%s%s ...%s\n" "$dim" "$1" "$off"; }
ok() { printf "%s[ok]%s %s\n" "$green" "$off" "$1"; }
failed() { printf "%s[failed]%s %s\n" "$red" "$off" "$1"; }
warn() { printf "%swarning:%s %s\n" "$yellow" "$off" "$1"; }
fail() { printf "%sdungeon:%s %s\n" "$red" "$off" "$1"; exit 1; }
value() { printf "  %s%s%s\n    %s%s%s\n" "$dim" "$1" "$off" "$cyan" "$2" "$off"; }
run() { printf "  %s%s%s\n" "$cyan" "$1" "$off"; }
