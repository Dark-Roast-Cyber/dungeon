# Configuration

## Runtime and engine selection

See [Plain containers vs. OpenShell](runtimes.md) for the feature comparison.

OpenShell is optional. Fresh human initialization uses saved setup defaults,
otherwise a plain container, even if OpenShell is installed. Existing configurations
without a `container` field retain OpenShell. Existing runtime bindings never switch
engine or service when a dependency disappears.

```sh
dungeon setup                          # choose runtime/image, review and approve
dungeon setup --yes --runtime container # unattended; prefer usable Podman, then Docker CE
dungeon init --runtime container --image REGISTRY/IMAGE:TAG
dungeon init --runtime container --engine docker --endpoint unix:///var/run/docker.sock
dungeon init --runtime openshell        # optional policy/gateway contract
```

`setup` records the runtime, resolved container engine/socket (when applicable)
and image in private
`${XDG_CONFIG_HOME:-$HOME/.config}/dungeon/container-defaults.json` (the historical
filename is retained). Repeat setup to approve changed defaults for future
environments; existing bindings are unchanged. Old engine/socket-only defaults
remain valid. OpenShell selection is remembered even when its CLI disappears;
there is no silent fallback. `init --engine` overrides that default and implies
the container runtime. An explicit endpoint requires an explicit engine. Only
local Linux Unix sockets are supported; Docker rootless/userns-remap is currently
rejected. Standard discovery checks `/run/user/<uid>/podman/podman.sock` and
`/var/run/docker.sock`; it does not adopt Docker contexts or engine environment
overrides. After approval, setup can activate the normal user's Podman socket
when no usable selected service exists. An explicit endpoint is never repaired
or replaced. Missing packages and Docker daemon/access problems require manual
installation or remediation. Setup never uses sudo or changes permissions.

Plain containers mount the project read/write at `/sandbox/project`. Reviewed
configuration imports remain opt-in, read-only, and separate from writable guest
state. Both runtimes use setup's image, otherwise the public
`ghcr.io/nvidia/openshell-community/sandboxes/base:latest`. `setup --image` saves
a tag or digest for future projects; `init --image` overrides it for one binding.
Setup refreshes registry images, while local `localhost/` images must already be
built. Ordinary creation pulls missing images and reuse never refreshes or
replaces a guest. Cached tags may be stale until setup is repeated; only a
digest pins immutable content. The optional local recipe's tool-version and
security checks are not claims about upstream `latest`.
Custom images must provide `/bin/sh`, `/bin/sleep`, the selected tools,
and a writable `/sandbox` home, with no implicit volumes.

`policy.json` is not enforced in plain containers. Networking is ordinary bridge
networking with unrestricted outbound access. Copy/export, named providers,
SSH/forwarding, host UI attachment and owned/streamed machine execution require
OpenShell. Normal `up`, `down`, `status`, `exec`, `run`, `shell`, `auth` and `destroy`
use the recorded runtime. Native guest state persists through stop/resume.
Creation persists a pending intent and selected service before invoking the
engine. If a create reply is lost, recovery checks that service for exactly one
container with the expected label, name, user and mounts; `down` and `destroy` can
then remove it. If no unique match exists, the intent remains: the engine may
still be processing the request, so inspect the pinned service before clearing
anything. Work never starts from an incomplete intent. If inspection or guest
preparation fails, stop and destroy the pending binding before retrying.
`down` can unpause or stop a restarting bound container; a stopped dead container
can be destroyed after identity and scope checks. A failed engine operation still
retains state for inspection and retry.

## SELinux separation

Private schema-2 `selinux_isolation` accepts only `"private"` or `"disabled"`.
Omission means private and serializes exactly as before, preserving historical
fingerprints; disabled is explicitly persisted and changes environment identity.
For **new Linux rootless-Podman bindings**, human and machine initialization
explicitly save disabled by default. New OpenShell and Docker bindings remain
private; all existing bindings retain their current configuration.

Offline initialization cannot discover which engine `auto` would later choose.
Unless Docker is selected explicitly or through setup, the new developer default
pins `container.engine` to Podman without contacting it. An explicit endpoint
still needs an explicit engine. To retain automatic Podman/Docker discovery for
a new binding, explicitly select `--selinux-isolation private --engine auto`.
No selected disabled mode can silently fall back to Docker/private.

```sh
dungeon init --runtime container --engine podman --selinux-isolation disabled
dungeon config --edit --selinux-isolation private
```

Disabled requires Linux and explicit rootless Podman, not Docker or automatic
engine fallback. OpenShell 0.0.116 cannot express this per workload and refuses
disabled mode without runtime contact. Configuration/first-use/plan show the
request; plain-Podman status and bound doctor also inspect effective native
security options and process/mount labels. Machine schema 1 exposes the same
observation under `environment.selinux_isolation`, without a schema change.
Offline observations are `not-inspected`; native configuration is not kernel
attestation. Invalid values and mismatched native labels refuse.

Disabled mode adds workload-only `--security-opt label=disable` and omits project
and private-snapshot relabeling; snapshot mounts remain read-only. The existing
original-source import compatibility gate is unchanged. No host SELinux or
gateway settings change. Any runtime marker refuses edits, including stopped
guests: use separate initialization, not manual config changes or automatic
recreation. Deliberate destruction loses guest-only auth/session state.
See [security controls](security-controls.md) before selecting weaker separation.

### Adopt relaxed labeling for an existing environment

New defaults **do not repair an existing guest**. Inspect `config`, `plan` and
`status` first. Quiesce agents/host writers and save any copy-mode work with
reviewed `export` while its guest is Ready. Do not hand-edit bound configuration,
relabel the host project, or delete runtime markers.

**Retain the old guest for rollback:** stop it, then explicitly initialize a
separate plain-Podman environment. Select a reviewed image and agent; do not
silently change either because an example uses a different image.

```sh
OLD_CONFIG="$(dungeon config --path)"
dungeon --config "$OLD_CONFIG" down
dungeon init --runtime container --engine podman --selinux-isolation disabled \
  --agent opencode --name myproj-relaxed \
  --directory "$HOME/.config/dungeon/replacements/myproj-relaxed" \
  --image REGISTRY/IMAGE@sha256:REVIEWED_DIGEST
NEW_CONFIG="$HOME/.config/dungeon/replacements/myproj-relaxed/dungeon.json"
dungeon --config "$NEW_CONFIG" plan
dungeon --config "$NEW_CONFIG" up
dungeon --config "$NEW_CONFIG" status
```

Review/approve initialization and verify native `label=disable`/empty
`ProcessLabel`. Reauthenticate inside the **new** guest: its auth, sessions and
guest-only files start fresh and are not copied from the old guest. The stopped
old guest retains its own state. Continue using `--config "$NEW_CONFIG"`:
bare `dungeon` still selects the old deterministic project binding. For rollback,
stop the replacement and deliberately resume `--config "$OLD_CONFIG"`. This
does not roll back project edits. Use separate checkouts if both environments
must run concurrently, especially with private labeling.

**Replace a plain-Podman guest in its current binding:** this requires saved
`container.engine: "podman"`. After reviewing what will be lost, use the existing
destructive workflow:

```sh
dungeon down
dungeon destroy                                  # explicit name confirmation
dungeon config --edit --selinux-isolation disabled # review/approve after destruction
dungeon up
```

Destroy permanently loses that guest's login, conversations, sessions and
guest-only files; it retains the project and private configuration. There is no
automatic credential/session migration. The edit is permitted only after the
runtime binding is retired. Historical `engine: "auto"` and OpenShell/Docker
bindings should use separate initialization: the editor does not change engine,
service or runtime identity.
Selecting plain Podman instead of OpenShell **loses OpenShell's hard policy**,
which must be an explicit tradeoff, never an automatic fallback.

## Machine callers

Use the [machine schema-1 contract](machine.md) for deterministic lifecycle,
workload byte streaming and explicitly approved whole-project transfer. It shares
this configuration and Runtime; it never prompts or initializes a missing binding
implicitly. `--config` and `resolve --project` cannot be combined. `init --yes`
writes the explicitly selected private directory; arbitrary directories require
later `--config`. Machine initialization defaults to copy; new human CLI
bindings default to reviewed live transfer. Remote host execution is unsupported.

## Read-only diagnostics

```sh
dungeon doctor
dungeon doctor --json
dungeon --config "$CONFIG" doctor --json
```

Doctor selects only an explicitly supplied configuration or an already existing
private binding for the current directory. Missing binding is informational and
does not prompt or create directories. Invalid selected config/policy is
blocking, but does not hide independent machine checks. Doctor observes selected snapshot validity but never stages, mounts or executes imports.

Diagnostic config/policy reads require a private user-owned configuration
directory and private user-owned regular files (no symlink, FIFO or hardlink).
Linux descriptor-relative `O_NOFOLLOW|O_NONBLOCK` opens, descriptor metadata and
bounded bytes feed the existing strict parser/validator; doctor does not reopen
the paths after a safety preflight. This is a diagnostic-only read restriction,
not a change to other commands' configuration-loading contract.

Without a binding, doctor follows saved setup defaults, otherwise normal runtime
discovery. For plain bindings it checks local native service readiness and, when
bound, recorded service/container identity and configuration. Its JSON
adds `container` instead of `supported_openshell`. Explicit `--runtime container`
or `--runtime openshell` requests that runtime's diagnostics, even when the current
project uses the other runtime. In that case only machine prerequisites are
queried, not the other runtime's sandbox; the binding is never changed.

The OpenShell diagnostic runtime boundary is Linux, OpenShell **0.0.116** and
rootless Podman. Other platforms report unsupported without invoking runtime
tools. Checks cover pinned CLI, rootless info/API socket readiness, local images,
`dungeon-local` registration, container, bridge network and gateway/driver health.
Queries never pull/install, register/select, start/stop, create a sandbox, exec,
upload, change policy or migrate a gateway. Only an existing default rootless
Podman store with an existing nonempty user-owned regular `db.sql` marker and
without a custom user `storage.conf` is queried. Missing, empty, legacy or custom
storage remains unknown rather than being initialized. Marker metadata is
checked; engine database contents are never read. A missing OpenShell
registration directory is not created.
Native tools may use their existing engine locks/caches; read-only here means no
Dungeon configuration/resource/lifecycle mutation, not syscall-level immutability.

Each query has a five-second deadline, 256 KiB stdout limit, discarded stderr,
null stdin and a cleared, narrowed HOME/XDG/locale/PATH environment. Executables
inside the current or selected project are refused, including symlink targets.
Every subprocess PATH also excludes both projects and canonical symlink-directory
aliases, so trusted runtime binaries cannot resolve helpers from those projects.
Query leaders are observed with `WNOWAIT`; their process-group identity remains
reserved until group teardown and reap, even if a descendant retains stdout.
Malformed/oversized/timed-out output becomes unknown/incompatible; raw output,
errors, provider values, certificates, passwords and environment dumps are never
printed. Findings contain fixed safe text and remediation links, not commands
executed on the operator's behalf.

Live findings distinguish `disabled-but-healthy`, `enabled-compatible`,
`unknown-incompatible`, and `requested-but-unavailable`. `keep_id_mapping` is
separate: it refers to **Podman driver** `userns = "keep-id:uid=998,gid=998"`,
not the gateway container's own user namespace. Ordinary `keep-id` is not enough.
Only the recognized Dungeon-owned local gateway config/container/image can
provide a configuration observation. This deliberately accepts the exact setup
config, its bind-enabled variant, and an optional exact driver userns line;
other TOML layouts/settings remain unknown. A config newer than the running
container is unknown, not assumed active. Local capability also remains unknown
unless the container reports exactly one matching private
driver-data `XDG_DATA_HOME` assignment and the identity-mounted path required by
the recorded live gate. Missing, wrong or duplicate assignments do not establish
compatibility. No complete environment values are returned by inspection.
Dedicated/foreign/remote gateways
remain unknown without an independently supported inspection contract. No local
file can establish a remote setting. These states are prerequisite observations,
not proof that a live bind works, that an agent can write it, or that containment
is enforced. Doctor does not promote live mode or enable it.

JSON schema **1** contains `schema`, `supported_openshell`, `read_only`,
`containment_verified` (always false), `exit_code`, and `checks`. Each check has
`check` (stable identifier), `state`, `blocking`, `detail`, `remediation`, and
`reference`. States also include `missing`, `healthy`, `incompatible`, `partial`,
`unknown`, `unsupported`, `blocked`, and `recorded-not-verified`. Exit 0 means no
blocking finding; exit 1 means at least one blocking prerequisite/configuration
finding. Missing binding and recorded integration gates alone are nonblocking;
requested live without recognized capability/mapping is blocking. An unsupported
foreign gateway observation alone is informational, but missing local machine
prerequisites can still block. CLI usage errors retain normal CLI exit semantics.

Claude account, matched native-client, nested Codex sandbox and editor gates are
reported as **recorded-not-verified**. Doctor performs no login, auth database
inspection, AI task, guest probe or native-client compatibility test. Consult
[validation](validation.md) for the exact recorded combinations and remaining
gates.

## Environment configuration

### Persisted OpenShell contract (development checkpoint)

Configurations without `openshell_contract` retain their historical 0.0.116
identity; plain-container serialization and fingerprints are unchanged. The only
recognized explicit value is `"dungeon-openshell-v1"`, a Dungeon contract identity,
not an installed OpenShell version. It changes the fingerprint and is invalid
with `container`. Unknown values and explicit null are rejected. Loading or
editing an existing configuration never infers or adds this marker.

The modern port is **not enabled**: initialization still writes the current
legacy contract. Explicitly marked configurations can be inspected with offline
config/plan/list/resolve, but runtime construction refuses before native discovery;
doctor reports the contract as blocking. Do not add the marker to convert a bound
guest. Keep legacy data and its matching old Dungeon/OpenShell installation for
recovery; a new contract will require separate initialization, not migration.

The gateway setup description below applies to `setup --runtime openshell`.
Plain setup discovers a service and saves defaults as described above.

Dungeon keeps one private directory per environment and never discovers configuration or policy from a repository. For normal interactive use, `dungeon` resolves the current directory, or an explicit positional project path, to a deterministic private binding under `${XDG_CONFIG_HOME:-$HOME/.config}/dungeon/projects/<project-key>`. Explicit `--config PATH` remains the authoritative automation/recovery surface and is never silently replaced by project resolution.

`dungeon setup` needs no project configuration. On Linux it uses gateway `dungeon-local`, workspace `default`, port 17670, and rootless Podman. The gateway container's config, generated mTLS/JWT keys, database, and private OpenShell driver data live in `${XDG_STATE_HOME:-$HOME/.local/state}/dungeon/local-setup` (private host state). The `driver-data` directory is mounted at the identical absolute path inside the trusted gateway and supplied as `XDG_DATA_HOME`; OpenShell 0.0.116 may later give a supervisor binary from that directory back to host Podman as a bind source when sandbox user namespaces require extraction. This path is gateway-only and is never mounted into the sandbox as Dungeon project authority. OpenShell owns its gateway registration and mTLS client material in `${XDG_CONFIG_HOME:-$HOME/.config}/openshell/gateways/dungeon-local`; Podman owns the `dungeon-local` network and `openshell-gateway-dungeon-local` container. Neither stores Dungeon project policy. A conflicting or partial installation requires explicit operator inspection; setup does not overwrite it.

### Initialize and customize

```sh
cd my-project
dungeon init
dungeon config
dungeon plan
```

`dungeon` reviews a new project's agent, image/access and optional OpenCode copy,
asks for one scope confirmation, then saves and launches. `init` uses the same
review but saves without starting. Explicit flags skip the corresponding choices;
`--yes` suppresses all prompts. No harness is assumed or inferred from installed
tools. Imports stay off unless selected explicitly. Optional snapshots are staged
before the final review and saved with the configuration; ordinary initialization
does not contact a runtime or upload the project. Override values with flags.

Successful offline `init` explicitly reports **configuration saved; runtime
readiness not checked**. It does not probe dependencies, including with `--yes`.
Use `dungeon setup` if needed, then `dungeon` (or explicit `run` without a terminal).
For a custom initialization directory, launch with `dungeon --config PATH run`.

Explicit `init` and implicit first use resolve the same defaults; flags override
only the selected values. Headless initialization never adds host imports without
`--harness-config`; the interactive copy question defaults to no.

| Flag | Default |
| --- | --- |
| `--project PATH` | Current directory, canonicalized |
| `--directory PATH` | Deterministic private binding for the selected project |
| `--name NAME` | Project-derived name plus path hash, at most 19 characters |
| `--gateway NAME` | `dungeon-local` |
| `--workspace NAME` | `default` |
| `--agent opencode\|claude\|codex` | Ask once for this project; required without a terminal |
| `--image OCI_REFERENCE` | Saved setup image, otherwise upstream base:latest |
| `--project-transfer copy\|live` | `live` for new human CLI bindings |
| `--provider NAME` (repeatable) | No providers; names refer to existing OpenShell providers |
| `--harness-config disabled\|copy\|read-only` | `disabled`; reviewed copy is the normal opt-in, original-source mounts are advanced |
| `--yes` | Off; explicitly approve saving without a terminal |

`--non-interactive` is an alias for `--yes`, not a harness choice. For automation,
use `dungeon init --yes --agent opencode|claude|codex`. The optional
[reviewed local image](../images/agent/README.md) must be built explicitly.
`dungeon versions --check` checks the official stable tag read-only. Missing
registry images are pulled on first use; no tool installer or policy expansion is added.

Without `--directory`, `init --project PATH` creates the same binding that later
commands resolve from that project. An explicit directory is never scanned or
adopted as a project binding; use `--config PATH` afterward. Existing directories
are never overwritten, even with `--yes`. Invalid names, images, provider lists
and project-contained config destinations are rejected before any files are
created. Existing path ancestors are resolved before this scope check; traversal
through missing directories is refused. This is not protection against concurrent
host path replacement.

`dungeon config` prints JSON with resolved values and the config/policy paths.
`dungeon config --path` prints only the config pathname for scripts. Both require
an existing config, never initialize one and never contact OpenShell. They do not
print provider credentials. `plan` also requires an existing config and never
initializes a missing binding. These are human CLI conveniences; machine callers
should use the [versioned machine contract](machine.md).

`dungeon config --edit` guides changes to the agent, image, OpenShell live/copy
project access and optional OpenCode snapshot for an **uncreated** environment.
It preserves project/runtime/service identity and policy. Other validated schema
options remain available through `init` flags and private JSON; there is no new
configuration format or external editor command. Headless examples:

```sh
dungeon config --edit --yes --image ghcr.io/example/agent:1.2.3
dungeon config --edit --yes --harness-config copy --exclude-provider-auth
```

Explicit import changes recapture/review a snapshot in that operation. Unrelated
edits keep the selected snapshot without reopening sources. Any runtime marker
(including stopped, invalid, directory or dangling state) refuses edits; use
separate initialization to preserve existing guests. Edits share the environment
admission/import locks with creation, recheck configuration/policy and publish
the validated configuration atomically. Cancellation leaves the saved config
unchanged. Interrupted/hard-killed snapshot review can leave a private temporary
`harness-review-*` directory under an existing configuration ancestor; inspect
such copies deliberately, especially when credential-inclusive.

Edit `dungeon.json` and adjacent `policy.json` before creating a sandbox. Changes
to a bound configuration or policy do not automatically recreate the environment:
identity/drift checks refuse. Initialize a separately managed environment for
different authority, rather than editing `runtime.json` to bypass those checks.

### Local setup modes

| State | `setup` (or explicit `--enable-live`) | `setup --copy-only` |
| --- | --- | --- |
| Fresh, prerequisites established | Create bind-capable gateway | Create copy-only gateway |
| Exact running copy gateway | Refuse; no automatic migration | Verify unchanged |
| Exact running live gateway | Verify unchanged | Verify unchanged, no downgrade |
| Stopped, unknown, foreign, partial or legacy layout | Refuse, no start/repair/adoption | Refuse, no start/repair/adoption |

Add `--dry-run` for bounded read-only preflight and the capability diff. Missing
prerequisites block; no directories, certificates, registrations, network,
container or setup lock are created. Native inventory can use existing engine
locks/caches. Missing/empty/custom default storage is not queried or initialized.
Setup never pulls images or enables the API service.

Live adds these **Podman driver** settings, using the pinned upstream key
`userns`, not `userns_mode`:

```toml
enable_bind_mounts = true
userns = "keep-id:uid=998,gid=998"
```

Gateway/certificate generation retains plain `keep-id`; sandbox mapping is a
separate setting. This enables a trusted driver ceiling only. A new CLI binding
selects `project_transfer: live` after review; legacy omitted fields still mean
copy. Setup creates no project mount, changes no policy and converts no binding.
Explicit `--project-transfer copy` remains available.

Setup recognizes only its exact generated copy/live configuration and pinned
image, effective environment (including image defaults), gateway user/mappings,
command, security settings, network/loopback bindings and complete mount set
(source, destination and read mode). Extra/duplicate assignments or mounts,
partial bind/mapping settings and legacy non-identity driver-data are refused.
Local paths must be normalized, symlink-free and outside projects. Private
directory descriptors and bounded nonblocking regular-file reads refuse FIFO,
symlink, hardlink and unsafe-permission configuration. Native public certificates
may be 0644 inside private directories; keys and copied client material remain
private. Existing state is never recursively chmodded/chowned. Raw query output,
environment values and stderr are not printed.

Fresh creators serialize with a private `dungeon/setup.lock` under the state
root, recheck resource absence and create files exclusively. Native mutations
have bounded deadlines and are not blindly retried. Failure or interrupt may
leave partial new state requiring inspection; no automatic destructive rollback
or partial-state adoption is provided.

Copy-to-live migration needs separately proven maintenance/concurrency and
interruption recovery preserving registration, TLS, database, driver data,
sandbox IDs and volumes. A Dungeon lock cannot exclude other OpenShell clients.
This slice does not enumerate/drain workloads or stop/restart/remove an existing
gateway. Do not remove existing state merely to make plain `setup` succeed.

The fresh plain/flagged CLI and verification paths have synthetic coverage and
one separate disposable Fedora CoreOS 44/Podman 5.8.4 native record, including
gateway health, native certificate/database access and UID 998 workspace writes.
See [the exact setup gate](validation.md#issue-24-experimental-fresh-setup).
This is not migration or broader platform attestation. The new default still
needs validation on the actual host/image/agent combination.

`dungeon.json` schema 2:

```json
{
  "schema": 2,
  "name": "demo",
  "gateway": "dungeon-local",
  "workspace": "default",
  "project": "/home/user/projects/demo",
  "project_transfer": "live",
  "image": "localhost/dungeon-agent:0.0.3-opencode-2.2.7",
  "agent": "opencode",
  "providers": []
}
```

Schema 2 deliberately removes the old `policy` field. `policy.json` is always the adjacent policy file, so making its path configurable created an invalid state without adding capability. This pre-1.0 preview does not carry schema-1 compatibility code.

Names are lowercase DNS labels; sandbox `name` is limited to 19 characters by OpenShell 0.0.116. `project` must be an absolute project directory, not root/home, and Dungeon config must be outside it. `project_transfer` is the closed domain `copy` or `live`; omission preserves copy semantics and the same fingerprint as explicit `copy`. Selecting `live` changes environment identity. Providers are names, never secret values. Local image build paths and unqualified image names are rejected.

## Owned foreground execution

```sh
dungeon --config "$CONFIG" exec --owned -- opencode serve --hostname 127.0.0.1 --port 4096
```

`--owned` is explicit lifecycle assistance, not process containment or a
background-service manager. It requires a Linux host/guest, guest `/usr/bin/node`
with the built-in Node APIs used by the shim, and readable Linux `/proc`.
Missing primitives refuse execution; Dungeon installs nothing and changes no
policy. The reviewed image already supplies Node. This first slice is non-TTY,
rejects `--tty`, supplies null stdin, and requires an existing Ready binding;
it does not create/start a sandbox or upload files.

A fixed guest-only shim forwards argv without shell evaluation. Its live
session/group guardian keeps group identity reserved until final group KILL.
An outer guest wrapper receives the primary command status over private IPC,
reaps the guardian, verifies kernel process-group absence, and records completion in an exclusive ephemeral guest
`/tmp/dungeon-owned-<invocation>` directory. The workload inherits neither
control descriptors nor IPC. Secondary OpenShell exec requests STOP; it never
accepts a PID or process-group ID. Regular control files are opened nonblocking
without following symlinks, without truncation, and through a held directory
descriptor. Completion is read separately from workload output; successful
confirmation removes the control directory without recursive deletion.

Normal command exit (including nonzero) cleans up lingering group members and
returns that exit code. Host INT/TERM returns 130/143 only after confirmation.
The guardian sends TERM to its own group, then KILL after one second; it remains
the live leader through the final signal.
External/OOM guardian death alone never confirms cleanup: the outer wrapper
requires an `ESRCH` result from a signal-zero group existence query within two
seconds. It never signals a reaped guardian's group. Surviving members retain
the group ID; ID reuse can cause conservative refusal, not hide those members.
Unreaped zombies can likewise cause unconfirmed cleanup, even if no work runs.
Host transports run in separate groups
and are killed/reaped without signalling a recycled host PID. Identity/policy
are checked before launch and cleanup against the original binding. Cleanup and
each prelaunch identity check are bounded to ten seconds. Transport failure,
invalid/missing completion or identity drift produces `owned cleanup unconfirmed`
and nonzero exit; temporary state and guest work may remain for inspection.
A failed primary transport remains an error even when INT/TERM is also pending;
130/143 require both confirmed guest cleanup and a valid primary transport exit.

There is no guarantee after abrupt host SIGKILL or total transport loss, no
protection against same-UID guest sabotage, and no cleanup guarantee for processes
that escape the group (for example daemonizing/`setsid` descendants). Do not use
`--owned` around vendor background-service start commands or infer ownership
from `/api/info` PID. Forced KILL can affect application durability; Dungeon never
deletes project/session state. No password/credential store or persistent PID
registry is added. Ordinary `exec`/`run` retain native transport semantics;
interrupting an independently launched `forward` stops its listener only and
leaves the service running.

## Owned interactive SSH

```sh
dungeon --config "$CONFIG" ssh --owned -- nvim /sandbox/project/file.txt
```

This explicit Linux-only command requires a real foreground host terminal on
stdin/stdout/stderr, host OpenSSH outside the selected project, guest
`/usr/bin/node` and Linux `/proc`, and an existing Ready binding. It does not
create/start/upload, install tools, change policy, or offer arbitrary SSH options.
The command starts in `/sandbox/project`. Arguments remain data, including quotes
and newlines; only fixed guest code is executed. Do not use this mode for daemon
launchers or job-control shells whose children leave the invocation group.

Dungeon checks the exact OpenShell 0.0.116 SSH template before using a temporary
private 0600 `-F` configuration. Unexpected directives/template drift refuse
execution. Native none-auth SSH goes through the trusted OpenShell mTLS proxy;
upstream host-key checking/storage remain disabled. Host identity files, agent,
password/key authentication, forwarding, multiplexing, local commands and SSH
escape sequences are disabled. No `~/.ssh` modification or credentials copying
occurs. The narrowed Runtime environment supplies existing OpenShell registration
paths; it does not copy host HOME/XDG contents into the guest.

Native SSH owns terminal input, raw mode and resizing. Typed Ctrl-C retains the
application's terminal semantics: it can cancel a Neovim command without shutting
down the guardian. Explicit host HUP/INT/TERM requests STOP instead. Native SSH
suspension is unsupported: observed STOP/CONT is a sticky transport error.

A foreground guest guardian retains the native controlling terminal and launches
the application in its own group, without control/IPC descriptors. A detached
silent invocation observer exclusively creates the same ephemeral control files,
acknowledges startup and observes final kernel group absence. Startup and status
acknowledgements are bounded; failure enters guardian shutdown. A HUP/TERM fault
during a pending normal acknowledgement sends a new sticky-fault revision; an
older acknowledgement cannot authorize normal completion. Only the still-live
guardian sends group TERM then KILL after one second. The observer never authorizes
signalling based on a receipt/PID and never signals the guardian's former group.

The strict receipt has exactly `token`, `clean`, `stopped`, `fault`, `status`.
`status` is explicitly null or exactly `{code, signal, spawn_error}`: observed
0–255 code, recognized Linux signal, or acknowledged spawn error, never a guessed
application exit. Unknown/duplicate fields, inconsistent combinations and invalid
types refuse confirmation. Normal exit returns the observed application status;
spawn failure returns 127. Confirmed explicit host signals return 129/130/143 as
host policy, even if application status is absent. Null status without a host
interrupt is an error. Upstream SSH reports the guardian's final group KILL as
exit 1; only that expected primary result plus a valid receipt permits success.
Failed/signalled/stopped/continued transport, guardian faults and failed terminal
restoration remain errors, regardless of a pending host signal or cleanup receipt.
The host makes its final status/signal decision after private transport teardown
and terminal restoration, while signal handlers remain active. A late interrupt
without acknowledged STOP is an error, not a swallowed normal exit.

Ready identity/policy checks precede launch and cleanup. Startup readiness and
cleanup each have a ten-second budget. Lost cleanup transport or drift returns
bounded unconfirmed error and can leave guest work/controls for inspection.
Detected terminal hangup also requests cleanup; a physically vanished terminal
cannot be restored and remains an error. Handlers stay active through host private
group teardown/reap and terminal restoration. Host SIGKILL, total transport loss,
group escape, same-UID sabotage and unreaped zombies retain the earlier ownership
limits. Saved project/editor state is preserved, but forced KILL can lose unsaved
buffers. No whole-sandbox stop is used for invocation cleanup. Ordinary
`exec --owned`, `exec`, `run`, `forward`, `ssh-config` and `code` are unchanged.

## Native policy

`policy.json` is the single editable OpenShell policy input. `dungeon init` generates one starter development policy. Additional named profiles are deferred until live validation establishes real scenario-specific semantics.

The starter policy requires Landlock `hard_requirement`, the non-root sandbox account, read-only system paths, writable guest `/sandbox` and `/tmp`, model endpoints, `platform.claude.com:443` for Claude Code authentication, common development package endpoints, GitHub, and VS Code endpoints.

Dungeon does not widen policy automatically. Inspected REST/TLS endpoints must use `enforcement: enforce`.

Review `plan` before `up`. `runtime.json` is Dungeon-owned identity bookkeeping and must not be edited to bypass mismatch checks.

## Private project binding

Direct launch accepts an optional project path:

```sh
dungeon
dungeon ../other-project
```

Omitting the path uses the current directory. Dungeon canonicalizes that path,
rejects filesystem root/home scope, derives a stable private project key, and
resolves only the matching Dungeon-owned config directory. It does not scan the
repository or other config directories.

If no private binding exists, direct launch, `run`, `attach`, `up`, or `create`
may initialize one only in an interactive terminal. An explicit `run AGENT`
supplies the harness choice; `attach` supplies OpenCode. Otherwise Dungeon asks.
Before writing files,
Dungeon shows the canonical project, private config path, transfer mode,
gateway, image, and default agent and requires one confirmation. Use `init`
first to customize those defaults, or `init --yes --agent AGENT` for explicit noninteractive
configuration writing. `plan` and `config` never create a binding. The generated
binding starts in reviewed `live` mode; choose `--project-transfer copy` for
upload/export. Existing bindings and machine initialization keep their contracts.

Bare `dungeon` is interactive-only for all three harnesses. It launches the same
guest CLI as `dungeon run`, creating/resuming as needed; no host harness client
is required. `dungeon run -- --help` passes native flags to the configured
harness; `dungeon run codex --version` overrides the harness for this invocation
without changing an existing binding's default. Use explicit `run` for
noninteractive work. Host OpenCode attachment is only `dungeon attach`.

Omitting the harness name accepts leading native flags only. For a native
subcommand or positional argument, name the harness, for example
`dungeon run codex exec PROMPT`. `--` stops Dungeon option parsing; it does not
turn an unknown first positional value into a configured-harness argument.
One optional `--` immediately after an explicit harness is also consumed by
Dungeon: `dungeon run codex -- --version` passes `--version` to Codex. Later
separators remain native arguments, as in `dungeon run codex -- exec -- VALUE`.

A moved or renamed project gets a different private project key and is never
silently rebound. The old explicit config remains usable through `--config`
for inspection or recovery. A partial or mismatched private binding fails
closed rather than being guessed or overwritten. Private binding directories
use the existing Dungeon 0700 directory and 0600 file creation rules.

Subcommands without `--config` resolve the current directory's private
binding. The positional project path is intentionally the direct-launch surface;
for a subcommand against another project, run it from that directory or use the
explicit config.

`dungeon list` reads only the deterministic private project-binding directory,
scoped to the current directory and its descendants (path components, not a
string prefix). `dungeon list -a` or `--all` shows all private bindings regardless
of directory. Both emit JSON with `configured`, `bound` (recorded sandbox ID),
or `invalid` entries and never contact OpenShell, start a gateway, or prove a
sandbox's current phase. They do not discover OpenShell sandboxes without
bindings or explicit custom config directories. Missing projects remain visible
by recorded path when in scope or with `-a`; invalid entries without a recorded
project appear in `-a` (or when their key matches the current directory) for
manual inspection, not automatic adoption.

`dungeon destroy` (or `--config PATH destroy`) is the separate, irreversible
disposal operation for a bound, **Stopped** sandbox. It checks the recorded ID,
configuration label and workspace with OpenShell, asks for the exact sandbox name
or requires `--yes`, then holds the environment transfer lock and checks again
just before deleting by name. It then removes only `runtime.json` and `baseline.json`,
keeping private configuration, policy, approved imports, and lock files. Export
guest edits first in copy mode. A delete failure keeps the binding; an
interruption after OpenShell deletion but before local retirement may leave a
stale binding requiring manual inspection. No automatic orphan cleanup, gateway
removal, or rollback is attempted. External OpenShell clients are outside
Dungeon's local lock: name-based deletion cannot exclude their replacement race.


Run `up` before using arbitrary tools: `exec -- COMMAND ARG...` executes at
`/sandbox/project` in an already Ready sandbox; `shell` opens Bash there.
Image selection owns tool availability; Dungeon never falls back to host execution.
`run` supports OpenCode, Claude and Codex and can resume a stopped bound sandbox.
For a separately managed environment, use the same explicit config for lifecycle
commands: `dungeon --config PATH up`, `run opencode`, and `down`.

In `copy` mode, first `up` creates the sandbox and uploads the configured
project once. The fresh winner publishes `initial_upload_pending: true` with
its runtime identity before upload; new work and attachment refuse until upload,
verification and baseline completion clear it. Subsequent `up` resumes without uploading, and does nothing if
the sandbox is already Ready. `run` starts a stopped sandbox already bound to
this config without uploading. `down` stops but preserves guest state. To
intentionally refresh/recover the guest project, use
`dungeon --config PATH upload --yes`; it overwrites the guest copy and may
discard guest-side changes. Failed/interrupted first upload stays pending:
inspect the guest, use explicit `start` if stopped, then approve `upload --yes`.
Neither `up` nor `create` retries the upload; `run` cannot autostart pending work.
Status, stop and existing owned cleanup remain available. Explicit `create` and
legacy state without the field mean false, even without a baseline; live never
sets the flag. False is not proof that an export baseline exists. A completion
directory-sync failure reports persistence unconfirmed: false may already be
visible, so inspect rather than assuming rollback or automatic retry.
To return changes, use
`dungeon --config PATH export` only while the bound OpenShell 0.0.116 sandbox
is Ready. Dungeon downloads/stages the complete guest tree, prints a
deterministic summary, and waits for typed `yes`; `--yes` explicitly approves
without the prompt. Host-only files are preserved and three-way conflicts or
special entries are refused. It applies regular contents, directories, and the
Unix executable bit only. On failed apply, affected host files have private
adjacent backups for manual recovery.

Copy upload/export hold nonwaiting native locks across the whole transfer,
review/approval, apply and baseline update. A busy operation refuses promptly;
retry explicitly. One `transfer.lock` lives beside the authoritative config;
the exact canonical project key also selects a lock under
`${XDG_CONFIG_HOME:-$HOME/.config}/dungeon/transfer-locks/`, not a project binding.
The latter serializes different explicit config paths for the same project
under the same HOME/XDG authority without creating an incomplete binding.
These paths stay outside the project; enclosing private directories must be
user-owned 0700 and lock/config/policy files user-owned regular 0600 files with
one link. Unsafe existing state refuses without adoption or permission repair.
Configuration and policy are reread through held private directories after
locking; changed authority requires an explicit retry. Create/up acquire the
environment admission lock before deciding whether creation is needed. Fresh
copy `up` adds project locking and preflight before creation and holds both
through upload/baseline completion; reuse never uploads and needs no host project.
Explicit `start` and `destroy` share the environment lock with `up`/create so a
Dungeon start cannot race the final stopped check before deletion. Import
stage/create locks remain separate; other work, stop, and external OpenShell
clients are not generally serialized by this lock.

Prepared `dungeon-recovery-*` material is kept before the first host mutation,
including on unwind or INT/TERM. Both upload and export refuse matching
unfinished recovery. `RECOVER.txt` starts with a strict ASCII JSON project
identity, followed by escaped change names and manual instructions. Unknown,
legacy, missing or unsafe markers conservatively block other projects sharing
the parent too. Inspect the host, `old/`, remaining `new/` files and baseline;
restore deliberately and remove the reviewed recovery directory before retry.
Scanning permits at most 4096 parent entries and bounded 1 MiB private markers;
symlinks, hardlinks and special markers are never followed/read as authority.

The baseline stays old during host apply, but its replacement starts after all
host changes finish and can precede the success message. A failed parent sync
reports persistence unconfirmed, not an unchanged baseline. Recovery is removed
only after apply and baseline persistence succeed; cleanup failure explicitly
reports committed host/baseline state with manual cleanup required. There is no
atomic transaction, automatic rollback or power-loss guarantee. Locks do not
cover nested overlapping projects, different HOME/XDG authorities, project
moves, external host editors, guest writers or separate native OpenShell
transfers (including a transport surviving an interrupted uploader). Copy transfer
requires Unix private-file protections; native Windows refuses it. Linux process/filesystem
tests do not establish macOS durability or other-platform runtime support.

`live` is the reviewed default for new CLI bindings, validated only on the recorded
Linux/OpenShell/Podman combinations. First `up` derives one
Podman bind request from the canonical configured project to
`/sandbox/project`, read-write, with the OpenShell 0.0.116
`selinux_label = "private"` candidate, and performs no upload. Resume/start
reuses the same sandbox without upload. `upload` and `export` refuse before
contacting OpenShell. Dungeon does not accept raw driver JSON or arbitrary
mount lists.

The live candidate requires trusted gateway configuration with
`enable_bind_mounts = true` and
`userns = "keep-id:uid=998,gid=998"`. Those are Podman driver settings, not
`policy.json` capability. The 2026-10-01 Fedora/OpenShell/Podman record is in
[validation](validation.md); it does not certify the new default on other hosts.
Existing configs without an explicit transfer field remain `copy`. A copy-only
`dungeon-local` is not migrated automatically, and no host chmod/chown workaround
is part of the design. Use `init --project-transfer copy` there or explicitly
provision a fresh bind-capable gateway after resolving its old state.

The three-way baseline is `baseline.json` in the private config directory,
bound to the config fingerprint and sandbox ID. It stores only pre-upload host
entries that exactly match post-upload guest entries (type, file hash, and Unix
executable bit). Filtered paths left stale in the guest and guest edits during
upload are not claimed as common state. An older config without a
baseline is refused: manually download and recover the guest project with
OpenShell, inspect it, then run `upload --yes` explicitly to create a new
baseline. Dungeon does not guess or synthesize the missing baseline.


## Remote-first attachment

Keep UI/editor configuration on the host; run the agent, tools, credentials,
and sessions in the guest. A host editor can watch the configured checkout
directly when the reviewed project binding selects `live` on the validated local
Podman gateway. This is a local bind, not cross-machine file synchronization:
the source must exist on the gateway's Podman host. A remote gateway does not
make a laptop checkout live automatically. Copy mode remains available with
reviewed export.

Existing `code` and `ssh-config` use OpenShell's native remote attachment.
Run `up` first. VS Code Remote and each vendor's SSH/desktop integration need
their own validation; generic SSH does not establish support for Codex remote
mode or Claude Desktop. Editor configuration need not be imported just to use
these paths. Guest-installed extensions and tools still execute inside isolation.

For HTTP clients, `forward` uses OpenShell 0.0.116's gRPC service forwarding:

For OpenCode 2.1.2, the optional foreground path is explicit `dungeon attach`
from a bound project: it starts/resumes the sandbox, verifies matching
host/guest OpenCode versions, starts the guest's authenticated loopback server,
forwards to an available host-loopback port, checks unauthenticated denial and
authenticated guest version, then pauses for Enter before opening the host UI
so the startup details remain readable. Ctrl-C at that prompt cancels attachment
with the same service/forward cleanup. The generated
password is process-memory only and is never printed or placed on an argv. Exit
or Ctrl-C stops the owned service through its PTY and closes the forward while
preserving the sandbox. If shutdown cannot be verified, choose from a plain
text prompt to confirm stopping the sandbox or leave it running; no broad
process kill or project deletion. A crash or SIGKILL cannot guarantee cleanup:
inspect `dungeon status` and use `dungeon down` to stop the sandbox if needed.
`dungeon run opencode` still runs the guest TUI. The following manual steps
remain available for other clients and troubleshooting:

Dungeon preserves guest conversation history, but `attach` does not choose the
last conversation or reuse an independently running service. It starts its own
foreground service and requires matching host/guest OpenCode versions. New human
bindings can select host OpenCode config/plugins/themes and legacy auth as
described below; existing bindings are unchanged. Current database-backed host
authentication is not imported. The reviewed Neovim snapshot remains a separate,
explicit capability.

```sh
dungeon --config "$CONFIG" up

# Terminal 1: interactive foreground service in /sandbox/project
dungeon --config "$CONFIG" exec --tty -- opencode serve --hostname 127.0.0.1 --port 4096

# Terminal 2: forward only while needed
dungeon --config "$CONFIG" forward --port 4096 --local-port 14096
```

Both commands run in the foreground. `forward` accepts nonzero ports only;
`--local-port` defaults to `--port`. Both ends are fixed to `127.0.0.1`.
It verifies the existing Ready sandbox's identity and policy before delegating
to OpenShell, does not create/start a sandbox, and preserves OpenShell's exit
status. In a real terminal, Ctrl-C through `exec --tty` stopped the guest
server on the tested pair. Non-TTY process-group interruption did not guarantee
server cleanup and left it running. Ctrl-C in Terminal 2 stops only the forward,
not the guest server or sandbox; stop the server separately when finished. No background registry, host listener daemon,
SSH config mutation, container port publication, or policy widening is added.

OpenCode V2 generates and prints its own server password. Treat it as a secret;
do not put it in Dungeon config, logs shared with others, shell arguments, or
project files. The forwarded API grants control of the guest agent: trust the
client, keep service authentication enabled, and remember that host loopback
is reachable by other local users/processes. Dungeon does not store the password
or synchronize host agent credentials/configuration.

In a third host terminal, use the server password printed in Terminal 1.
OpenCode V2's native client reads `OPENCODE_PASSWORD` for remote Basic auth;
enter it without putting it in shell history or command arguments:

```sh
read -r -s -p 'Guest OpenCode server password: ' OPENCODE_PASSWORD
printf '\n'
OPENCODE_PASSWORD="$OPENCODE_PASSWORD" opencode --server http://127.0.0.1:14096
unset OPENCODE_PASSWORD
```

Do not supply `/sandbox/project` as a host positional directory: OpenCode tries
to `chdir` locally. With no directory argument, the tested TUI opened the
guest server's `/sandbox/project` location. This uses a native client setting,
not a new Dungeon password option or store ([V2 source](https://github.com/anomalyco/opencode/blob/v2.0.22/packages/cli/src/services/server-connection.ts)).

**Validated observation:** host OpenCode 2.0.22 authenticated to guest 2.0.14
(with a version warning), opened the remote TUI, and completed a native remote
AI read/edit/test task. The same session and exact message history survived
guest restart and resumed successfully. A real terminal Ctrl-C through
`exec --tty` stopped the guest server. By contrast, interrupting non-TTY host
Dungeon exec left the guest service running; interrupting `forward` stops only
the forward. Interactive TUI message submission remains unverified, and this
version pair is not a matched-version validation. See the
[recorded evidence](validation.md#remote-first-service-forwarding).

## Harness configuration (OpenCode first slice)

New bindings disable host configuration imports. Interactive first run offers an
optional reviewed private copy (default no), then approves it with the rest of
the environment. Explicit OpenCode
`init --agent opencode --harness-config read-only|copy` proposes host configuration
in the existing scope review. `init --yes --agent opencode` with that flag
explicitly approves the displayed scope; it still
creates no sandbox. Existing configs omitting `harness`, and machine initialization,
retain no harness import. Codex and Claude Code sharing follow separately.

### Known OpenCode import limitations (#47, #48)

Imports are optional and default off. Both issues remain open: the compatibility
check in #47 is not implemented, and #48 still needs a native OpenCode UI test.

- [#47](https://github.com/Dark-Roast-Cyber/dungeon/issues/47): a version mismatch
  is not a confirmed incompatibility and is not a refusal. Dungeon does not probe
  the selected image, run `opencode`, or rebuild an existing guest because versions
  differ. `dungeon versions` reports `selected_image_agent_version` as
  `unverified`. Reviewed recipe versions describe only the optional local image,
  not the selected image. When imports are enabled, plan states the same limit.
  Leave imports disabled, or select a deliberately validated image, when
  configuration compatibility matters. Version equality alone is still not proof
  of configuration or plugin compatibility.
- [#48](https://github.com/Dark-Roast-Cyber/dungeon/issues/48): a new
  plain-container selection that includes `config/cli.json` records
  `guest_preferences: ["cli.json"]`, omits that file from mounts, keeps the
  approved bytes in the copy snapshot, and seeds them once into guest-owned
  `/sandbox/.config/opencode/cli.json` if that path is absent. An existing guest
  regular file is never overwritten; symlinks and other file types refuse.
  The seed plan shows the source, destination and no-overwrite behavior. Copy-mode
  bytes are hash-checked and captured before native creation. Original-source mode
  copies the selected file as observed at first creation, not a reviewed snapshot.
  Nothing is written back to the host or snapshot. Docker and Podman share this
  implementation; only rootless Podman has native seed validation.
  Historical configs omit the field, keep the read-only `cli.json` mount, and
  keep the same fingerprint. Bound edits stay refused. An unbound reload or edit
  that rediscovers files may gain the field; that is a new selection, not guest
  migration.
  OpenShell does not seed. New OpenShell selections do not set
  `guest_preferences` and keep the read-only mount. A config that nevertheless
  has the field is refused before any OpenShell command, including version
  lookup. Reselect imports with `reload --yes` on an unbound environment, or
  initialize a separate binding. Never hand-edit a bound configuration to remove
  the field: it is part of the fingerprint.
  `--harness-exclude cli.json` and `--exclude-provider-auth` omit the file and
  leave `guest_preferences` empty. That remains the opt-out: no seed and no mount.

A disposable Podman guest passed filesystem-level atomic replacement and
stop/resume persistence, with unchanged host/snapshot contents and read-only static
imports. No native OpenCode side-panel action or configuration-compatibility probe
was run. See [validation](validation.md#opencode-import-preferences-47-48).
The selected Linux image needs `mktemp` and `ln -T` for private, atomic no-clobber
publication. A missing utility or failed seed leaves initialization pending for
explicit stop/destroy; it never reports the guest ready or retries on resume.

Any runtime marker refuses import/image edits. Do not make original sources or
approved snapshots writable, refresh over guest preferences, or hand-edit bound
config. Preserve an existing guest, or deliberately stop/destroy and review a new
binding/image/import selection. Destruction loses guest-only login, sessions and
files; it is not needed merely to acknowledge the limitation.

### Import choices and storage

| Choice | Behavior |
| --- | --- |
| `--harness-config read-only` | Read-only original-source binds without relabeling; new plain-container `cli.json` selections are instead copied once into guest-owned state at creation |
| `--harness-config copy` | Capture/review a private snapshot in the same initialization/edit approval; no separate reload; snapshot files are mounted read-only, except `cli.json` on a new plain-container selection, which is seeded once into guest-owned state |
| `--harness-config disabled` (default) | No harness mounts or source inventory |
| `--exclude-provider-auth` | Omit legacy auth and entire `opencode.json`, `opencode.jsonc`, `cli.json` files that may mix credentials with settings |
| `--harness-exclude PATH` (repeatable) | Omit an exact config-relative file/subtree, not a glob; legacy auth is controlled separately |

OpenCode sources use `${XDG_CONFIG_HOME:-$HOME/.config}/opencode` and legacy
`${XDG_DATA_HOME:-$HOME/.local/share}/opencode/auth.json`. Absolute XDG roots are
required. The private schema-2 `harness` declaration stores `agent: "opencode"`,
`mode`, `source`, `legacy_auth`, exclusions, selected `files` and optional copy
`snapshot`, and optional `guest_preferences`. Empty `guest_preferences` is
omitted, so historical fingerprints stay identical. The only accepted value is
`cli.json`. These fields enter existing runtime identity; changing a bound config
does not reconfigure its sandbox. No repository file grants import authority.

Selected config roots: `opencode.json`, `opencode.jsonc`, `cli.json`, `AGENTS.md`,
and `plugin(s)`, `themes`, `skill(s)`, `agent(s)`, `command(s)`, `tool(s)` subtrees.
Directories themselves are never mounted. Symlinks, hardlinks, special files and
unsafe ownership/permissions refuse selection. Exclusions and known secret/native
state names are skipped before opening files, including `.env`, `.env.*` and
names ending in `.env`. Limits: 32 directory levels, 8192 inventory entries,
4096 selected files, 4 MiB per file; copy captures at most 32 MiB with a 1 MiB
manifest. The combined serialized project/import mount request must also fit
48 KiB, checked before approval/capture and again before creation; this can
require fewer files than the inventory limit. Neither filenames nor these
checks identify every possible secret.

Guest config targets `/sandbox/.config/opencode`; legacy auth targets
`/sandbox/.local/share/opencode/auth.json`. Writable database/session/cache/state
remain guest-private. Host-only `file://` plugins, external skills, absolute paths,
environment references and commands are not rewritten or auto-mounted. npm plugin
resolution may need downloads under existing policy; Dungeon installs no plugins
and does not import host caches, `node_modules` or other local checkouts.

The selected image must precreate guest-owned writable config/data/state/cache
parents. The local image recipe does so after tool-verification cleanup and
checks UID/GID998, mode0700, empty native directories and actual writability.
Dungeon does not repair other images with a privileged runtime command.

**Credential-inclusive is not credential-isolated.** The guest can use/exfiltrate
visible credentials and execute plugin/config code. Auth exclusion omits whole
mixed JSON files rather than attempting to sanitize arbitrary JSONC or plugin
code; other selected content can still contain secrets. OpenCode 2.1.2 current
credentials live in its native database, which this feature never reads or shares.
Legacy `auth.json` visibility is not proof of usable guest authentication: the
fresh 2.1.2 native fixture returned an empty credential list despite a readable
file. It is not a way to mirror current host accounts. See the upstream
[migration](https://github.com/anomalyco/opencode/blob/v2.1.2/packages/core/src/database/migration/20260805200742_import_legacy_credentials.ts)
and [native roots](https://github.com/anomalyco/opencode/blob/v2.1.2/packages/util/src/global-roots.ts).

**Read-only auth may prevent login refresh, and snapshots may become stale.**
`reload` (typed `yes`, or `--yes`) reselects live filenames or captures/reviews a
new copy for an **unbound** environment. Any `runtime.json`, including stopped or
invalid state, refuses refresh before capture. It neither contacts OpenShell nor
restarts work, rotates guest tokens or writes host credentials. Active refresh
remains an open design question. Live in-place host edits can change visible
bytes; additions are not selected automatically, and atomic file replacement can
leave an old inode mounted. `plan` displays saved scope without reading/hashing
harness inputs, so it is not a live drift detector.

To change an enabled import selection before first creation, use
`dungeon reload --harness-config copy --yes` or
`dungeon reload --harness-config disabled --yes`. This reviews and saves the new
mode in the same operation, preserving source paths and exclusions; copy captures
its snapshot without a second reload. Omit `--yes` for interactive typed approval.
Missing approval in a headless call refuses before source inventory/capture.
Disabled/undeclared imports cannot be enabled through reload; use reviewed
`dungeon config --edit --harness-config copy` before creation instead.
`--harness-config` belongs to `init`, `config --edit` and `reload`, not
`run`; agent arguments after `--` remain native workload data.

Creation uses the existing exact recognized local bind-enabled UID998 gateway
check and shared import lock. No gateway migration occurs. Original files are
never SELinux-relabeled. Nonempty original-source selections conservatively
refuse **all enforcing SELinux hosts** before OpenShell contact, even if an
administrator has arranged custom compatible labels. Unreadable or malformed
enforcement state also refuses; absent `/sys/fs/selinux/enforce` or value `0`
allows the other preflight checks, not a claim of guest accessibility. The check
is not kernel attestation or a lock against enforcement changes. Choose an
explicit copy/disabled binding instead; there is no fallback or enforcement change.
Empty selections do not need this gate. Saving/reloading a live selection and
offline `plan` remain possible; starting new work is refused.
Interactive `run`, bare launch, `up`, `create` and OpenShell `attach` offer a
copy/disabled/cancel choice when this check fails for an unbound environment.
After the selection review and typed approval, the original command continues.
Cancel is the default. A bound environment gets separate-environment guidance
instead; no guest is destroyed or migrated. Noninteractive calls never prompt or
change mode automatically: use the explicit reload command above, then retry.
Missing/unsafe live files or changed snapshot contents
block new work, not identity-checked status/stop/owned cleanup. Read-only protects
mounted contents only, not writable guest ancestor paths or subsequent execution
identity. **Native acceptance remains incomplete:** the first native gate found
unreadable original sources and root-owned guest parents in the old image.
The corrected recipe/preflight passed a separate disposable native gate for
enforcing-host refusal and copy-mode config/plugin/state/resume. This validates
the rebuilt test image, not original-source runtime on a non-enforcing host.
Provider-auth reuse is still unestablished.
No existing image/binding is changed automatically. See the
[native gate](validation.md#authorized-native-gate-2026-10-22-blocked); token refresh
and host UI theme behavior remain unvalidated.

## Reviewed Neovim snapshots

Schema 2 now accepts an optional `imports` array in the same private `dungeon.json`. For the first Neovim case only, add an explicit directory source and the fixed destination:

```json
{"imports": [{"source": "/home/user/.config/nvim", "destination": "/sandbox/.config/nvim"}]}
```

Add the `imports` member to the existing config; the example omits its other required fields.

`plan` observes source drift and selected snapshot validity, prints escaped ordered hashes and separate guest-private Neovim state paths. It does not copy/execute files, contact OpenShell, or verify image-owned `nvim`. Declare zero or one import only. Sources must be specific absolute paths outside the project and private config; traversal and known credential/native-state paths are rejected. There is no project-local discovery.

Before first creation, capture and approve the actual staged bytes:

```sh
dungeon --config "$CONFIG" imports stage
# Automation: imports stage --yes explicitly approves the displayed captured snapshot.
dungeon --config "$CONFIG" plan
dungeon --config "$CONFIG" up
```

Stage shows file hashes, counts, ordered data diff, mount capability and limits, never file contents. Review/plan JSON uses ASCII escapes, including Unicode bidi/control characters, while preserving the actual names when parsed. Interactive approval requires typed `yes`; noninteractive approval requires `--yes`. Inspect all input yourself: these checks are **not a secret scanner**. Capture uses held no-follow/nonblocking descriptors and refuses symlinks, special files, hardlinks, foreign ownership, group/world-writable inputs and known credential/native-state names. Limits: 32 directory levels, 4096 entries, 4 MiB per file, 32 MiB total, 1 MiB manifest. Ordinary contents only; source modes, executable bits, ownership, ACLs, xattrs and timestamps are not preserved.

Approval publishes private `imports/<digest>/manifest.json` and `nvim/` adjacent to the config, and atomically adds `snapshot: "<lowercase SHA-256>"` to the declaration. The digest covers canonical source/destination/inventory metadata. Enclosing storage is user-owned 0700; captured directories 0500 and files 0400. Published digest directories are never overwritten or garbage-collected. Failed/interrupted staging or publication may leave a private review directory or unselected artifact for inspection; no automatic recovery or power-loss transaction is promised.

Creation requires the exact recognized existing local Dungeon gateway with bind capability and driver `keep-id:uid=998,gid=998`. Copy gateways, foreign/remote gateways and unknown extra authority refuse; no setup/migration is invoked. Copy projects still upload normally; live projects retain their sole writable project bind. One additional read-only private-SELinux snapshot bind initially targets `/sandbox/.config/nvim`; the original source is never mounted or relabeled. Lua executes only inside the guest under existing policy. Dungeon installs no plugins/tools, synchronizes no credentials, adds no guest environment variables and never widens policy. Imported Lua is executable code, not a promise that configuration itself cannot download or install guest content within existing authority.

**Contents-only contract:** the guest cannot alter the mounted snapshot through its read-only bind. Writable guest ancestors can be renamed and replacement `/sandbox/.config/nvim` created; subsequent Neovim execution is not guaranteed to use the approved snapshot. This observed limitation is not an immutable-pathname or trusted-execution guarantee.

Source edits/deletion/new symlinks do not change the selected digest, fingerprint or active mount. `plan` reports drift/unavailable-or-unsafe without refreshing. Stage refuses any existing `runtime.json`, even stopped or invalid: initialize a separate environment for refresh. Missing/tampered snapshots block new work/start/attachment; identity-checked status, stop and owned-command cleanup remain artifact-independent. Do not edit config/runtime identity to bypass drift. Neovim state/data/cache remain guest-private under HOME `/sandbox`.

The live read-write workspace transfer is implemented separately from imports. It is narrowly guarded to the canonical configured project and is the reviewed default for new CLI bindings; it does not change the import model or remove the copied upload/export automation path. The recorded OpenShell 0.0.116, rootless Podman 5.8.4, Fedora/SELinux gate is in [validation](validation.md). The default change is not general platform attestation.

The accepted capability model continues to extend this single authoritative configuration, not a parallel plugin configuration. General declarative fields for the remaining request categories are not added in this first slice (the Neovim requirement/state paths shown in plan are derived, and existing `providers` remains the named provider binding):

- `requirements`: binaries/tool versions expected from the reviewed image;
- `state`: guest-private writable locations;
- `network`: destinations a setup would like to use;
- `credentials`: named provider/credential requirements only; and
- `environment`: bounded guest-only variable assignments required to connect config and state.

Raw credentials, shell snippets, host commands, arbitrary lifecycle hooks, privileged mounts, and engine sockets are not valid setup declarations.

The resolved plan must show the requested data and capability diff before anything is applied. Missing network/provider authority does not cause automatic policy widening. Project content may request setup in a future model, but project-local requests are untrusted and cannot grant themselves access.

A Neovim import remains the first application target: copy only selected config into an enforceably read-only guest snapshot, keep Neovim data/state/cache guest-private, and treat Lua/editor configuration as guest-executable content. The Rust toolchain is supplied by the reviewed OCI image rather than installed from a host script; Cargo network or registry credentials remain explicit policy/provider concerns.
