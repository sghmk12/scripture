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
[ADR-0013](../docs/plan/decisions/0013-change-sets-and-stacking.md). The key words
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
- **Change set.** Pending changes are implemented and merged in change sets (§8.1).
- **Group.** `group(change)`, a change's top-level system, keys change sets when
  `sync.group_by = "system"`. It is computed from an id `i` and a path `p`. For
  removals, `i` and `p` come from the lock entry; otherwise they are the new id and
  path.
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
| **I1** Spec immutability | In every commit Scripture creates, the spec subtree (excluding `scripture.lock`) equals the pre-run snapshot. In reconcile that snapshot is the base revision, except for failure-memory and rejection commits on a stacked branch, which keep the branch's tree unchanged. In `apply` it is the author's working tree at preflight. |
| **I2** Lock ownership | Only Scripture writes `scripture.lock`, and always in canonical form. |
| **I3** Lock correctness | After a run implementing change set C at spec state S:<ul><li>every `e ∈ C` that wasn't reported `skipped` (outcome `implemented`, `partial`, or `verify_failed`) gets `L[e] = {digest(S[e]), path(S[e]), code hints}`. Removals instead leave `e ∉ L`, and renames also remove `from`;</li><li>skipped entities, and every entity of an `agent_failed` run, keep their previous entry;</li><li>cosmetic changes in the same group are auto-locked like implemented ones;</li><li>every other entry is unchanged.</li></ul> |
| **I4** Idempotency | `reconcile` with an unchanged base branch and unchanged PR branches performs no writes. |
| **I5** Base-branch safety | `reconcile`/`publish` push only `refs/heads/<branch_prefix>sync/*` and `<branch_prefix>archive/*`. They never push the base branch. `branch_prefix` MUST be non-empty. |
| **I6** Others' work | Scripture never discards commits it didn't make (a person's or another agent's): it stacks new work on top of them, and archives them before it rewrites or deletes their branch (§8.4). |
| **I7** Determinism | Given the same S, L and config, `status`, `diff` and prompt rendering are byte-identical on every platform. |
| **I8** Sidecar | Apart from agent edits during `apply`/`reconcile`, Scripture writes only under the spec root, its run directory (§7.2), and (opt-in, `init --github`) `.github/workflows/`. |
| **I9** Liveness | After every `publish`, each change set with a non-empty `D_s` is in exactly one *tracked* state: an open PR whose marker equals `D_s` (implemented, failed or rejected: failure memory), an open PR labelled `scripture:needs-attention` (held), or a reviewer-closed PR for exactly `D_s` (rejection memory). Any other set (deferred, skipped, failed this run) is *untracked*. A set untracked for `github.stale_after_hours` (default 24) since the newest base commit touching its pending specs makes `publish` emit an error annotation and exit non-zero. Hold is only ever decided when an open PR exists to carry it. |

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
**after** deciding. It counts only the changes of sets it is about to stack or
regenerate, in order. A set that would exceed the limit is deferred, recorded in the plan with the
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
It doesn't care who reviews or merges an implementation PR (people, agents or both):
its job is to keep each **change set**'s PR current and to report its merge status.
New spec changes that join an open set are **stacked** onto its branch
([ADR-0013](../docs/plan/decisions/0013-change-sets-and-stacking.md)).

#### 8.1 Change sets, branches, markers

- A **spec update** is a first-parent commit on the base branch that changes files
  under the spec root (typically a merged spec PR).
- A pending change's **window** is the run of spec updates, newest first, that changed
  its file (current or locked path, following renames backwards) since the spec last
  matched the lock. The walk stops *before* an update that produced the locked content,
  and *after* the update whose parent held it or that created the file. Contents are
  compared by their normalised digest (§1). At most 2,000 updates are read.
- **Change sets** (`sync.group_by = "update"`, the default) are the connected
  components of pending changes under two links:
  - two changes are linked when their windows share a spec update that changed both
    for real (an update that only reformatted a doc doesn't link it);
  - every id an **open set**'s marker covers (a `sync/*` branch with an open PR) is
    linked to the others in that marker. Only the trailer of the newest Scripture
    commit in `B..br` counts here, never the PR body, which anyone with write access
    can edit;
  - the pending ids of a **rejected set** (the last PR of a `sync/*` branch, closed
    unmerged by a reviewer) are linked to each other.

  A cosmetic change joins the set of the newest update in its window that changed
  something real, and never links two sets.

  So an update that touches any doc still pending in an open set joins that set, and an
  update that touches none starts a new one. A set's **key** is the open set's key; if
  a component contains several open sets, the one with the lowest PR number survives
  and the others are **absorbed** (their PRs closed, §8.3). Without an open set, the
  most recently rejected set in the component lends its key, so its rejection memory is
  found again. Otherwise a new set's key is the first 12 hex digits of its oldest spec
  update. `group_by = "system"` (one set per
  top-level system, keyed by its id, §1 Group) and `"single"` (one set, `all`) are
  also available.
- Each set `s` owns one branch, `<branch_prefix>sync/<s'>`. `s'` is `s` lowercased,
  with every character outside `[a-z0-9-]` replaced by `-` and leading or trailing `-`
  trimmed. A 6-hex hash of `s` is appended when that changes `s`.
- `P_s` is the set's pending changes at `B`, each carrying its flags (actionable,
  cosmetic, report-only, blocked).
- The **desired state** `D_s` maps each id of an *actionable, non-blocked* change in
  `P_s` to its digest (40 hex), or to `null` for removals. With `sync.cosmetic =
  "auto-lock"`, cosmetic changes aren't actionable. They never trigger work on their
  own, and ride along in the set's next commit.
- The **marker** has this schema:
  `{"v":1,"group":s,"desired":D_s,"outcome":"implemented"|"verify_failed"|"agent_failed"|"no_changes"|"rejected","regenerations":n,"attempted_at":RFC3339,"closed_by":null|"scripture"}`
  (`group` holds the set key). The publisher computes every field itself, never from
  the report. Markers larger than 16 KB are refused at render time.
  - It is recorded in two places: the `Scripture-State` trailer of the branch tip
    commit, and last in the PR body as `<!-- scripture:state … -->` (the fallback). The
    trailer is authoritative when the tip is a bot commit in `B..br` and its `group`
    is `s`.
  - Readers MUST parse only the last marker, MUST enforce the schema, and MUST cap it
    at 16 KB.
  - `regenerations` counts conflict regenerations for the same `D_s`, and resets when
    `D_s` changes.

#### 8.2 Observations and others' commits

`decide(s)` is a pure function of **observations** that any phase can gather for
itself:

- the base tip `B`, the change sets at `B` (§8.1), and `P_s`;
- `br`, the tip of `branch(s)`, and the commits in `B..br` (parents, tree, author and
  committer);
- the open PR for `branch(s)`: its number, labels and body marker;
- the closed PRs for `branch(s)`, ordered by `closed_at`, each with its merged flag
  and head SHA;
- whether `merge-check(B, br)` conflicts, and whether every conflict is in
  `scripture.lock`;
- whether new changes can be **stacked** on `br`: they can't when someone else's
  commits on the branch change spec files, the lock or protected paths (for a merge
  commit, what differs from the clean merge of its parents), or when merging `B` into
  `br` conflicts outside `scripture.lock`;
- whether an update absorbed this open set into another;
- the `--retry` set.

Markers whose `group` is not `s` are ignored wherever they are read. `M` (the marker
the decision reads) is the trailer of the newest Scripture commit in `B..br`; the PR
body's marker is used only when the branch has no Scripture commit.

The **bot identity** is configuration, read from `scripture.toml` at `B` by both
phases, so they always agree: with `github.bot_login` set (`<app-slug>[bot]`), it is
that login with email `<id>+<login>@users.noreply.github.com`, where `<id>` is resolved
through the forge; failing to resolve it is exit 2, never a fallback. Otherwise it is
`github.bot_name`/`github.bot_email`.

A commit in `B..br` is **someone else's** (a person's or another agent's) unless both
its author and its committer equal the bot identity. A merge commit whose tree equals
the clean merge of its parents (`git merge-tree --write-tree`) is **mechanical** and
never counts. Others' commits are never discarded: new changes are stacked on top of
them. The label `scripture:regenerate` asks for the branch to be rebuilt from `B`
instead: others' commits are then archived (§8.4), and the label is removed.

#### 8.3 The decision

```
let consumed = not PR and br == head SHA of a merged PR for branch(s)     # squash/rebase/merge
let others   = br has others' commits in B..br and not consumed
let ahead    = B..br non-empty and not consumed
let M        = trailer marker of br's tip if it is a bot commit, else PR body marker

if PR and the set was absorbed into PR #n: Absorbed (archive others' commits, close
   the PR with a pointer to #n, delete the branch)
if PR and an id in M.desired has a change that is non-actionable for a *transient*
   reason (blocked by validation errors, load-frozen, or a held removal):
    Hold: label needs-attention, comment once; no stack, no close
if D_s is empty (nothing actionable):
    if PR and not others: Close(PR, superseded; marker closed_by=scripture) + DeleteBranch
    elif PR: Hold (label needs-attention)
    elif br and not others: DeleteBranch                      # leftovers, consumed branches
    else: Nothing                                             # others' unmerged work, no PR
if PR:
    if PR has label scripture:regenerate: Regenerate(forced), archiving first if others
    if M.desired == D_s and s ∉ --retry:
        if every conflict with B is in scripture.lock and stackable: MergeBase   # no agent
        if not others and merge-check(B, br) conflicts:
            if M.regenerations < max_regenerations: Regenerate(conflict)
            else: Hold (label needs-attention: "conflicts with base")
        else: Refresh (labels/marker only, if they differ)                  # I4: usually no writes
    if stackable: Stack                                       # new changes join the open PR
    elif not others: Regenerate(spec change)                  # nothing of anyone else's to keep
    else: Hold ("can't stack new changes: <why>")
if last unmerged closed PR (not closed_by=scripture) has desired == D_s and s ∉ --retry:
    Nothing                                                   # rejected by a reviewer
if br and not others and ahead and M.desired == D_s and s ∉ --retry: OpenPr(br)   # crash/403 recovery
Regenerate(spec change | forced if s ∈ --retry), archiving first if others   # §8.4
```

Hold is decided only with an open PR, which carries the label and the explanation.
Without a PR, others' unmerged commits are archived and the set regenerated, so a
closed PR can't silently block its set forever (I9).

**MergeBase** commits `M` (below) on top of `br`, `-p <br> -p B`, with the current
marker, and pushes it as a fast-forward: sibling sets merging their locks can't leave
a PR unmergeable, and no agent runs. **Absorbed** is executed only after the surviving
set's PR implements the whole component in this run (a stack or regeneration whose
outcome isn't `agent_failed`/`rejected`, or an up-to-date PR whose marker equals its
desired state). Until then the absorbed PR stays open.

Every **Stack** and **Regenerate** counts against `max_groups_per_run`, the run
budget and the deadline before it starts. If none of them allows it, the set is
reported as deferred. Sets are processed in this order:

1. sets with no PR and pending work;
2. then by `attempted_at`, oldest first;
3. then by key.

#### 8.4 Archiving

Before a branch with others' unmerged commits is overwritten (a forced regeneration,
a regeneration after its PR was closed) or deleted (an absorbed set), its tip is
pushed to `<branch_prefix>archive/<s'>/<sha7>` with lease "must not exist", and the PR
(if any) gets a comment. A consumed branch (§8.3) needs no archive: its content
reached the base, and the merged PR keeps its commits.

#### 8.5 Two phases

Reconcile runs as **implement** (agent; read-only credentials) and **publish** (no
agent; write credentials), in separate jobs in CI. Locally, `scripture reconcile`
runs both in one process. The validator always runs
([ADR-0010](../docs/plan/decisions/0010-two-phase-reconcile.md)). Each phase computes
the change sets itself (§8.1).

- **Implement**
  1. Observe and `decide` each set. `reconcile` refuses the `print` runner (it
     implements nothing) except with `--dry-run`, and checks the runner once before
     starting any set.
  2. Record `{group, base_sha, started_at}` in the plan's `started` list, and rewrite
     `plan.json`, **before** the agent runs. Deferred sets are recorded in `deferred`
     with their reason, and the observed `B` as `base_sha`.
  3. For each `Regenerate`, create a fresh detached worktree of `B` and run the apply
     transaction for `P_s` (§7 steps 4–9). For each `Stack`, compute **`M`**, the
     branch with the base merged in: the tree of `merge-tree --write-tree B br` with
     `scripture.lock` replaced by `L_M` = `B`'s lock plus every entry the branch changed
     relative to the merge base (conflicts are allowed only in the lock). Implement and
     publish compute `M` with the same function. Commit it as the bot, create the
     worktree there, and run the transaction for the set's changes that are pending
     **against `L_M`** (the delta since the PR's branch), so the agent builds on the
     PR's code. `--deadline` bounds every agent invocation and verification command.
  4. Stage and validate the result (§7 step 10) and commit it as a **tree carrier**.
  5. Scan the report and every blob the carrier adds or changes for the credentials
     the job holds (§8.7).
  6. Any failure in steps 3–5 (an internal error, a staging rejection, a credential)
     replaces the carrier with an empty commit on `B` and an `agent_failed` report
     carrying only Scripture's own explanation; the loop continues with the next set.
  7. Emit `plan.json` (`scripture.plan/v1`) with one entry per attempted set:
     `{group, base_sha, carrier, stacked_on?, desired, report}`, where `stacked_on` is
     the tip a stack built on and `desired` the set's `D_s` as implement computed it.
     The report holds the outcome, per-entity status, raw summary and notes,
     verification results, guard violations, cost and turns.
  8. Emit `bundle.git` containing only the carriers (with their history back to the
     bases, which are the only prerequisites).

  Nothing else in the plan is trusted. Publish loads it leniently: a malformed entry
  is dropped with a warning, and an unusable plan or bundle degrades to "no carriers"
  (exit 5), so non-agent decisions for every set still execute.
- **Publish**
  1. Fetch `B`, `<prefix>sync/*` and the PR state **itself** (before importing the
     bundle, whose prerequisites must be present).
  2. Re-run `decide` on its own observations, for the sets **it** computed (pending at
     `B`, or with a `sync/*` branch). Plan entries for other sets are ignored.
  3. For a `Stack` or `Regenerate` decision, require all of the following:
     - a plan entry for `s` whose carrier is the tip of the bundle's
       `refs/scripture/carrier/<s'>`;
     - `stacked_on` equal to the tip publish observed for a `Stack`, and absent for a
       `Regenerate`;
     - the entry's `desired` equal to publish's own `D_s` (both phases worked on the
       same change set);
     - `base_sha` on `B`'s first-parent chain;
     - no protected path (including `scripture.toml`) differs between `base_sha` and
       `B`;
     - `D_s(base_sha) = D_s(B)`.

     A plan that fails any of these is *stale*: skipped, safe to retry. A stack whose
     report says `agent_failed` isn't validated or used at all: publish records failure
     memory with the tip's tree. Otherwise validate the carrier (§8.6), using `B`'s
     configuration (and `M`, computed by publish itself, for a stack). An *invalid* carrier is remembered:
     publish pushes a commit with marker `outcome: "rejected"` and the reason, and
     opens or updates a `scripture:failed` PR. For a regeneration its tree is
     `base_sha`'s; for a stack it is the observed tip's (the PR keeps implementing
     what it already did). It is not retried until `D_s` changes or `--retry s`.
  4. Build its own commit, with the canonical message and the marker computed from
     `D_s` and the report outcome, under the bot identity: `git commit-tree <carrier
     tree> -p <base_sha>` for a regeneration; for a stack, `-p <tip> -p <base_sha>`
     (just `-p <tip>` when `base_sha` is already in the branch, or for failure memory,
     whose tree is the tip's).
  5. Push with a lease on the tip **it** observed. A stack is a fast-forward of the
     PR's branch; only a regeneration rewrites it.
  6. Every other action (close, absorb, label, comment, delete, open, refresh) comes
     from the publisher's own decision and templates. Bodies list the set's spec
     updates, and embed the report's text only in sanitised fences (§8.7).
  7. A `Stack` or `Regenerate` without a plan entry:
     - if `started` names the set at the same `B`, implement died mid-set: publish
       records **failure memory** itself (marker `outcome: "agent_failed"`, a
       `scripture:failed` PR explaining it; the tree is `B`'s, or the tip's for a
       stack), so the agent isn't paid for again until `D_s` changes or `--retry s`;
     - if `deferred` names it, it is reported as deferred;
     - if the plan's `base_sha` is `B` (both phases saw the same base), the phases
       disagreed, typically because the PR changed between the jobs: a warning;
     - otherwise the plan is stale: skipped, picked up next run.

     All of these leave the set untracked for I9.
  8. `--retry` reaches publish through the publisher's own input (the workflow-dispatch
     value), never through the plan.
  9. Deletions use `git push --force-with-lease=<ref>:<observed> <remote> :<ref>`, and
     only on `sync/*` branches without others' unarchived commits.
  10. The implement phase exits 0 whenever it wrote a plan. Per-set outcomes travel in
      the plan. It rewrites `plan.json` before and after every set, so a timeout still
      publishes finished work and leaves failure memory for the unfinished set.

`scripture sets` reports, read-only, the same observations and decisions: each set's
documents, spec updates, PR and merge status.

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
  in canonical bytes), and `D = D_s(base_sha)` with its `P_s`. Then:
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
    the lock changed. For a stack, "changed" is measured against the observed tip,
    ignoring spec files and content identical to `B`'s (it arrived with the merge).

For a stack, `T` contains the PR's earlier work. The structural rules above (spec,
protected paths, symlinks, `.git`, case collisions) cover the whole tree against `B`,
which is why branches whose others' commits change spec or protected files aren't
stacked on (§8.2). What the attempt itself did is measured against `M`, which publish
computes itself:

- the size cap, and `no_changes` (`T` equals `T_M` outside the lock), use the diff
  from `T_M`;
- the lock predicate uses `L_M` in place of `L0`, and the set's changes pending
  against `L_M` in place of `P_s`: `agent_failed` means `L1 = L_M`, and code hints are
  checked against `L_M` and the files changed from `T_M`;
- **others' work survives**: for every path someone else's commits changed on the
  branch, `T` must not hold the content it had at the merge base (a revert of their
  change).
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
| Agent fails | Local: exit 3, lock untouched. Reconcile: a PR with `outcome=agent_failed`, labelled `scripture:failed`; a failed stack leaves the PR's content as it was. Not retried until `D_s` changes or `--retry s` |
| Verification fails after fix attempts | Lock updated; PR labelled `scripture:failed`; exit 4 |
| Shallow clone | `reconcile` exits 2 (`fetch-depth: 0` required); `status`/`diff` warn and mark changes `previous_unavailable` |
| Spec has load errors | Affected entities are frozen (never removed). While an id may be hidden, every removal is report-only. Sets whose PR covers a now-blocked id are held |
| Push rejected / PR creation forbidden | The set fails (exit 5). If the branch was pushed, the next run opens its PR without re-running the agent |
| Plan entry missing, stale or invalid | Publish skips the set and reports it. The next run converges; I9 flags it if it doesn't |
| Implement killed mid-set (timeout, lost runner) | The `started` record lets publish leave failure memory (a `scripture:failed` PR); no agent re-run until `D_s` changes or `--retry s` |
| Agent output contains a credential | Discarded in implement; an `agent_failed` PR says so; nothing from it is pushed or uploaded |
| A spec update changes docs still pending in an open PR | Stacked onto that PR: the agent implements only the delta on top of its branch, and merging the PR lands the whole set |
| A spec update changes docs from two open sets | The sets combine: the older PR absorbs the newer one, which is closed with a pointer |
| Someone (a person or an agent) commits to a set's branch | Kept; later changes stack on top. Held only if their commits change spec, lock or protected files, or the branch conflicts with the base outside the lock. A carrier that reverts their changes is rejected |
| A PR conflicts with the base only in `scripture.lock` (a sibling set merged first) | MergeBase: Scripture merges the base in and resolves the lock, without an agent |
| A stack fails (agent, staging, credential) | The PR keeps its content; failure memory records the attempt |
| A set's branch was squash- or rebase-merged and not deleted | The branch is consumed: deleted when nothing is pending, a new set otherwise |
| A PR with others' commits was closed unmerged, then the spec changes | Others' commits are archived (§8.4), then the set is regenerated |
| Base moves during a run | Re-fetched before each set; pushes use leases; next run converges |
| Agent makes no code changes | Lock-only commit (`outcome=no_changes`); the PR says no code changes were necessary |

## Acceptance criteria

- [ ] Each invariant I1–I9 has a named test ([testing plan](../docs/plan/10-testing.md)).
- [ ] The counterexamples in the [round-1](../docs/plan/reviews/round-1.md) and [round-2](../docs/plan/reviews/round-2.md) reviews are regression tests.
