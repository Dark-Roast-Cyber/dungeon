# Turns a fresh Ubuntu WSL distribution into the one Dungeon runs in. dungeon.exe runs
# this as root, once and again after each Dungeon update, with the new Linux program
# at /root/dungeon.new. Every step can be repeated.
set -eu
export DEBIAN_FRONTEND=noninteractive

# catatonit is Podman's `--init`; Ubuntu only recommends it.
packages="ca-certificates catatonit dbus-user-session openssh-client passt podman procps
  uidmap unattended-upgrades"
if ! dpkg -s $packages >/dev/null 2>&1; then
  apt-get update
  apt-get install -y --no-install-recommends $packages
fi

id dungeon >/dev/null 2>&1 || useradd --create-home --shell /bin/bash dungeon

# Windows programs cannot be started from here, and Windows folders keep Linux
# permissions such as the executable bit.
cat > /etc/wsl.conf <<'END'
[boot]
systemd=true
[user]
default=dungeon
[automount]
options="metadata,umask=022,fmask=011"
[interop]
enabled=false
appendWindowsPath=false
END
# Skip Ubuntu's own first-run questions.
rm -f /etc/wsl-distribution.conf

# Running dungeons come back when the distribution starts, without a login.
mkdir -p /var/lib/systemd/linger
touch /var/lib/systemd/linger/dungeon
systemctl --global enable podman-restart.service
# Podman before 5.8 starts only `always` containers; Dungeon's are `unless-stopped`.
# It cannot tell which ones the user stopped, so those start too.
unit=/etc/systemd/user/podman-restart.service.d
rm -rf "$unit"
if ! grep -q should-start-on-boot /usr/lib/systemd/user/podman-restart.service; then
  mkdir -p "$unit"
  cat > "$unit/dungeon.conf" <<'END'
[Service]
ExecStart=
ExecStart=/usr/bin/podman start --all --filter restart-policy=unless-stopped
END
fi

# WSL stops a distribution seconds after its last Windows-side process ends, whatever
# runs in it. dungeon.exe leaves this running without a window. It ends by itself two
# minutes after start or later, once no container and no command is running.
mkdir -p /usr/local/lib/dungeon
cat > /usr/local/lib/dungeon/keep-awake.new <<'END'
#!/bin/bash
exec 9> "/tmp/dungeon-keep-awake-$UID"
flock -w 15 9 || exit 0
while ((SECONDS < 120)) || pgrep -u "$UID" -x 'conmon|dungeon' > /dev/null; do
  sleep 10 9>&-
done
END
chmod 755 /usr/local/lib/dungeon/keep-awake.new
mv /usr/local/lib/dungeon/keep-awake.new /usr/local/lib/dungeon/keep-awake

chmod 755 /root/dungeon.new
mv /root/dungeon.new /usr/local/bin/dungeon
/usr/local/bin/dungeon --version
