---
kind: class
implements: [ux]
uses: [app-state, watcher, core/status, core/differ]
code: [crates/scripture-desktop/src/views/changes.rs, crates/scripture-desktop/src/sets.rs]
---

# Changes view

Pending changes against the lock, as `scripture status` / `diff` show them, grouped by
change set with each set's merge status, as `scripture sets` shows them.

## Responsibilities

- **List** (left): pending changes, with cosmetic and report-only markers and counts in
  the mode tab ("Changes (3)"). Each row carries its kind marker (A/M/R/D).
  - **By change set**, when the merge status is available: one header per change set
    ([sync model](../sync-model.md) §8.1), in the CLI's order. A header shows the short
    set key, the PR number as an external link (opened in the browser), the one-line
    status, and the set's spec updates (short sha and truncated subject). The set's
    pending changes are listed under it. Its documents that are not pending in this
    checkout are named on one muted line. Pending changes that no set names are listed
    under "Not yet in a change set (uncommitted or unmerged edits)".
  - **Flat**, otherwise: grouped by kind, then by id, as before. One muted line above it
    says why: "Checking merge status…" while the first check runs, else "Merge status
    unavailable: \<reason\>". The reasons are: scripture not found, no git repository,
    not signed in to GitHub, the remote can't be reached, the CLI has no `sets`
    command, timeout, a non-zero exit (its error message, with URL credentials
    hidden), or unexpected output. Where it helps, the line adds "(run `scripture sets`
    in a terminal to see why)".
- **Detail** (right): semantic summary (sections, relations, frontmatter changes) and
  the unified diff, coloured by line type, in a monospace scroll area. Old content is
  requested from the loader by digest and shows a spinner until it arrives. A missing
  blob shows "previous version unavailable".
- A "View entity" button navigates to Docs mode.
- **Merge status source.** `scripture sets --format json`, run in the repository root
  (with `--root` set to the spec root). The binary is the `scripture` next to the
  running `scripture-desktop` (`scripture gui` launches it from the same install), else
  the first one on `PATH`. The JSON is parsed leniently: unknown fields are ignored,
  and missing optional ones get defaults.

## Behavior

- An empty state explains what pending means and shows `scripture apply` as the next
  step.
- The command needs git, the network and a GitHub token. So it runs on its own
  short-lived thread, never on the UI thread, and is killed after 30 s. Git prompts are
  disabled. When the result arrives, the app requests exactly one repaint.
- **When it runs.**
  - Once when a workspace is loaded. A workspace without git never runs it.
  - Once per explicit reload (⌘R, F5, ⟳). A reload during a run queues a single
    re-run.
  - After a file-watcher reload, only when the last run started 60 s ago or more.
- A later check keeps showing the previous result until the new one arrives. Results
  for a workspace that is no longer open are dropped.
- The status is display-only. The app never runs `reconcile` or `publish` and never
  acts on a PR. `scripture sets` itself only fetches from the remote.
- Failures are never modal: the flat list and the one muted line are the whole
  fallback.

## Acceptance criteria

- [ ] Editing a locked entity in an external editor makes it appear here after reload.
- [ ] With an injected `scripture sets` result, pending changes render under their set
      headers (key, PR link, status, spec updates). The rest render under "Not yet in a
      change set (uncommitted or unmerged edits)", and clicking the PR number opens its
      URL in the browser.
- [ ] When the command is missing, fails, times out or prints bad JSON, the flat list
      shows with exactly one muted "Merge status unavailable: …" line, and no modal.
- [ ] The command runs at most once per workspace load or explicit reload. File-watcher
      reloads run it at most once every 60 s, and it never runs on the UI thread.
