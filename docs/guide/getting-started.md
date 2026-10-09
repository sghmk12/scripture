# Getting started

This takes about 15 minutes. You need `git` ≥ 2.38, and an agent: [Claude Code](https://code.claude.com)
(`npm install -g @anthropic-ai/claude-code`, signed in), or any CLI agent configured via
`agent.command`.

## 1. Install

```bash
cargo install --git https://github.com/sghmk12/scripture scripture-cli --locked
# optional desktop viewer
cargo install --git https://github.com/sghmk12/scripture scripture-desktop --locked
```

Release binaries (`install.sh`) arrive with the first tagged release.

## 2. Create the workspace

```bash
cd your-repo
scripture init
git add scripture && git commit -m "Add Scripture workspace"
```

`init` creates `scripture/scripture.toml`, `scripture.lock`, `.gitattributes` and a root
`README.md`, and nothing outside `scripture/`. Open `scripture/scripture.toml` and set
`[verify] commands` to your test command (e.g. `["npm test"]`). The agent is asked to
make these pass, and Scripture runs them after every agent run.

## 3. Describe something

```bash
scripture new class billing/invoice
```

Open `scripture/billing/invoice.md`, describe the class (responsibilities, interface,
behaviour, invariants, acceptance criteria), and change `status: draft` to `status:
active`. Link related entities with ordinary relative links, and declare typed relations
in the frontmatter:

```yaml
---
kind: class
status: active
uses: [tax-calculator]          # a sibling entity (bare names resolve like OO name lookup)
implements: [core/serializable] # absolute id
code: [src/billing/invoice.py]  # where it lives (a hint for the agent)
---
```

```bash
scripture check     # structural validation
scripture status    # → added: billing/invoice
scripture diff      # what the agent will be told
```

## 4. Implement it

```bash
scripture apply
```

Scripture snapshots the spec, runs the agent with the change plan, restores anything it
touched under `scripture/` (and protected paths like `.github/`), runs your verification
commands (with one fix attempt by default), and records the implementation in
`scripture.lock`. Review the result with your usual tools, then commit spec, code and
lock together. `apply --commit` or `apply --pr` do that for you.

## 5. Browse

```bash
scripture gui
```

## Onboarding an existing codebase

Specs about existing code describe what's already there, so don't let an agent rebuild
it:

1. Write specs for the area you're about to change, using `scripture new <kind> <id>
   --active` and `code:` globs pointing at the existing files.
2. `scripture check` until clean.
3. `scripture lock --all` records everything as implemented.
4. Commit. Only *changes* from now on produce agent work.

If you forget step 3, the large-change guard (`sync.max_changes`, default 25) stops
`apply`/`reconcile` and tells you to run it.

Next: [Writing good specs](writing-specs.md) · [CI setup](ci-setup.md)
