# Contributing to Scripture

Thanks for helping. This guide gets you from clone to merged PR. How decisions are
made is described in [GOVERNANCE.md](GOVERNANCE.md).

## Setup

```bash
# Rust stable (MSRV 1.95) via https://rustup.rs, plus git ≥ 2.38
git clone https://github.com/sghmk12/scripture && cd scripture
cargo test --workspace
cargo run -p scripture-cli -- check          # validate Scripture's own spec
cargo run -p scripture-desktop -- scripture  # open it in the desktop app
```

Linux desktop builds need the usual X11/Wayland development headers (see `ci.yml`).

## Where things are

| Path | What |
|------|------|
| `docs/plan/` | The implementation plan: vision, architecture, rationale, ADRs, reviews |
| `scripture/` | **The spec.** Normative contracts (`spec-format.md`, `sync-model.md`, `desktop/ux.md`) and one entity per component |
| `crates/scripture-core` | The spec model library |
| `crates/scripture-cli` | The `scripture` binary |
| `crates/scripture-desktop` | The native viewer |
| `examples/` | Sample repositories used by tests and guides |

To find the design of any piece of code, look for the entity whose `code:` globs
match it (`scripture ls`, or search `scripture/` for the path).

## Making a change

1. Behaviour changes start in the spec (see [GOVERNANCE.md](GOVERNANCE.md)): update
   the entity first.
2. Implement. Keep `scripture-core` free of network, agent and UI code.
3. Add tests next to the code. The desktop UI has image snapshots
   (`crates/scripture-desktop/tests/snapshots`); review changes to them deliberately.
4. Run the checks the PR template lists, then `cargo run -p scripture-cli -- lock <ids>`
   for the entities you implemented.
5. Open the PR. CI must be green, and the maintainer reviews it.

## Working in a fork

Everything in CI is free and needs no secrets, so it runs as-is on your fork and PR.
Tests use fake agents. To try a real one, install Claude Code and run
`scripts/e2e-agent.sh` with your own account; it makes up to four agent runs, capped
at $2 each. It is never run automatically.

## Style

- `cargo fmt`, and `cargo clippy --all-targets -- -D warnings`.
- Errors explain what went wrong and what to do next.
- New diagnostics get a new code (never reuse one) and an entry in
  `scripture/core/diagnostic.md`.

## Reporting security issues

Please don't open public issues for vulnerabilities. See [SECURITY.md](SECURITY.md).
