---
kind: command
uses: [cli/change-sets, cli/decision, cli/forge]
code: [crates/scripture-cli/src/commands/sets.rs]
---

# sets

Shows each [change set](../change-sets.md): its documents, the spec updates behind it,
its implementation PR, and where that PR stands. It's the merge-status view of the
spec: Scripture doesn't mind who reviews or merges (people, agents or both).

## Usage

```
scripture sets [--format text|json] [--remote origin]
```

## Behavior

- Fetch the base and the `sync/*` branches, compute the change sets, and observe and
  decide each set exactly as `reconcile` would, without acting on anything.
- For an open PR, ask the forge for its merge state.
- Print one entry per set with pending work or a PR: key, PR number and URL, a status
  line, the documents, and the spec updates. JSON output (`--format json`) is an array
  of `{set, branch, documents, updates: [{sha, subject}], pr: {number, url,
  merge_state} | null, status}`.

Statuses: `pending: waiting to be implemented`; `open: ready to merge` (or `in
review`, `waiting on reviews or checks`, `checks failing`, `has conflicts with the
base`, `behind the base`, `draft`); `open: new spec changes waiting to be stacked`;
`open: the last implementation attempt failed`; `held: <why>`; `closing: combined
into #n`; `superseded: closing`; `not implementing: <why>`; `branch pushed; PR not
open yet`.

## Acceptance criteria

- [ ] Read-only: no pushes, no forge writes.
- [ ] The status of a set matches the decision `reconcile` would take.
- [ ] A PR the forge reports as `clean` shows as ready to merge.
