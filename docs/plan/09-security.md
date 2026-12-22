# 09 — Security

Scripture turns Markdown into code changes made by an autonomous agent. **Spec text is
effectively executable, and agent output is untrusted.** This is the threat model and
the controls that follow from it.

## 1. Assets

1. Integrity of the default branch, release artefacts and CI configuration.
2. Credentials: the forge write token, the GitHub App private key, the model API key,
   and developers' local credentials (SSH agent, cloud keys).
3. Confidentiality of private source code (transcripts, artefacts, PR bodies).
4. Money (model spend) and reviewer attention.

## 2. The trust boundary

> **Anything the agent's job can reach, the agent can reach.**

An agent that can edit files and run a verification command can run arbitrary code,
with network access, in its job. It can then read:

- the checkout's persisted credential (`.git/config` / `includeIf`);
- `/proc/<pid>/environ` of every process in the job;
- with passwordless sudo on hosted runners, the runner's memory, which holds every
  secret referenced by the job.

It can exfiltrate through PR bodies, committed files or uploaded artefacts, so no
network is needed. Process-level scrubbing is defence in depth, not a boundary.

Therefore ([ADR-0010](decisions/0010-two-phase-reconcile.md)):

| Job | Holds | Runs | Can write |
|-----|-------|------|-----------|
| `implement` | the model key (environment restricted to the default branch, ideally a spend-limited workspace key) and a read-only `GITHUB_TOKEN` | the agent, verification commands | an artefact |
| `publish` | the GitHub App token (minted in-job; key in an environment restricted to the default branch) | Scripture only, against a fresh clone; no repository code | branches under the prefix, PRs, labels, comments |

`publish` treats the artefact as hostile.

- It re-observes remote state and re-runs the deterministic decision.
- It validates each carrier **tree** ([sync model §8.6](../../scripture/sync-model.md)).
- It builds the commit itself.
- It renders all PR text from its own templates, with agent text fenced.

The plan job can't choose branches, leases, bases, labels, comments or commit
metadata.

## 3. Threats and controls

| # | Threat | Control |
|---|--------|---------|
| T1 | Malicious spec from a fork triggers an agent | Agents run only on default-branch pushes, dispatch and schedule (PR mode is deferred to v0.2, [ADR-0009](decisions/0009-trigger-after-merge-with-opt-in-pr-mode.md)). `scripture-check` needs no secrets. `pull_request_target` is never used |
| T2 | Prompt injection via spec prose, code comments or dependencies | Rules block. Least-privilege tools (`dontAsk` + allowlist + deny rules). The two-job boundary (T3). Every invariant is re-checked on output. Human review of every PR |
| T3 | Credential theft by the agent | Two-job split. `persist-credentials: false`. Allowlisted environment, with model keys only in the agent process. Verification gets no credentials. No `--token` argv. Pushes authenticate via per-command env config |
| T4 | Agent rewrites the spec to "agree" with its code | Snapshot + restore after every agent and verification run. The publisher checks that the spec subtree is unchanged except for the lock |
| T5 | Agent plants agent config, hooks or CI changes that persist or escalate | Protected paths restored and rejected by the publisher: `.github/**`, `.claude/**`, `.mcp.json`, `CLAUDE.md`, `AGENTS.md`, CODEOWNERS, `.gitattributes`, `.gitmodules`. Explicit `--settings`, `--strict-mcp-config`, CLAUDE.md discovery off. Hardened git after agent runs: no hooks, fsmonitor or replace objects. `.git/config`, hooks and refs are checked |
| T6 | Bot overwrites someone else's work | I6: new changes are stacked on top of others' commits (fast-forward pushes). Others' commits are detected by author **or** committer, and archived before any rewrite or delete. `--force-with-lease` always. A stacked tree is validated against the base like any carrier, so branches whose commits touch spec or protected files are held, never stacked |
| T7 | Path traversal, symlinks | Symlinks under the spec root are errors and never followed. Restore uses no-follow operations. Links escaping the repository are errors. Config paths must stay inside the repository. Report paths are validated against the agent's change set. The publisher rejects added symlinks and gitlinks |
| T8 | Run-file tampering | The run directory lies outside the working tree (0700). Files are created `O_EXCL` + no-follow and regenerated for each attempt. Claude reports come via `structured_output`, not a file |
| T9 | Publishing attacker-controlled text | Agent text is fenced and sanitised, capped, and stripped of `scripture:state`. Only the last marker is parsed, with a strict schema and size cap. A secret-value scan runs before any forge write or upload. Transcripts aren't uploaded by default. Artefacts are kept 7 days |
| T10 | CI on the bot branch runs agent-written code with repository secrets before review | Workflow files are protected paths, and the App has no Workflows permission. README guidance: gate secret-holding jobs on `!startsWith(github.head_ref, 'scripture/')` or require environment approval, and exclude `refs/heads/scripture/*` from OIDC trust policies |
| T11 | `scripture.toml` is CI code (verification commands, agent argv) but lives with specs | `init` recommends a CODEOWNERS entry giving `scripture/scripture.toml` and `_agent.md` the same owners as `.github/workflows/`. `check --base <rev>` warns (S028) when execution-affecting keys change. Unsafe Claude settings (`bypassPermissions`, `--dangerously-*`, unscoped `Bash`, `--settings`/`--add-dir` in `extra_args`) are rejected unless `SCRIPTURE_ALLOW_UNSAFE_AGENT_CONFIG=1` |
| T12 | Cost exhaustion | Per-invocation and per-run budgets, max turns, a deadline, the prompt cap, the large-change guard, failure and rejection memory (no retries without a spec change), and `max_groups_per_run` counting only groups that do agent work |
| T15 | Publish job executes repo-controlled build inputs | Publish builds from the action tree with `RUSTUP_TOOLCHAIN` pinned, an isolated `CARGO_HOME` and no cache. `rust-toolchain*`, `.cargo/**` and `**/scripture.toml` are protected paths |
| T17 | Someone with write access forges the bot's git email, so their commits count as Scripture's (not archived, trailers trusted) | Accepted for now: git identities are unauthenticated and this needs write access. Pushes still use leases. A fix would check GitHub's verified-signature data |
| T16 | **Residual (v0.1):** the implement job's agent can reach the runner's internal Actions token (via sudo and runner memory) and write cache entries in the default branch's cache scope | Publish never restores a cache. **Other workflows on the default branch should not restore Actions caches** while Scripture runs in the same repository. M4b runs the agent as a separate unprivileged user without sudo (or in a container without the Docker socket), which closes this |
| T13 | Supply chain | `Cargo.lock` + `--locked`. `cargo deny` (advisories, licences, sources). Actions pinned by SHA. `version: source` builds from the pinned action tree. Releases carry build-provenance attestations, verified by the Action (M6). The Claude Code version is pinned and installed with `--ignore-scripts` before secrets exist. The cache is saved before any agent step |
| T14 | Malformed input crashing tools | Panic-free YAML. Size limits (S016). Fuzzing of frontmatter and link parsing (M6) |

## 4. Local `apply`

The developer's own privileges apply. Scripture provides file guards, an allowlisted
environment (no `SSH_AUTH_SOCK`, cloud keys or tokens), the hardened Claude settings,
and a run directory outside the tree. It is not a sandbox. Users who want isolation
run the agent in a container or VM, or enable `agent.claude.sandbox`.

## 5. Desktop app

The desktop app is read-only and makes no network calls. It executes only `git`
(ls-files and cat-file) and the user-configured editor command or the OS "open"
handler, for paths inside the repository. It has no auto-update in v0.1.

## 6. Recommended repository settings (README)

- Branch protection or rulesets on the default branch: required reviews, CODEOWNERS
  for `scripture/**`, and `scripture-check` as a required status check.
- A GitHub App for publishing, without Workflows permission.
- Environments `scripture-agent` and `scripture-publish`, restricted to the default
  branch.
- A dedicated, spend-limited model API key.

## 7. Reporting vulnerabilities

See [`SECURITY.md`](../../SECURITY.md).
