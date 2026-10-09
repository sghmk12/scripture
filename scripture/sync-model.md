---
kind: contract
owners: ["@sghmk12"]
---

# Sync model

**Normative.** How Scripture decides what needs implementing, how one implementation
run behaves (`apply`), and how CI converges implementation PRs on the spec
(`reconcile`). Rationale is in [docs/plan/05](../docs/plan/05-sync-model.md),
[ADR-0003](../docs/plan/decisions/0003-lock-file-reconciliation.md),
[ADR-0010](../docs/plan/decisions/0010-two-phase-reconcile.md) and
[ADR-0011](../docs/plan/decisions/0011-regenerate-only-bot-branches.md). The key words
MUST, SHOULD and MAY are used as in RFC 2119.

## Contract

### 1. Definitions

- **Spec state S** is the set of entities loaded from the spec root at a revision
  ([spec format](./spec-format.md)). `digest(e)` is an entity's blob digest.
- **Lock state L** is the parsed `scripture.lock` at the same revision. `L[e]` is the
  lock entry for id `e`.
- **Present.** A lock id `e` is *present* when either holds:
  - an enumerated entity file (spec format §1.2), whatever its parse state, status or
    duplicate status, yields id `e`; or
  - the file at `L[e].path` is in the enumeration, but it is not syncable or its id
    can't be determined.

  A syncable entity with a *different* id at `L[e].path` doesn't make `e` present.
  That is a same-path rename (§4.1) or a replacement (`e` is removed). A lock entry
  whose `path` matches an `ignore` glob is present, whether or not the file exists.
- **Frozen.** A lock entry whose id is present but not syncable is *frozen*. Frozen
  entries are never changed and never reported as removals.
- **Change.** A difference between S and L for one id: `added`, `modified`, `removed` or
  `renamed`, optionally flagged `cosmetic`.
- **Blocked.** A change is blocked if its entity has any error-level diagnostic from
  full validation (for example S004 broken-relation). `apply` and `reconcile` never
  send blocked changes to an agent.
- **Group.** `group(change)` is computed from an id `i` and a path `p`. For removals,
  `i` and `p` come from the lock entry; otherwise they are the new id and path.
  - With `sync.group_by = "single"`, every change is in group `all`.
  - If `i` has two or more segments, the group is its first segment.
  - If `i` is `root`, the group is `root`.
  - If `i` is a single segment and `p` is a folder entity file (`*/README.md` or
    `*/index.md`), the group is `i`.
  - Otherwise the group is `root`.

  A rename belongs to the group of its *new* id, and the removal of its `from` id is
  part of that same change.

### 2. Invariants

| ID | Invariant |
|----|-----------|
| **I1** Spec immutability | In every commit Scripture creates, the spec subtree (excluding `scripture.lock`) equals the pre-run snapshot. In reconcile that snapshot is the base revision. In `apply` it is the author's working tree at preflight. |
| **I2** Lock ownership | Only Scripture writes `scripture.lock`, and always in canonical form. |
| **I3** Lock correctness | After a run implementing change set C at spec state S:<ul><li>every `e ∈ C` that wasn't reported `skipped` (outcome `implemented`, `partial`, or `verify_failed`) gets `L[e] = {digest(S[e]), path(S[e]), code hints}`. Removals instead leave `e ∉ L`, and renames also remove `from`;</li><li>skipped entities, and every entity of an `agent_failed` run, keep their previous entry;</li><li>cosmetic changes in the same group are auto-locked like implemented ones;</li><li>every other entry is unchanged.</li></ul> |
| **I4** Idempotency | `reconcile` with an unchanged base branch and unchanged PR branches performs no writes. |
| **I5** Base-branch safety | `reconcile`/`publish` push only `refs/heads/<branch_prefix>sync/*` and `<branch_prefix>archive/*`. They never push the base branch. `branch_prefix` MUST be non-empty. |
| **I6** Human precedence | Scripture never force-pushes or deletes a branch that contains human commits. It archives them first (§8.4). |
| **I7** Determinism | Given the same S, L and config, `status`, `diff` and prompt rendering are byte-identical on every platform. |
| **I8** Sidecar | Apart from agent edits during `apply`/`reconcile`, Scripture writes only under the spec root, its run directory (§7.2), and (opt-in, `init --github`) `.github/workflows/`. |
| **I9** Liveness | After every `publish`, each group with a non-empty `D_g` is in exactly one *tracked* state: an open PR whose marker equals `D_g` (implemented, failed or rejected: failure memory), an open PR labelled `scripture:needs-attention` (held), or a reviewer-closed PR for exactly `D_g` (rejection memory). Any other group (deferred, skipped, failed this run) is *untracked*. A group untracked for `github.stale_after_hours` (default 24) since the newest base commit touching its pending specs makes `publish` emit an error annotation and exit non-zero. Hold is only ever decided when an open PR exists to carry it. |

### 3. Pending changes

`pending(S, L)` MUST be computed as follows:

1. For each syncable `e` in S:
   - `e ∉ L` → `added`.
   - `digest(S[e]) ≠ L[e].digest` → `modified`.
   - Digests are equal but `path(S[e]) ≠ L[e].path` → `modified`, cosmetic (a pinned-id
     move), but only if the cosmetic link check in step 5 passes.
2. Same-path renames (§4.1) are paired first. Then, for each `e ∈ L` that is not
   present (§1) → `removed`. Frozen entries produce nothing.
   - **Hiding errors hold removals.** While any enumerated entity file has a load-level
     error other than a duplicate id (S001, S009, S013, S017, S021, S022), every
     `removed` change is **held** (report-only): a pinned id may simply be unreadable at
     this revision. A symlinked entity path counts as present.
3. Exact rename pairing (§4).
4. Diagnostics: a lock entry whose `path` is now ignored gets **S024 locked-entity-ignored**
   (warning), and the entry stays frozen.
5. **Cosmetic.** A `modified` or `renamed` change is cosmetic when all three hold:
   - (a) the frontmatter is semantically equal, including unknown keys, ignoring only
     `id` when the effective id is unchanged;
   - (b) the bodies' normalised Markdown event streams are equal. In these streams,
     text has whitespace collapsed; code blocks, inline code and HTML are compared
     exactly; block structure (paragraphs, list items, table cells, heading levels) is
     compared exactly;
   - (c) for moves and renames, the file stays in the same directory, and every
     relation and entity link resolves to the same target as before. The old content is
     resolved as if it were located at `L[e].path` in the current workspace. A move into
     another folder changes the entity's container, so it is never cosmetic.

   If the old content is unavailable, the change is not cosmetic.
6. Changes are sorted by id (byte order).

`removed` changes follow `sync.removals`. With `"report"` they are shown but never sent
to an agent. A removal whose previous content is unavailable is always report-only, and
reconcile labels its PR `scripture:needs-attention`.

### 4. Renames (v0.1: exact only)

Over removed set R and added set A:

1. **Same path.** If `a ∈ A` has `path(a) = L[r].path` for some `r ∈ R`, pair them.
   This happens when a file's pinned id changes.
2. **Same digest.** Group the remaining entries by digest. Pair `r` and `a` only when a
   digest class contains exactly one removed and one added entry. The pair is cosmetic
   if §3 step 5(c) holds.
3. Everything else stays `removed`/`added`. Similarity-based pairing is deferred
   ([ADR-0011](../docs/plan/decisions/0011-regenerate-only-bot-branches.md)). Authors
   moving many files SHOULD pin ids first.

### 5. Impact

For a change set C, the impact set contains each entity `x ∉ C` such that:

- `x` extends a member of C, directly or transitively;
- `x` implements a member of C; or
- `x` uses a member of C whose change is not cosmetic.

Impact is advisory. Impacted entities are listed in prompts and PR bodies, and their
lock entries are never touched. Removing an entity that others still reference makes
those referrers fail validation (S004), which blocks sync until the references are
fixed.

### 6. Large-change guard

`apply` MUST refuse to start when its selection has more than `sync.max_changes`
actionable changes (default 25), unless `--allow-large` is given (exit 2). It suggests
`scripture lock --all` only while the lock is empty (onboarding), since otherwise that
would record unimplemented specs as implemented. `reconcile` applies the guard
**after** deciding. It counts only the changes of groups it is about to regenerate, in
order. A group that would exceed the limit is deferred, recorded in the plan with the
reason, and reported. The workflow's `allow-large` dispatch input lifts the guard for
one run. Every non-agent decision still executes, and the run doesn't fail; a deferral
that persists is caught by I9.

### 7. `apply`: one implementation run

Either the lock is updated exactly as I3 requires, or it is not touched at all.

1. **Select.** Compute pending changes and filter them by the ids given. A requested id
   that is not pending is a usage error (exit 2) unless `--allow-noop`. Blocked changes
   are refused, with their diagnostics listed. Cosmetic changes are split off for
   auto-lock. The large-change guard is applied.
2. **Preflight.**
   - Require a git repository with SHA-1 objects and no merge/rebase/cherry-pick/revert
     in progress.
   - Require a clean working tree outside the spec root (no staged, unstaged or
     untracked non-ignored files) unless `--allow-dirty`.
   - Record `git status` as the *before* set.
3. **Branch** (`--pr` / `--branch`): create and switch to the branch.
4. **Snapshot.** Read every file under the spec root (bytes, via `lstat`), plus the
   protected paths (§7.3), `.git/config`, `.git/hooks/` and `HEAD`/refs.
5. **Plan.** Build the change plan and render the prompt and rules. Write them as new
   files (`O_EXCL`, no-follow) in the run directory (§7.2), using fresh names for each
   attempt.
6. **Execute.** Run the agent with the code root as working directory and the
   environment from §7.4.
7. **Guard** after *every* agent invocation and *every* verification run:
   - Restore the spec root and protected paths from the snapshot with no-follow
     operations. Before restoring, copy any differing current content to
     `<run dir>/reverted/` and print its paths.
   - Check `.git/config`, hooks and refs. Restore them, and report any change in either
     direction. If HEAD moved, `git reset --soft <original>`.
   - After each **agent** invocation (never after verification), record the paths
     changed since *before* as the agent's change set (union across attempts). The final
     change set is the paths that still differ, restricted to that union and with
     protected paths removed.
   - Every git call after the agent's first run is *hardened*:
     `-c core.hooksPath=<empty dir> -c core.fsmonitor=false -c commit.gpgsign=false`,
     `GIT_NO_REPLACE_OBJECTS=1`, `GIT_CONFIG_GLOBAL=/dev/null`, `GIT_CONFIG_NOSYSTEM=1`,
     `--no-verify`.
   - Within one job, a hostile agent can still reach anything the job's user can (its
     Bash runs as that user). Isolation that must hold is enforced across the
     implement/publish job boundary (§8.5), not inside a job.
8. **Verify.** Run `verify.commands` (§7.5). On failure, if `agent.fix_attempts`
   remain, re-run the agent with a fix prompt (original plan + failing command + last
   200 lines of output), then repeat 7–8.
9. **Record.** Unless the agent failed or the runner is `print`, update the lock per I3.
   Code hints from the agent report are kept only for regular files inside the code
   root that are in the agent's change set (at most 100). If the agent failed, the lock
   is untouched (exit 3).
10. **Commit** (`--commit` / `--pr`): stage the agent's change set, the lock, and the
    spec paths that were dirty at preflight. Files changed only by verification are
    left unstaged and listed. The staged tree is then validated against `HEAD` like a
    carrier (§8.6): no protected paths, no spec paths other than the lock and the
    author's own edits, no symlinks or gitlinks, no `.git` components. On failure the
    index is reset and the run exits 3. The commit is made with hardened git, under
    the `user.name`/`user.email` read before the agent ran. Commit with trailers:

    ```
    scripture: implement billing/invoice (+2 more)

    - modified billing/invoice
    - added billing/tax-calculator
    - removed legacy/exporter

    Scripture-Run: 20261008T120000Z-1a2b3c4d
    Scripture-State: {"v":1,"group":"billing","desired":{"billing/invoice":"<40 hex>","billing/tax-calculator":"<40 hex>","legacy/exporter":null},"outcome":"implemented","regenerations":0,"attempted_at":"2026-10-08T12:00:00Z","closed_by":null}
    ```
11. **Publish** (`--pr`): scan every blob the commit adds or changes, and the PR text,
    for credential values (§8.7), then push (hardened, `--no-verify`) and open a PR. A
    failed verification adds the label `scripture:failed` and a `[verification failed]`
    title prefix.

Exit codes: `0` success · `2` usage/preflight · `3` agent failed · `4` verification
failed (the lock *is* updated, because the code targets that spec) · `5` git/forge.

#### 7.2 Run directory

The run directory is `$RUNNER_TEMP/scripture/runs/<run-id>` when `RUNNER_TEMP` is set,
otherwise `<state dir>/scripture/runs/<repo-hash>/<run-id>`:
`$XDG_STATE_HOME`, else `~/.local/state` on Unix, `%LOCALAPPDATA%` on Windows. It is
created with mode 0700 and lies outside the working tree, which keeps it out of reach
of the agent's file tools and out of commits. `<run-id>` is `YYYYMMDDTHHMMSSZ-<8 hex>`.

#### 7.3 Protected paths

The protected paths are:

- `.github/**`, `.claude/**`, `.mcp.json`;
- `CLAUDE.md`, `CLAUDE.local.md`, `AGENTS.md`;
- `**/CODEOWNERS`, `**/.gitattributes`, `.gitmodules`;
- `**/scripture.toml` (a new one could redefine the spec root);
- `rust-toolchain`, `rust-toolchain.toml`, `.cargo/**`;
- `guard.protected_paths`.

They are snapshotted and restored like the spec root, rejected by the publisher, and
reported as violations.

#### 7.4 Environment

Agents and verification commands get an **allowlisted** environment:

- `PATH`, `HOME`, `USER`, `LOGNAME`, `SHELL`, `LANG`, `LC_*`, `TZ`, `TMPDIR`/`TEMP`/`TMP`,
  `TERM`, `CI`;
- common toolchain homes (`CARGO_HOME`, `RUSTUP_HOME`, `RUSTUP_TOOLCHAIN`, `GOPATH`,
  `GOROOT`, `GOCACHE`, `GOMODCACHE`, `JAVA_HOME`, `NVM_DIR`, `PYENV_ROOT`,
  `VIRTUAL_ENV`, `DOTNET_ROOT`);
- the Windows system variables;
- `agent.pass_env`.

Model credentials (`ANTHROPIC_*`, `CLAUDE_CODE_*`, `CLAUDE_CONFIG_DIR`, plus
`agent.credential_env`) are given to the **agent process only**, never to verification.
`SCRIPTURE_RUN_ID` and `SCRIPTURE_SPEC_ROOT` are added. The names (not values) of
passed variables are recorded in `summary.json`.

#### 7.5 Verification commands

Each command runs through the platform shell (`sh -c` / `cmd /C`) from the code root,
with `verify.timeout_secs` per command and output captured to `verify.log`. The first
failure stops the sequence. After a command exits, its whole process group is killed,
and pipe draining is bounded (5 s).

### 8. Reconcile

`reconcile` is **level-triggered**: it reads current state and acts on the difference.
In v0.1, bot branches are **regenerated, never updated incrementally**
([ADR-0011](../docs/plan/decisions/0011-regenerate-only-bot-branches.md)).

#### 8.1 Groups, branches, markers

- Each group `g` owns one stable branch, `<branch_prefix>sync/<g'>`. `g'` is `g`
  lowercased, with every character outside `[a-z0-9-]` replaced by `-` and leading or
  trailing `-` trimmed. A 6-hex hash of `g` is appended when that changes `g`.
- `P_g` is the set of all pending changes of group `g`, each carrying its flags
  (actionable, cosmetic, report-only, blocked).
- The **desired state** `D_g` maps each id of an *actionable, non-blocked* change in
  `P_g` to its digest (40 hex), or to `null` for removals. With `sync.cosmetic =
  "auto-lock"`, cosmetic changes aren't actionable. They never trigger regeneration on
  their own, and ride along in the group's next commit.
- The **marker** has this schema:
  `{"v":1,"group":g,"desired":D_g,"outcome":"implemented"|"verify_failed"|"agent_failed"|"no_changes"|"rejected","regenerations":n,"attempted_at":RFC3339,"closed_by":null|"scripture"}`.
  The publisher computes every field itself, never from the report. Markers larger
  than 16 KB are refused at render time (use `group_by = "system"`).
  - It is recorded in two places: the `Scripture-State` trailer of the branch tip
    commit, and last in the PR body as `<!-- scripture:state … -->` (the fallback). The
    trailer is authoritative when the tip is a bot commit in `B..br` and its `group`
    is `g`.
  - Readers MUST parse only the last marker, MUST enforce the schema, and MUST cap it
    at 16 KB.
  - `regenerations` counts conflict regenerations for the same `D_g`, and resets when
    `D_g` changes.

#### 8.2 Observations and human commits

`decide(g)` is a pure function of **observations** that any phase can gather for
itself:

- the base tip `B` and `P_g` at `B`;
- `br`, the tip of `branch(g)`, and the commits in `B..br` (parents, tree, author and
  committer);
- the open PR for `branch(g)`: its number, labels and body marker;
- the closed PRs for `branch(g)`, ordered by `closed_at`, each with its merged flag and
  head SHA;
- the `--retry` set.

Markers whose `group` is not `g` are ignored wherever they are read.

The **bot identity** is configuration, read from `scripture.toml` at `B` by both
phases, so they always agree: with `github.bot_login` set (`<app-slug>[bot]`), it is
that login with email `<id>+<login>@users.noreply.github.com`, where `<id>` is resolved
through the forge; failing to resolve it is exit 2, never a fallback. Otherwise it is
`github.bot_name`/`github.bot_email`.

A commit in `B..br` is **human** unless both its author and its committer equal the bot
identity. A merge commit whose tree equals the clean merge of its parents
(`git merge-tree --write-tree`) is **mechanical** and never counts as human. That
covers GitHub's "Update branch" button. The label `scripture:regenerate` on the PR
hands the branch back. Human commits are then archived (§8.4), the branch is
regenerated, and the label is removed.

#### 8.3 The decision

```
let consumed = not PR and br == head SHA of a merged PR for branch(g)     # squash/rebase/merge
let human    = br has human commits in B..br and not consumed
let ahead    = B..br non-empty and not consumed
let force    = g ∈ --retry or PR has label scripture:regenerate
let M        = trailer marker of br's tip if it is a bot commit, else PR body marker

if PR and an id in M.desired has a change that is non-actionable for a *transient*
   reason (blocked by validation errors, load-frozen, or a held removal):
    Hold: label needs-attention, comment once; no regenerate, no close
if D_g is empty (nothing actionable):
    if PR and not human: Close(PR, superseded; marker closed_by=scripture) + DeleteBranch
    elif PR: Hold (label needs-attention)
    elif br and not human: DeleteBranch                       # leftovers, consumed branches
    else: Nothing                                             # unmerged human work, no PR: left alone
if PR and M.desired == D_g and not force:
    if not human and merge-check(B, br) conflicts:
        if M.regenerations < max_regenerations: Regenerate(conflict)
        else: Hold (label needs-attention: "conflicts with base")
    else: Refresh (labels/marker only, if they differ)                      # I4: usually no writes
if PR and human and not force:  Hold ("spec moved on; branch has human commits")
if not PR and last unmerged closed PR (not closed_by=scripture) has desired == D_g and g ∉ --retry:
    Nothing                                                                   # rejected by humans
if not PR and br and not human and ahead and M.desired == D_g: OpenPr(br)  # crash/403 recovery
Regenerate(spec change | forced), archiving first if human                  # §8.4
```

Hold is decided only with an open PR, which carries the label and the explanation.
Without a PR, unmerged human commits are archived and the group regenerated, so a
closed PR can't silently block its group forever (I9).

Every **Regenerate** (spec change, forced, or conflict) counts against
`max_groups_per_run`, the run budget and the deadline before it starts. If none of
them allows it, the group is reported as deferred. Groups are processed in this order:

1. groups with no PR and pending work;
2. then by `attempted_at`, oldest first;
3. then by key.

#### 8.4 Archiving

Before a branch with unmerged human commits is overwritten (a forced regeneration, or
a regeneration after its PR was closed), its tip is pushed to
`<branch_prefix>archive/<g'>/<sha7>` with lease "must not exist", and the PR (if any)
gets a comment linking it. A consumed branch (§8.3) needs no archive: its content
reached the base, and the merged PR keeps its commits.

#### 8.5 Two phases

Reconcile runs as **implement** (agent; read-only credentials) and **publish** (no
agent; write credentials), in separate jobs in CI. Locally, `scripture reconcile`
runs both in one process. The validator always runs
([ADR-0010](../docs/plan/decisions/0010-two-phase-reconcile.md)).

- **Implement**
  1. Observe and `decide` each group. `reconcile` refuses the `print` runner (it
     implements nothing) except with `--dry-run`, and checks the runner once before
     starting any group.
  2. Record `{group, base_sha, started_at}` in the plan's `started` list, and rewrite
     `plan.json`, **before** the agent runs. Deferred groups are recorded in
     `deferred` with their reason, and the observed `B` as `base_sha`.
  3. For each `Regenerate`, create a fresh detached worktree of `B` and run the apply
     transaction for `P_g` (§7 steps 4–9). `--deadline` bounds every agent invocation
     and verification command, not just the start of new groups.
  4. Stage and validate the result (§7 step 10) and commit it as a **tree carrier**.
  5. Scan the report and every blob the carrier adds or changes for the credentials
     the job holds (§8.7).
  6. Any failure in steps 3–5 (an internal error, a staging rejection, a credential)
     replaces the carrier with an empty commit on `B` and an `agent_failed` report
     carrying only Scripture's own explanation; the loop continues with the next group.
  7. Emit `plan.json` (`scripture.plan/v1`) with one entry per regenerated group:
     `{group, base_sha, carrier_commit, report}`. The report holds the outcome,
     per-entity status, raw summary and notes, verification results, guard violations,
     cost and turns.
  8. Emit `bundle.git` containing only the carriers.

  Nothing else in the plan is trusted. Publish loads it leniently: a malformed entry
  is dropped with a warning, and an unusable plan or bundle degrades to "no carriers"
  (exit 5), so non-agent decisions for every group still execute.
- **Publish**
  1. Fetch `B`, `<prefix>sync/*` and the PR state **itself**.
  2. Re-run `decide` on its own observations, for the groups **it** observed (pending
     at `B`, or with a `sync/*` branch). Plan entries for other groups are ignored.
  3. For a `Regenerate` decision, require all of the following:
     - a plan entry for `g` whose carrier is the tip of the bundle's
       `refs/scripture/carrier/<g'>`;
     - `base_sha` on `B`'s first-parent chain;
     - no protected path (including `scripture.toml`) differs between `base_sha` and
       `B`;
     - `D_g(base_sha) = D_g(B)`.

     A plan that fails any of these is *stale*: skipped, safe to retry. Then validate
     the carrier (§8.6), using `B`'s configuration. An *invalid* carrier is remembered:
     publish pushes a commit whose tree equals `base_sha`'s, with marker `outcome:
     "rejected"` and the reason, and opens or updates a `scripture:failed` PR. It is not
     retried until `D_g` changes or `--retry g`.
  4. Build its own commit: `git commit-tree <carrier tree> -p <base_sha>`, with the
     canonical message and marker computed from `D_g` and the report outcome, under
     the bot identity.
  5. Push with a lease on the tip **it** observed, running the human check on that SHA
     first.
  6. Every other action (close, label, comment, delete, open, refresh) comes from the
     publisher's own decision and templates. Bodies embed the report's text only in
     sanitised fences (§8.7).
  7. A `Regenerate` without a plan entry:
     - if `started` names the group at the same `B`, implement died mid-group: publish
       records **failure memory** itself (an empty commit on `B`, marker `outcome:
       "agent_failed"`, a `scripture:failed` PR explaining it), so the agent isn't paid
       for again until `D_g` changes or `--retry g`;
     - if `deferred` names it, it is reported as deferred;
     - if the plan's `base_sha` is `B` (both phases saw the same base), the phases
       disagreed, typically because the PR changed between the jobs: a warning;
     - otherwise the plan is stale: skipped, picked up next run.

     All of these leave the group untracked for I9.
  8. `--retry` reaches publish through the publisher's own input (the workflow-dispatch
     value), never through the plan.
  9. Deletions use `git push --force-with-lease=<ref>:<observed> <remote> :<ref>`, and
     only on bot-only `sync/*` branches.
  10. The implement phase exits 0 whenever it wrote a plan. Per-group outcomes travel
      in the plan. It rewrites `plan.json` before and after every group, so a timeout
      still publishes finished work and leaves failure memory for the unfinished group.

#### 8.6 Carrier validation

The bundle is imported with `transfer.fsckObjects=true`, capped at twice
`github.max_diff_bytes`, and only its `refs/scripture/carrier/*` refs are accepted.
The diff is enumerated as a stream and aborted past 5,000 paths (git-bomb
protection). Paths are limited to 1,024 bytes and depth 64. All path comparisons
below are **case-insensitive**, and the carrier tree may not contain two paths that
collide on a case-insensitive file system. Paths must be valid UTF-8. For the carrier
tree `T` against `base_sha`'s tree `T0`:

- No path under the spec root changes except `scripture.lock`, matched exactly: a case
  variant of the lock path is a spec edit.
- An outcome of `printed` is rejected (the print runner implements nothing).
- **Lock predicate.** Let `L0` be the lock in `T0`, `L1` the lock in `T` (which MUST be
  in canonical bytes), and `D = D_g(base_sha)` with its `P_g`. Then:
  - if `L1`'s bytes equal `L0`'s, the lock is accepted as is;
  - for each actionable (and auto-locked cosmetic) change, `L1[e] ∈ {L0[e], I3(e)}`.
    `I3(e)` for a rename sets the new id **and** deletes `from`; renames are atomic.
    Blocked, held and report-only changes must keep `L1[e] = L0[e]`;
  - code hints satisfy `L1[e].code ⊆ L0[base(e)].code ∪ {regular files added or
    modified in T vs T0, under the code root, outside the spec root}`. `base(e)` is
    `from` for renames, otherwise `e`. Hints are capped at 100, sorted and
    deduplicated;
  - every other entry is byte-identical;
  - outcome consistency: `agent_failed` means `L1 = L0`, and `no_changes` means only
    the lock changed.
- No protected path (§7.3) changes.
- No entry is added as, or changed to, a symlink (120000) or gitlink (160000).
- No path component is `.git`, `..`, or (case-insensitively) a `.git` variant.
- The total diff size is at most `github.max_diff_bytes`.

#### 8.7 Sanitising agent text

- Agent summaries and notes appear only inside a code fence longer than any backtick
  run they contain.
- They are capped: summary 8 KB, notes 1 KB each.
- `scripture:state` is neutralised, and bodies are truncated to 60 KB.
- Before any forge write or artefact upload, both phases scan for the values of the
  credentials they hold (model credentials, forge tokens), including base64
  `x-access-token:` forms, and abort on a match. Implement scans the report and the
  raw bytes of every blob a carrier adds or changes (binary files included) before
  writing the plan or bundle. Publish scans the raw blobs of the commit it pushes, the
  title, and every body and comment it sends. A scan that can't complete fails closed.
- Other report fields are never rendered raw: the runner name must be a known runner,
  the run id must have the run-id shape, verification commands are shown only if they
  are configured at the base, and guard violations are fenced. In step summaries, every
  cell is escaped (no line breaks, pipes, HTML, links or mentions).

### 9. PR mode

Deferred to v0.2 ([ADR-0009](../docs/plan/decisions/0009-trigger-after-merge-with-opt-in-pr-mode.md)).

## Failure modes

| Situation | Behaviour |
|-----------|-----------|
| Agent edits spec, protected paths or `.git` | Restored after every invocation; copies saved to `reverted/`; violation reported |
| Agent fails | Local: exit 3, lock untouched. Reconcile: a PR with `outcome=agent_failed` (the carrier holds whatever changed, with the lock untouched), labelled `scripture:failed`. Not retried until `D_g` changes or `--retry g` |
| Verification fails after fix attempts | Lock updated; PR labelled `scripture:failed`; exit 4 |
| Shallow clone | `reconcile` exits 2 (`fetch-depth: 0` required); `status`/`diff` warn and mark changes `previous_unavailable` |
| Spec has load errors | Affected entities are frozen (never removed). While an id may be hidden, every removal is report-only. Groups whose PR covers a now-blocked id are held |
| Push rejected / PR creation forbidden | Group fails (exit 5). If the branch was pushed, the next run opens its PR without re-running the agent |
| Plan entry missing, stale or invalid | Publish skips the group and reports it. The next run converges; I9 flags it if it doesn't |
| Implement killed mid-group (timeout, lost runner) | The `started` record lets publish leave failure memory (a `scripture:failed` PR); no agent re-run until `D_g` changes or `--retry g` |
| Agent output contains a credential | Discarded in implement; an `agent_failed` PR says so; nothing from it is pushed or uploaded |
| A bot branch with human commits was squash- or rebase-merged and not deleted | The branch is consumed: deleted when nothing is pending, regenerated otherwise |
| A PR with human commits was closed unmerged, then the spec changes | Human commits are archived (§8.4), then the group is regenerated |
| Base moves during a run | Re-fetched before each group; pushes use leases; next run converges |
| Agent makes no code changes | Lock-only commit (`outcome=no_changes`); the PR says no code changes were necessary |

## Acceptance criteria

- [ ] Each invariant I1–I9 has a named test ([testing plan](../docs/plan/10-testing.md)).
- [ ] The counterexamples in the [round-1](../docs/plan/reviews/round-1.md) and [round-2](../docs/plan/reviews/round-2.md) reviews are regression tests.
