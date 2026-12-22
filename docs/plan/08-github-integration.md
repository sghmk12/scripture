# 08 — GitHub integration

## 1. Topology

| Workflow | Trigger | Jobs | Secrets |
|----------|---------|------|---------|
| `scripture-check.yml` | every `pull_request` (no path filter, so it can be a required check) | `check` | none |
| `scripture.yml` | `push` to the default branch, `workflow_dispatch`, daily `schedule` | `implement` → `publish` | implement: model key; publish: GitHub App key |

**Why two jobs.** Whatever the implement job can reach, the agent can reach
([09 §2](09-security.md)). So `implement` gets `contents: read` /
`pull-requests: read`, `persist-credentials: false`, and only the model API key, scoped
by an environment restricted to the default branch. It writes an **action plan**
(`plan.json`) and a **git bundle** of new commits as an artefact.

`publish` mints a GitHub App token, downloads the artefact, and checks it out into a
fresh clone. It runs no agent and no repository code. It **re-derives** every decision from its own observations, validates each carrier
tree ([sync model §8.5–8.6](../../scripture/sync-model.md)), creates the commits itself,
and pushes with leases on SHAs it observed
([ADR-0010](decisions/0010-two-phase-reconcile.md)).

`scripture init --github --mode eval` writes a single-job alternative for trying
Scripture out. It is clearly marked as less isolated.

**Evaluation mode.** A single job running `scripture reconcile` with the default
`GITHUB_TOKEN` (`contents`/`pull-requests`/`issues: write`) works for trying Scripture
out. The CLI warns that in this mode the agent can reach a write token.

## 2. Workflow templates

`scripture init --github` writes these files. Third-party actions are pinned by SHA,
and the Scripture action is pinned to the **exact release tag** of the binary that ran
`init` (e.g. `sghmk12/scripture@v0.1.0`; `@main` for source builds). Bump it together with `requires` in
`scripture.toml`. The canonical copies are in `crates/scripture-cli/src/templates/workflows/`.
The excerpt below is illustrative:

```yaml
# .github/workflows/scripture.yml
name: scripture
on:
  push: { branches: [main] }
  workflow_dispatch:
    inputs:
      retry: { description: "Change sets to retry (space-separated)", default: "" }
  schedule: [{ cron: "17 6 * * *" }]     # safety net; reconcile is idempotent
permissions: {}
concurrency: { group: scripture-reconcile, cancel-in-progress: false }
jobs:
  implement:
    if: ${{ !github.event.repository.fork }}
    runs-on: ubuntu-latest
    timeout-minutes: 150
    environment: scripture-agent           # ANTHROPIC_API_KEY; deployment branches: main only
    permissions: { contents: read, pull-requests: read }
    steps:
      - uses: actions/checkout@<sha>       # v7
        with: { fetch-depth: 0, persist-credentials: false }
      - uses: sghmk12/scripture@v0.1.0
        with:
          command: reconcile --phase implement --deadline 120m
          retry: ${{ inputs.retry }}
          anthropic-api-key: ${{ secrets.ANTHROPIC_API_KEY }}
  publish:
    needs: implement
    runs-on: ubuntu-latest
    environment: scripture-publish         # SCRIPTURE_APP_PRIVATE_KEY; main only
    permissions: { contents: read }
    steps:
      - id: app
        uses: actions/create-github-app-token@<sha>   # v3
        with:
          app-id: ${{ vars.SCRIPTURE_APP_ID }}
          private-key: ${{ secrets.SCRIPTURE_APP_PRIVATE_KEY }}
      - uses: actions/checkout@<sha>
        with: { fetch-depth: 0, persist-credentials: false }
      - uses: sghmk12/scripture@v0.1.0
        with:
          command: publish
          github-token: ${{ steps.app.outputs.token }}
```

```yaml
# .github/workflows/scripture-check.yml
name: scripture-check
on: [pull_request]
permissions: { contents: read }
jobs:
  check:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@<sha>
        with: { persist-credentials: false }
      - uses: sghmk12/scripture@v0.1.0
        with: { command: check --format github --base "origin/${{ github.base_ref }}" }
```

The Action handles the artefact hand-off. `reconcile --phase implement` uploads
`scripture-plan`, and `publish` downloads it. The check workflow checks out with
`fetch-depth: 0`, so `--base` can compare configuration (S028).

## 3. The Action

The composite `action.yml` at the repository root has these inputs:

| Input | Default | Notes |
|-------|---------|-------|
| `command` | `reconcile` | Passed through `env`, never interpolated into `run:` |
| `version` | `source` | `source` builds `scripture` from the action's own tree, with `RUSTUP_TOOLCHAIN=stable` (so the repository's `rust-toolchain.toml` is ignored) and an isolated `CARGO_HOME`. A release version downloads the archive and verifies it with `gh attestation verify` (M6) |
| `allow-large` | `false` | Adds `--allow-large` to `reconcile` for one run (exposed as a dispatch input) |
| `github-token` | `${{ github.token }}` | Exposed only to the scripture step, as `SCRIPTURE_GITHUB_TOKEN` |
| `anthropic-api-key` | `""` | Exposed only to the scripture step |
| `claude-version` | the tested pin (`2.1.295`) | Installed **before** any secret is in the environment, with `npm install -g --ignore-scripts` |
| `retry` | `""` | Change-set keys to retry despite rejection or failure memory |
| `upload-transcripts` | `false` | Uploads transcripts in addition to summaries and logs |
| `working-directory` | `.` | |

In the implement job, the build cache is restored with `actions/cache/restore` and
saved with `actions/cache/save` **before** scripture runs. The key hashes the
action's `Cargo.lock` and sources. The **publish job never uses the cache**: it builds
from the action tree every time, about 1–2 minutes, so nothing an agent could have
written is executed with write credentials. Nested actions are pinned by SHA.
Claude Code is installed only for `reconcile --phase implement` (and evaluation mode),
never for `check` or `publish`.

## 4. Tokens and identity

- **Recommended:** a GitHub App with Contents, Pull requests and Issues set to
  read/write. **Do not grant Workflows.** Its token lets implementation PRs trigger CI,
  which the default `GITHUB_TOKEN` cannot do.
- **Bot identity:** configuration at the base branch, read by **both** phases, so
  implement and publish always agree on which commits are the bot's
  ([sync model §8.2](../../scripture/sync-model.md)). App users set
  `github.bot_login = "<slug>[bot]"`; each phase resolves its user id through the API
  and uses `<id>+<slug>[bot]@users.noreply.github.com`, and an unresolvable login is
  exit 2, never a silent fallback. Without `bot_login`, `github.bot_name` /
  `github.bot_email` apply (default `github-actions[bot]` /
  `41898282+github-actions[bot]@users.noreply.github.com`, right for `GITHUB_TOKEN`).
  Both author and committer are set on every commit.
- **Token resolution:** `SCRIPTURE_GITHUB_TOKEN`, then `GITHUB_TOKEN`, then `GH_TOKEN`,
  then `gh auth token --hostname <host>`. There is deliberately no `--token` flag,
  because argv is world-readable in `/proc`.
- **API base:** `GITHUB_API_URL`, else derived from the remote host
  (`https://api.github.com` for github.com, `https://<host>/api/v3` for GHES). A token
  is never sent to a host other than the remote's.
- **Pushes** authenticate per command via `GIT_CONFIG_COUNT`/`GIT_CONFIG_KEY_*`
  environment variables (an `http.extraheader`). Nothing is persisted in `.git/config`.

## 5. Pull requests

- **Branches:** `scripture/sync/<set>` for reconcile (one per change set; the key is
  the short SHA of the set's first spec update), and `scripture/apply/<slug>` for local
  `apply --pr`. Archives go to `scripture/archive/<set>/<sha7>`. New changes for an
  open set are stacked onto its branch as fast-forwards.
- **Labels:**
  - `scripture` on every Scripture PR;
  - `scripture:removal` when the PR removes entities;
  - `scripture:failed` when the agent or verification failed;
  - `scripture:needs-attention` when new changes can't be stacked, or the PR covers
    entities that now have errors;
  - `scripture:regenerate`, applied by a reviewer to rebuild the branch from the base.

  Missing labels are created.
- **Title:** `scripture: implement <first entity> (+<n> more)`, prefixed with
  `[verification failed]` or `[agent failed]` when relevant. Drafts are not used,
  because private repositories on free plans can't create them and the REST API can't
  un-draft.
- **Body:** written when the PR is created, stacked onto or regenerated. Refresh runs
  leave it alone (I4). It contains:
  - the set's spec updates (commit and the documents each changed);
  - the change table, with links to the spec files at the base revision;
  - the agent summary, fenced and sanitised;
  - verification results;
  - impacted entities;
  - guard violations;
  - run details (runner, model, turns, cost);
  - the state marker, last.
- **Comments** are deduplicated with hidden markers (`<!-- scripture:comment:<kind>:<digest> -->`).
- **Absorbed sets** are closed with a comment pointing to the PR that now implements
  their changes.
- The **step summary** gets a per-set table, and errors become workflow annotations.
  `scripture sets` reports the same status on demand, including each PR's merge state.

## 6. API usage

The [GitHub forge](../../scripture/cli/forge/github.md) is REST v3 over `ureq`. Its
rules:

- Lists are paginated through `Link` headers.
- Create-type POSTs are never retried blindly. On an ambiguous failure, Scripture
  re-queries first (does the PR or comment marker exist?), and treats `422 already
  exists` as success.
- Secondary rate limits honour `Retry-After` (up to 60 s, 3 attempts). Primary rate
  limits fail fast, reporting the reset time.
- `find_last_closed_pr` orders by `closed_at`.
- GHES notes: artefact actions differ by version (the Action detects GHES and documents
  supported versions), and release downloads can point at a `download-url` mirror.
