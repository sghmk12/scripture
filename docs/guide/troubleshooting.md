# Troubleshooting

| Message | Meaning | Fix |
|---------|---------|-----|
| `no Scripture workspace found` | No `scripture.toml` here or above | `scripture init`, or pass `--root` |
| `this workspace requires Scripture X` | `requires` in `scripture.toml` excludes this binary | Install the matching version |
| `the working tree has changes outside the spec` | `apply` needs to attribute changes to the agent | Commit/stash, or `--allow-dirty` |
| `N changes are pending, more than sync.max_changes` | The large-change guard | Onboarding an existing codebase (empty lock)? `scripture lock --all`. Otherwise narrow with ids, pass `--allow-large`, or dispatch the workflow with `allow-large` (never `lock --all`: it would record unimplemented specs as implemented) |
| `::error::… without a tracked pull request (sync model I9)` | A group has had pending work for over `github.stale_after_hours` without a PR | Read the run table's detail for the group: deferred by limits, the large-change guard, a skipped plan. Fix the cause or dispatch with `retry` |
| `could not resolve github.bot_login` | The login in `scripture.toml` doesn't exist | Use the App's bot login, `<app-slug>[bot]` |
| `Claude Code X is too old` | `--permission-prompts` needs ≥ 2.1.259 | `npm install -g @anthropic-ai/claude-code@latest` |
| `guard: agent modified spec file … (restored)` | The agent touched the spec; it was reverted (copies under the run dir's `reverted/`) | Nothing. Consider tightening the instructions |
| `S004 broken-relation` | A ref doesn't resolve | Fix the id/path; see the hint |
| `S023 shadowed-ref` | A bare name resolved to a nearer entity than you may expect | Write the absolute id |
| `S026 digest-mismatch` | A spec file's git blob differs from its LF-normalised content | `git add --renormalize scripture/` |
| `reconcile needs full history` | Shallow clone in CI | `actions/checkout` with `fetch-depth: 0` |
| PR labelled `scripture:needs-attention` | New spec changes couldn't be stacked (the branch edits spec or protected files, or conflicts with the base outside the lock), or the PR covers entities that now have errors | Move spec edits to `main` or resolve the conflict, or add `scripture:regenerate` to rebuild from the base |
| A PR was closed with "Combined into #n" | A spec update touched docs from two change sets | Nothing: #n now implements both |
| PR labelled `scripture:failed` | The agent or verification failed, or publish rejected the output | Read the PR body and run artefacts; fix and dispatch with `retry` |

Run artefacts (prompts, transcripts, `summary.json`, `verify.log`) are in
`$XDG_STATE_HOME/scripture/runs/` locally (default `~/.local/state`), and uploaded as
workflow artefacts in CI.
