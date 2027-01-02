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
    if [ "$engine" = podman ]; then
        podman rm --force --time 0 "$container-other" "$container-host" >/dev/null 2>&1 || true
        podman network rm "$container-other" >/dev/null 2>&1 || true
    fi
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

# What it uses, as the kernel here counts it. Docker itself says how large the home is.
used=$(d usage --json --disk)
live='"cpu_seconds":[0-9][0-9.e-]*,"memory":[1-9][0-9]*,"processes":[1-9][0-9]*,'
printf '%s\n' "$used" | grep -q "$live"'"disk":{"home":[1-9][0-9]*,"copies":0,"image":[1-9][0-9]*}' ||
    fail "usage: $used; cgroup: $(cat "/proc/$($engine inspect --format '{{.State.Pid}}' "$container")/cgroup")"
d usage --disk
pass "usage shows processor, memory, processes and disk space"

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

kill "$tunnel_pid" 2>/dev/null || true
tunnel_pid=
# It counts as running work, which would keep changes waiting.
d exec -- sh -c 'kill $(pgrep -x node)' < /dev/null || fail "stop the preview server"

# Copied OpenCode settings are read-only. Once they are removed, the guest writes its own there.
mkdir -p "$XDG_CONFIG_HOME/opencode/agents"
echo mine > "$XDG_CONFIG_HOME/opencode/AGENTS.md"
echo mine > "$XDG_CONFIG_HOME/opencode/agents/one.md"
d import opencode --yes < /dev/null
d reload --yes < /dev/null
d exec -- sh -c 'cd ~/.config/opencode && grep -qx mine AGENTS.md agents/one.md &&
    ! (: > AGENTS.md) 2>/dev/null && ! (: > agents/two.md) 2>/dev/null' < /dev/null ||
    fail "the copied OpenCode settings"
d import opencode --remove --yes < /dev/null
d reload --yes < /dev/null
d exec -- sh -c 'cd ~/.config/opencode && echo own > AGENTS.md && echo own > agents/one.md' < /dev/null ||
    fail "the guest cannot write its own OpenCode settings"
pass "copied OpenCode settings are read-only, and the guest can have its own after them"

# `keep_running`: a stand-in agent outlives its terminal, and each folder has its own.
settings="$XDG_CONFIG_HOME/dungeon/config.toml"
{ echo 'keep_running = true'; cat "$settings"; } > "$work/settings"
cat "$work/settings" > "$settings"
mkdir "$proj/a.b" "$proj/a_b"
d exec -- sh -c 'printf "#!/bin/sh\nexec sleep 999\n" > ~/.local/bin/claude; chmod +x ~/.local/bin/claude' < /dev/null
d exec -- sh -c 'printf "set -g %s\n" "detach-on-destroy off" "destroy-unattached on" > ~/.tmux.conf' < /dev/null
# `timeout` ends `script`, which closes the terminal it made.
for dir in a.b a_b a.b moved; do
    # Another folder in the place of one with an agent.
    [ $dir != moved ] || { mv "$proj/a.b" "$proj/moved"; mkdir "$proj/a.b"; dir=a.b; }
    timeout 15 script -qec "'$bin' -d $name --agent claude --auth skip --yes '$proj/$dir'" /dev/null \
        < /dev/null > /dev/null 2>&1 || true
done
found=$(d exec -- sh -c 'for p in $(pgrep -x sleep); do readlink /proc/$p/cwd; done | sort' < /dev/null)
[ "$found" = "$(printf '/workspace/app/%s\n' a.b a_b moved | sort)" ] || fail "agents kept running: $found"
d stop < /dev/null 2>&1 | grep -q 'Claude Code in /workspace/app/a.b' || fail "stop does not name the agent"
options=$(d exec -- tmux list-sessions -F '#{detach-on-destroy} #{destroy-unattached}' < /dev/null | sort -u)
[ "$options" = "on off" ] || fail "tmux options from ~/.tmux.conf: $options"
d exec -- sh -c 'tmux kill-server; rm ~/.local/bin/claude ~/.tmux.conf' < /dev/null
pass "agents outlive a closed terminal, one for each folder, and stop asks first"

# Network limits. A server here answers on every address of this computer, and one
# container on another Podman network. Which of them the guest reaches must follow the rules.
if [ "$engine" = docker ]; then
    d network --internet off >/dev/null 2>&1 && fail "Docker accepted network limits"
    pass "network limits are refused with Docker"
    echo "live check passed ($engine)"
    exit 0
fi
host_port=$((local_port + 1))
image=$(podman inspect --format '{{.ImageName}}' "$container")
other_net="$container-other"
serve="require('http').createServer((q,r)=>r.end('reached')).listen"
podman network create "$other_net" >/dev/null
podman run --detach --rm --name "$container-other" --network "$other_net" \
    --entrypoint node "$image" -e "$serve(8080)" >/dev/null
other=$(podman inspect --format '{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}' "$container-other")
podman run --detach --rm --name "$container-host" --network host \
    --entrypoint node "$image" -e "$serve($host_port,'0.0.0.0')" >/dev/null
own=$(ip -4 -o addr show scope global | awk '{ sub("/.*", "", $4); print $4 }')
sleep 2

# Prints what the guest reaches: host, own (another address of this computer), other
# (container), internet and dns.
reached() {
    d exec -- sh -c '
        port=$1 other=$2; shift 2
        get() { curl -s -o /dev/null --max-time 5 "$1"; }
        get "http://169.254.1.2:$port" && printf "host "
        for a in "$@"; do get "http://$a:$port" && { printf "own "; break; }; done
        get "http://$other:8080" && printf "other "
        # Not an address computers commonly use for DNS, which would change `dns` too.
        get https://1.0.0.1 && printf "internet "
        getent hosts example.com >/dev/null && printf "dns "
        echo' sh "$host_port" "$other" $own < /dev/null
}
expect() {
    want=$1; shift
    said=$(d network --reset "$@" 2>&1) || fail "dungeon network $*: $said"
    case $said in *"Not in effect"*) fail "network $* was not applied: $said" ;; esac
    got=$(reached)
    [ "$got" = "$want" ] || fail "network $*: reached '$got', not '$want'"
    d ssh -- true < /dev/null || fail "network $*: SSH does not work"
    pass "network $*: reaches '${got% }' and SSH works"
}
expect "internet dns " --localhost off --local-network off
expect "" --localhost off --local-network off --internet off
expect "host " --local-network off --internet off
expect "internet " --localhost off --local-network off --internet off --allow 1.0.0.1
expect "internet dns " --localhost off
expect "dns " --localhost off --local-network off --block 1.0.0.0/24

# The same from config.toml, for every dungeon and for this one.
d network --reset >/dev/null 2>&1
{
    printf '[network]\nlocalhost = false\nlocal_network = false\ninternet = false\n'
    printf '[dungeon.%s.network]\ninternet = true\nblock = ["1.0.0.0/24"]\n' "$name"
    printf '[limits]\npids_limit = 2048\n'
} > "$settings"
d status | grep -q "After a restart" || fail "status does not say that config.toml changed"
[ "$(reached)" != "dns " ] || fail "config.toml applied without a restart"
d reload --yes >/dev/null 2>&1 < /dev/null || fail "reload after changing config.toml"
[ "$(reached)" = "dns " ] || fail "config.toml: reached '$(reached)'"
[ "$(podman inspect --format '{{.HostConfig.PidsLimit}}' "$container")" = 2048 ] ||
    fail "config.toml: pids limit is not 2048"
pass "config.toml limits every dungeon and this one, after a reload"

# The rules outlive a restart Dungeon has no part in, and the guest cannot change them.
podman restart --time 2 "$container" >/dev/null
[ "$(reached)" = "dns " ] || fail "limits are gone after the engine restarted the guest"
d exec -- perl -e '
    use Socket;
    socket(my $s, AF_INET, SOCK_DGRAM, 0) or die;
    my $any = pack("S x14", AF_INET);
    my $via = pack("S n a4 x8", AF_INET, 0, inet_aton($ARGV[0]));
    # struct rtentry with RTF_UP | RTF_GATEWAY, for SIOCADDRT
    exit(ioctl($s, 0x890B, pack("x8 a16 a16 a16 S x62", $any, $via, $any, 3)) ? 1 : 0)
' "$(podman inspect --format '{{range .NetworkSettings.Networks}}{{.Gateway}}{{end}}' "$container")" \
    < /dev/null || fail "guest added a route"
pass "limits survive an engine restart and the guest cannot add a route"
podman rm --force --time 0 "$container-other" "$container-host" >/dev/null 2>&1 || true
podman network rm "$other_net" >/dev/null

d destroy --yes >/dev/null 2>&1
[ -z "$(podman network ls --filter "label=dev.dungeon.env=$name" --format '{{.Name}}')" ] ||
    fail "destroy left a network behind"
pass "destroy removes the network"

echo "live check passed ($engine)"
