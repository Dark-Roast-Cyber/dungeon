#!/bin/sh
# Live check of the experimental `dungeon task` on a real engine: the start,
# feedback, continue loop, the limits, and hostile task output. It uses a
# throwaway configuration directory and a synthetic project and deletes its
# tasks at the end. Takes about two minutes, most of it waiting for time limits.
#
#   scripts/live-task-check.sh podman|docker [path/to/dungeon]
#
# Needs a working engine for the current (non-root) user and git. It builds
# the guest image on first use, which needs network access.
set -eu

engine=${1:?usage: live-task-check.sh podman|docker [dungeon binary]}
bin=${2:-dungeon}
case $engine in podman | docker) ;; *) echo "unknown engine $engine" >&2; exit 2 ;; esac
# The checks run in another folder.
case $bin in */*) bin=$(cd "$(dirname "$bin")" && pwd)/$(basename "$bin") ;; esac

# In the home, so that the copy has the same path in the task.
work=$(mktemp -d "$HOME/dungeon-task-check.XXXXXX")
export XDG_CONFIG_HOME="$work/config" DUNGEON_ENGINE="$engine"
proj="$work/src/app"
settings="$XDG_CONFIG_HOME/dungeon/config.toml"

fail() { echo "FAIL: $*" >&2; exit 1; }
pass() { echo "ok: $*"; }
t() { "$bin" task "$@"; }
q() { t "$@" 2>>"$work/stderr"; }
allow() { printf '[tasks]\nenabled = true\n%s\n' "$1" > "$settings"; }
refused() { # expected text, then the command
    want=$1; shift
    if out=$("$@" 2>&1); then fail "not refused: $*"; fi
    case $out in *"$want"*) ;; *) fail "refused without \"$want\": $out" ;; esac
}
has() { case $1 in *"$2"*) ;; *) fail "missing \"$2\" in: $1" ;; esac; }
hasnt() { case $1 in *"$2"*) fail "unexpected \"$2\" in: $1" ;; esac; }
log() { t result "$1" --wait >/dev/null; t result "$1" --log 2>&1; }
left() {
    "$engine" ps --all --filter "label=dev.dungeon.env=task_$1" --format '{{.Names}}'
    "$engine" volume ls --quiet --filter "label=dev.dungeon.env=task_$1"
}
cleanup() {
    [ $? = 0 ] || tail -n 5 "$work/stderr" >&2
    for dir in "$XDG_CONFIG_HOME"/dungeon/tasks/*/; do
        [ -d "$dir" ] && t end "$(basename "$dir")" >/dev/null 2>&1 || true
    done
    rm -rf "$work"
}
trap cleanup EXIT INT TERM

mkdir -p "$proj/src" "$(dirname "$settings")" "$work/elsewhere"
: > "$work/stderr"
cd "$proj"
git init -q
git config user.name host
git config user.email host@example.invalid
echo 'answer=41' > src/answer
echo '. ./src/answer; [ "$answer" = 42 ] && echo passed || { echo "answer is $answer"; exit 1; }' > check.sh
printf 'build/\ntracked.log\n' > .gitignore
echo original > tracked.log
echo secret > .env
git add --all --force -- .gitignore src check.sh tracked.log
git commit -q -m host

refused 'experimental and off' t start -- true
allow ''
refused 'leave out -d' "$bin" -d default task start -- true
refused 'unexpected argument' t start --yes -- true
refused 'unexpected argument' t start --privileged -- true
refused 'unexpected argument' t start true
refused 'cannot be shared' t start --folder "$HOME" -- true
refused 'config.toml allows' t start --minutes 481 -- true
pass "off until the user turns it on; no dungeon, --yes or engine options"

# Two time limits run while the rest is checked. The second command freezes the
# timer in its own container, so only the host can stop it.
slow=$(q start --minutes 1 -- sleep 600)
frozen=$(q start --minutes 1 -- sh -c 'kill -STOP $PPID; echo froze; sleep 600')
began=$(date +%s)

# The loop.
id=$(q start -- sh -c 'mkdir build && echo dep > build/dep && echo tool > ~/tool && sh check.sh')
out=$(t result "$id" --wait)
has "$out" 'round 1: exit 1'
has "$out" 'answer is 41'
has "$out" 'No changed files'
echo 'answer=43' > src/answer
q continue "$id" --sync -- sh check.sh
has "$(t result "$id" --wait)" 'answer is 43'
echo 'answer=42' > src/answer # the same line again
q continue "$id" --sync -- sh -c 'cat ~/tool build/dep; sh check.sh && echo more >> check.sh; echo new > tracked.log'
out=$(t result "$id" --wait)
for want in 'round 3: exit 0' tool dep passed check.sh tracked.log; do has "$out" "$want"; done
hasnt "$out" src/answer
before=$(git status --porcelain)
t result "$id" --patch > "$work/patch"
[ "$(git status --porcelain)" = "$before" ] || fail "the host project changed"
git apply --check "$work/patch" || fail "the patch does not apply"
pass "start, result, continue with host edits twice on one line; files and home kept; patch applies"

echo 'conflicting' >> check.sh
refused 'changed the same lines' t continue "$id" --sync -- true
has "$(t result "$id")" 'round 3: exit 0'
git checkout -q check.sh
pass "a sync conflict changes and runs nothing"

# What a task can see and reach.
q continue "$id" -- sh -c '
    grep -E "^(CapEff|NoNewPrivs):" /proc/self/status; pwd; ls -A
    ls /sys/class/net; ls -d /base /next 2>/dev/null; cut -d" " -f5 /proc/self/mountinfo'
out=$(log "$id")
printf '%s\n' "$out" | grep -Eq '^CapEff:[[:space:]]*0000000000000000$' || fail "capabilities: $out"
printf '%s\n' "$out" | grep -Eq '^NoNewPrivs:[[:space:]]*1$' || fail "no_new_privs: $out"
printf '%s\n' "$out" | grep -Eq '^(eth|tap|en)' || fail "expected a network interface: $out"
has "$out" "$proj"
for not in .env .sock /base /next; do hasnt "$out" "$not"; done
q continue "$id" --offline -- ls /sys/class/net
[ "$(log "$id")" = lo ] || fail "offline round has a network"
q continue "$id" -- ls /sys/class/net
[ "$(log "$id")" = lo ] || fail "an offline task went back online"
pass "no capabilities, credential files, sockets or baseline inside; offline means loopback only and sticks"

# Output from a hostile task.
q continue "$id" -- sh -c '
    echo "* -diff" > .gitattributes; git config core.fsmonitor "touch /base/owned"
    ln -s /etc/passwd link; mkdir -p nested ro/deep; git init -q nested; echo x > nested/file
    head -c 3000000 /dev/urandom | base64 > big.txt; printf "\033[2Jred\n"
    echo x > locked; chmod 0 locked; chmod 0555 ro/deep ro'
out=$(t result "$id" --wait)
hasnt "$out" "$(printf '\033')"
has "$out" 'create mode 120000 link'
has "$out" 'not compared: nested (a Git repository of its own)'
has "$out" 'not compared: locked: Permission denied'
t result "$id" --patch > "$work/patch"
[ "$(wc -c < "$work/patch")" -gt 4000000 ] || fail "large patch was cut"
grep -q '^+more' "$work/patch" || fail "task attributes hid a text change"
grep -q ' [ab]/\.git/' "$work/patch" && fail "the patch touches .git"
[ -z "$(find "$XDG_CONFIG_HOME/dungeon/tasks/$id/base" -name owned)" ] || fail "task Git configuration ran"
git apply --check "$work/patch" || fail "hostile patch does not even parse"
pass "patch is complete, shows symlinks, ignores the task's Git settings; log is cleaned"

# The policy can only be narrowed.
allow "folders = ['$work/elsewhere']"
refused 'config.toml allows' t start -- true
refused 'config.toml allows' t continue "$id" -- true
allow "folders = ['$work/src']
offline = true
minutes = 5
memory_mb = 256
[limits]
pids_limit = 128"
refused 'more than the 5' t start --minutes 6 -- true
if new=$(t start --minutes 5 -- ls /sys/class/net 2>"$work/err"); then
    [ "$(log "$new")" = lo ] || fail "policy offline ignored"
    limits=$("$engine" inspect --format '{{.HostConfig.Memory}} {{.HostConfig.PidsLimit}}' "dungeon-task_$new")
    [ "$limits" = "268435456 128" ] || fail "limits: $limits"
    q continue "$new" -- node -e 'Buffer.alloc(1e9, 1); console.log("got " + 1e9)'
    hasnt "$(log "$new")" 'got 1000000000'
    q continue "$new" -- sh -c 'for i in $(seq 200); do sleep 5 & done; echo all started'
    hasnt "$(log "$new")" 'all started'
    pass "project list, offline, minutes, memory and process limits hold"
else
    has "$(cat "$work/err")" 'nothing was run'
    pass "project list and minutes hold; this engine cannot limit memory or processes, so the task was refused"
fi
allow ''

# Limits set for every dungeon count for tasks too.
allow "[network]
localhost = false
[limits]
no_nested_containers = true"
id2=$(q start -- sh -c 'ls /sys/class/net; unshare --user true 2>/dev/null && echo nested || echo refused')
[ "$(log "$id2")" = "$(printf 'lo\nrefused')" ] || fail "general limits: $(log "$id2")"
allow ''
q end "$id2"
pass "with network limits a task runs offline; no_nested_containers holds"

# Time limits.
while [ $(($(date +%s) - began)) -lt 100 ]; do sleep 2; done
has "$(t result "$slow")" 'stopped at its time limit of 1m 0s'
out=$(t result "$frozen")
has "$out" froze
has "$out" 'stopped at its time limit of 1m 0s'
pass "time limit stops a command, also one that froze its own timer"

# Expiry and removal.
sed -i 's/"started": [0-9]*/"started": 1000/' "$XDG_CONFIG_HOME/dungeon/tasks/$slow/task.json"
out=$(t status 2>&1)
has "$out" "deleted task $slow"
q end "$id"
for gone in "$slow" "$id"; do
    [ -z "$(left "$gone")" ] || fail "left behind: $(left "$gone")"
    [ ! -e "$XDG_CONFIG_HOME/dungeon/tasks/$gone" ] || fail "task directory left behind"
done
out=$(q run --rm -- sh -c 'echo one > one; exit 3') && fail "run hid the exit code" || [ $? = 3 ]
has "$out" '+one'
[ -z "$(cd "$XDG_CONFIG_HOME/dungeon/tasks" && ls -d ./* | grep -v -e "$frozen" -e "${new:-none}")" ] || fail "run --rm left a task"
pass "expired and ended tasks leave no container, home or copy; run --rm returns the exit code and patch"

echo "live task check passed ($engine)"
