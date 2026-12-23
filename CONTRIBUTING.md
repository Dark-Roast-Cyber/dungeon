# Contributing

Start with the [installation](README.md#install) and
[development checks](README.md#development). For ordinary bugs or feedback,
use the [issue tracker](https://github.com/Dark-Roast-Cyber/dungeon/issues) with
versions, reproduction steps and sanitized results. Do not post credentials,
personal session stores or sensitive security details in public issues.
Report suspected vulnerabilities through [SECURITY.md](SECURITY.md), not a public issue.

Dungeon is a Rust binary. Node 24 is needed only for the npm launcher and release
metadata tests. The CLI integration tests use a synthetic engine on `PATH`; they do
not need Podman or Docker and do not establish live container behavior.

Validate changes with:

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
node --test npm/launcher/test/platform.test.mjs npm/test/stage-packages.test.mjs scripts/check-release.test.mjs
node scripts/check-release.mjs
```

Changes to `image/` or engine arguments also need a live check on a real engine,
recorded in [validation](docs/validation.md). `scripts/live-check.sh podman|docker
[dungeon binary]` creates a throwaway guest, reads its effective settings back
and destroys it; CI runs it for both engines.

Keep changes independently reviewable. Include a concrete contract or failure mode
when proposing abstractions, new engines or broader mounts. Never commit real
credentials or personal session stores.
