#!/bin/sh
# Live check of a real guest: create one, read its effective settings back
# from the engine and from inside the guest, and exercise the live-project Git
# guard and a preview forward. It uses a throwaway configuration directory and
# a synthetic project, and destroys the guest at the end.
#
#   scripts/live-check.sh podman|docker [path/to/dungeon]
#
# Needs a working engine for the current (non-root) user, ssh, git and curl.
# It builds the guest image on first use, which needs network access.
set -eu

engine=${1:?usage: live-check.sh podman|docker [dungeon binary]}
bin=${2:-dungeon}
case $engine in podman | docker) ;; *) echo "unknown engine $engine" >&2; exit 2 ;; esac

work=$(mktemp -d)
export XDG_CONFIG_HOME="$work/config"
name="livecheck$$"
container="dungeon-$name"
proj="$work/app"
tunnel_pid=

fail() { echo "FAIL: $*" >&2; exit 1; }
pass() { echo "ok: $*"; }
d() { "$bin" -d "$name" "$@"; }
cleanup() {
    [ -n "$tunnel_pid" ] && kill "$tunnel_pid" 2>/dev/null || true
    d destroy --yes >/dev/null 2>&1 || true
    rm -rf "$work"
}
trap cleanup EXIT INT TERM

mkdir -p "$proj"
git -C "$proj" init -q
git -C "$proj" -c user.name=host -c user.email=host@example.invalid commit -q --allow-empty -m host

hooks_before=$(ls -A "$proj/.git/hooks")

d init --engine "$engine" --project "$proj" --pids-limit 4096 --git-guard --no-nested-containers
d up

# Effective settings, as the engine reports them.
[ "$($engine inspect --format '{{.HostConfig.PidsLimit}}' "$container")" = 4096 ] ||
    fail "pids limit is not 4096"
secopt=$($engine inspect --format '{{.HostConfig.SecurityOpt}}' "$container")
case $secopt in *no-new-privileges*) ;; *) fail "no-new-privileges missing: $secopt" ;; esac
case $secopt in *label=disable*) ;; *) fail "label=disable missing: $secopt" ;; esac
ports=$($engine port "$container")
[ "$(printf '%s\n' "$ports" | grep -c .)" = 1 ] || fail "expected one published port: $ports"
case $ports in "2222/tcp -> 127.0.0.1:"*) ;; *) fail "SSH not on host loopback only: $ports" ;; esac
pass "engine reports pids limit, security options and one loopback port"

# Effective settings, as the guest sees them.
status=$(d exec -- grep -E '^(CapEff|NoNewPrivs):' /proc/self/status < /dev/null)
printf '%s\n' "$status" | grep -q '^CapEff:[[:space:]]*0000000000000000$' || fail "guest has capabilities: $status"
printf '%s\n' "$status" | grep -q '^NoNewPrivs:[[:space:]]*1$' || fail "no_new_privs not set: $status"
pass "guest has no capabilities and no_new_privs"

# Shared folders: Podman ignores set-user-ID bits and device files. Docker cannot.
if [ "$engine" = podman ]; then
    d exec -- cat /proc/self/mountinfo < /dev/null | awk '
        $5 ~ "^/workspace/app" { n++; if ($6 !~ /nosuid/ || $6 !~ /nodev/) { print; bad = 1 } }
        END { exit bad || n < 4 }' || fail "a shared mount allows set-user-ID or device files"
    pass "shared mounts are nosuid and nodev"
fi

# No namespaces, through any of the three calls that make them; ordinary
# processes still work. x86-64 and arm64 number the calls differently.
d exec -- perl -e '
    use POSIX ();
    my ($clone, $unshare) = (POSIX::uname())[4] eq "x86_64" ? (56, 272) : (220, 97);
    my $try = sub {
        my $pid = syscall($clone, $_[0] | 17, 0, 0, 0, 0);
        POSIX::_exit(0) if $pid == 0;
        waitpid($pid, 0) if $pid > 0;
        return $pid > 0;
    };
    $try->(0) or die "an ordinary clone failed: $!\n";
    for my $flag (0x20000, 0x2000000, 0x4000000, 0x8000000, 0x10000000, 0x20000000, 0x40000000) {
        # Alone, and with a user namespace, which is what would permit the others.
        for my $flags ($flag, $flag | 0x10000000) {
            $try->($flags) and die sprintf("clone(%#x) worked\n", $flags);
            syscall($unshare, $flags) == 0 and die sprintf("unshare(%#x) worked\n", $flags);
        }
    }
    # A readable but invalid request: EINVAL would mean the kernel looked at it.
    my $args = "\0" x 88;
    syscall(435, $args, 88) == -1 && $! == POSIX::ENOSYS() or die "clone3 is not refused: $!\n";
' < /dev/null || fail "guest can make namespaces"
d status 2>/dev/null | grep -q 'Limits .*of its own$' || fail "status does not show the limit in effect"
pass "guest cannot make namespaces"

# Live project: Git config and hooks are read-only, commits still work.
d exec -- sh -c '
    cd /workspace/app || exit 1
    git config core.fsmonitor /workspace/app/x 2>/dev/null && { echo "config writable"; exit 1; }
    # A subshell: a failed redirection on `:` would end a POSIX shell.
    (: > .git/hooks/pre-commit) 2>/dev/null && { echo "hooks writable"; exit 1; }
    mv .git .git-moved 2>/dev/null && { echo ".git renamed"; exit 1; }
    echo guest > file && git add file &&
        git -c user.name=guest -c user.email=guest@example.invalid commit -q -m guest
' < /dev/null || fail "Git guard in the live project"
git -C "$proj" config --get core.fsmonitor >/dev/null && fail "host repository gained core.fsmonitor"
[ "$(ls -A "$proj/.git/hooks")" = "$hooks_before" ] || fail "host hooks directory changed"
git -C "$proj" log --format=%s -1 | grep -qx guest || fail "guest commit missing on host"
pass "guest can commit but cannot change .git/config, .git/hooks or move .git"

# Preview: the forward reaches a guest service on localhost (IPv6 when the guest has it).
host=127.0.0.1
if d exec -- sh -c 'grep -q " lo$" /proc/net/if_inet6 2>/dev/null' < /dev/null; then host=::1; fi
d exec -- sh -c "setsid node -e \"require('http').createServer((q,r)=>r.end('preview-ok')).listen(3000,'$host')\" >/dev/null 2>&1 < /dev/null &" < /dev/null
local_port=$((20000 + $$ % 20000))
d tunnel 3000 --local-port "$local_port" >/dev/null 2>&1 &
tunnel_pid=$!
body=
for _ in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15; do
    body=$(curl -fsS "http://127.0.0.1:$local_port/" 2>/dev/null || true)
    [ "$body" = preview-ok ] && break
    sleep 1
done
[ "$body" = preview-ok ] || fail "preview forward to guest $host:3000"
pass "preview forward reaches a guest service on $host"

echo "live check passed ($engine)"
