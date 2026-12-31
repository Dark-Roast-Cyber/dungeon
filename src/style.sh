# How this looks: as src/ui.rs in Dungeon, in ASCII, with color only on a terminal. No
# single quotes, and backslashes only before letters, so awk makes the escape character.
bold= dim= red= green= yellow= cyan= off=
if [ -t 1 ] && [ -z "${NO_COLOR+set}" ] && [ "${TERM:-}" != dumb ] &&
  esc=$(awk -v c=%c "BEGIN { printf c, 27 }" 2>/dev/null); then
  bold="$esc[1m" dim="$esc[2m" red="$esc[1;31m" green="$esc[32m" yellow="$esc[33m"
  cyan="$esc[36m" off="$esc[0m"
fi
heading() { echo; echo "${dim}--$off $bold$1$off"; }
step() { echo "$dim$1 ...$off"; }
ok() { echo "${green}[ok]$off $1"; }
failed() { echo "${red}[failed]$off $1"; }
warn() { echo "${yellow}warning:$off $1"; }
fail() { echo "${red}dungeon:$off $1"; exit 1; }
value() { echo "  $dim$1$off"; echo "    $cyan$2$off"; }
run() { echo "  $cyan$1$off"; }
