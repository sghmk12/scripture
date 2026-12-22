# Scripture

> **Proof of concept.** The design is complete and tested against fake agents and a fake
> GitHub, but it hasn't been proven with a real agent end to end, and nothing is
> released yet. Try it, fork it, break it; don't rely on it for production work.

**Specification-first engineering.** Write object-oriented Markdown specs of your
systems. Scripture turns every committed change to them into a reviewed implementation
pull request, written by a coding agent.

> Today: you prompt an agent, it writes code, and docs come last (if at all).
> With Scripture: **specs are the interface, diffs are the prompts, and code is a reviewed,
> derived artifact.**

```
scripture/                        ← the sidecar: plain Markdown, renders on GitHub
  scripture.toml  scripture.lock
  README.md                       ← root system
  billing/
    README.md                     ← system "billing"
    invoice.md                    ← class  — extends/implements/uses other entities
    tax-calculator.md             ← utility
```

Edit `billing/invoice.md` → `scripture apply` (locally) or merge → CI opens
`scripture: implement billing/invoice` with the code, tests and an updated lock. Edit it
again before that PR merges, and the change **stacks onto the same PR**, so the whole
set lands in one merge.

- **Object-oriented docs.** One file per system, module, class, interface or utility.
  Folders give containment. `extends`, `implements` and `uses` give inheritance,
  contracts and dependencies, and drive impact analysis.
- **A sidecar, not a framework.** One native binary that works in any language's repo. It
  never touches build files or manifests. Delete `scripture/` and it's gone.
- **Deterministic sync.** A committed lock records which spec content the code
  implements. Re-running is always safe.
- **Change sets, not tickets.** Docs changed together are implemented together, in one
  PR. Follow-up edits stack onto it; unrelated edits get their own. `scripture sets`
  shows each set's merge status. Who reviews and merges (people, agents or both) is up
  to your repository.
- **Hardened agent runs.** The spec is read-only to agents (mechanically enforced). In CI
  the agent runs in a job without write credentials, and a separate publish job
  re-verifies everything.
- **A native desktop app.** Render and navigate the spec graph, follow links,
  backlinks, inheritance, diagnostics and pending changes. No browser.
- **Agent-agnostic.** Claude Code is first-class. Any CLI agent works via a command template.

## Quick start

```bash
# Install (from source today; release binaries via install.sh once v0.1.0 is tagged)
cargo install --git https://github.com/sghmk12/scripture scripture-cli --locked
cargo install --git https://github.com/sghmk12/scripture scripture-desktop --locked   # optional GUI

cd your-repo
scripture init                         # creates scripture/ (and nothing else)
scripture new class billing/invoice    # scaffold an entity (draft)
$EDITOR scripture/billing/invoice.md   # describe it; set `status: active`
scripture check                        # validate
scripture status                       # → added: billing/invoice
scripture apply                        # an agent implements it; verification runs; lock updated
scripture gui                          # browse the spec graph
```

Describing an **existing** codebase? Write specs with `scripture new <kind> <id>
--active`, then `scripture lock --all` to record them as already implemented. From then
on only *changes* produce agent work.

Read [Getting started](docs/guide/getting-started.md), then
[Writing good specs](docs/guide/writing-specs.md).

## In CI

`scripture init --github` writes workflows (actions pinned):

- `scripture-check.yml` validates specs on every PR. It needs no secrets and is safe for forks.
- `scripture.yml`, after spec changes land on `main`, runs **implement** (the agent, with
  read-only credentials) and then **publish** (a GitHub App token, no agent). Publish
  re-derives every decision and validates the agent's output before opening or updating
  one PR per change set (stacking follow-up edits onto it).

For a quick trial, `scripture init --github --mode eval` writes a single-job workflow
instead. See [CI setup](docs/guide/ci-setup.md). Read the
[threat model](docs/plan/09-security.md) before enabling agents on a repository with
valuable secrets.

## Commands

| Command | What it does |
|---------|--------------|
| `init [--github]` | Create the workspace (and workflows) |
| `new <kind> <id>` | Scaffold an entity from its kind's template |
| `check` | Validate (`--format text\|json\|github`, `--strict`) |
| `ls`, `show <id>`, `graph` | Inspect entities and relationships (`graph --format mermaid\|dot\|json`) |
| `status`, `diff` | Pending changes vs. the lock, with semantic diffs |
| `sets` | Change sets: their documents, implementation PR and merge status |
| `lock <id>… \| --all` | Record entities as implemented |
| `plan` | Print the exact agent prompt |
| `apply [--commit\|--pr]` | Implement pending changes with an agent |
| `reconcile`, `publish` | CI: converge implementation PRs on the spec |
| `gui` | Open the desktop app |

Exit codes: `0` ok · `1` problems found · `2` usage/config/environment · `3` agent
failed · `4` verification failed · `5` git/forge failure.

## How it's built

A Rust workspace:
[`scripture-core`](crates/scripture-core) (the spec model),
[`scripture-cli`](crates/scripture-cli) (`scripture`), and
[`scripture-desktop`](crates/scripture-desktop) (egui).

Scripture is specified in Scripture: the normative contracts and every component's
design live in [`scripture/`](scripture/README.md), and the plan, ADRs and staff reviews
are in [`docs/plan`](docs/plan/README.md).

## Status

**Proof of concept (v0.1, unreleased).** The local loop (`init` → `check` → `status` → `apply`), the
desktop viewer, and the two-phase CI reconcile are implemented and tested against
fake agents and a fake forge. No real agent run is part of CI. See
[milestones](docs/plan/12-milestones.md) and
`scripture ls --status draft` (yes, we track our own work in our spec).

## Contributing

PRs welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md) and [GOVERNANCE.md](GOVERNANCE.md):
behaviour changes start in the spec, and the maintainer reviews every merge.
Security issues: [SECURITY.md](SECURITY.md).

Licensed under [Apache-2.0](LICENSE).
