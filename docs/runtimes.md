# Plain containers vs. OpenShell

Use **plain containers** for local development with a live project directory.
Choose **OpenShell** when you need filesystem and network policy, copy/export,
named providers, or host clients such as VS Code Remote SSH.

| Capability | Plain containers | OpenShell |
| --- | --- | --- |
| Linux prerequisites | Rootless Podman or standard local Docker CE | OpenShell **0.0.116** CLI and compatible gateway, plus rootless Podman |
| Guest harnesses | OpenCode, Claude Code and Codex | Same |
| Interactive and headless commands | `run`, `exec`, `shell`; tools come from the image | Same |
| Project lifecycle | Per-project binding; `up`, `status`, `down`, `destroy`. Guest files, login and sessions survive stop/resume | Same |
| Live project files | Read/write at `/sandbox/project`; guest edits reach the host immediately | Same, with a bind-enabled gateway |
| Copy a project and review changes before writing them back | — | Copy mode with `upload` and reviewed `export` |
| Filesystem and outbound network policy | Engine isolation and ordinary bridge networking; Dungeon does not restrict egress | Hard Landlock and OpenShell process/network policy |
| [SELinux separation](security-controls.md#current-implementation-and-defaults) | Podman: disabled by default for new bindings, private selectable. Docker: private bind labeling | Private bind labeling |
| [Model authentication](integrations.md#authentication) | Sign in inside the guest, or configure a reachable inference gateway in the harness | Guest sign-in or a policy-allowed inference endpoint; also supports named OpenShell providers (`--provider`) |
| [Reviewed OpenCode configuration imports](configuration.md#harness-configuration-opencode-first-slice) | Opt-in; new selections can seed `cli.json` once into writable guest state | Opt-in read-only mounts on the supported local bind-enabled gateway |
| Terminal editors | Use an image-provided editor with `exec --tty`, or set `VISUAL`/`EDITOR` for OpenCode inside the guest | Same, plus `ssh --owned` for a guest editor with process cleanup |
| [Host clients and forwarding](integrations.md#host-opencode-attachment) | Use a host editor on a live project | Same for live projects, plus host OpenCode `attach`, SSH, VS Code Remote SSH and `forward` |
| [Machine interface](machine.md) | Schema 1 lifecycle JSON; ordinary `exec` returns native output | Lifecycle JSON, JSONL workload streaming and owned execution/SSH |

Both runtimes keep host authentication and session databases separate from
the guest. Docker daemon access is host-root-equivalent. See
[security controls](security-controls.md) and [validation results](validation.md)
for the limits and tested combinations.

## Select a runtime

Plain containers are the default for new interactive project bindings unless
`dungeon setup` saved OpenShell as the default. The image name does not select
the runtime: both use OCI images, including the default OpenShell Community base
image. `dungeon status` reports the runtime of an existing guest.

```sh
dungeon setup --runtime container --engine podman  # default for new projects
dungeon init --runtime openshell                   # select OpenShell for one new project
```

Setup does not switch existing bindings. See [the quick start](adoption.md#2-choose-the-runtime)
for prerequisites and OpenShell setup.
