# Troubleshooting

| Message | Meaning | Fix |
|---------|---------|-----|
| `no Scripture workspace found` | No `scripture.toml` here or above | `scripture init`, or pass `--root` |
| `this workspace requires Scripture X` | `requires` in `scripture.toml` excludes this binary | Install the matching version |
| `the working tree has changes outside the spec` | `apply` needs to attribute changes to the agent | Commit/stash, or `--allow-dirty` |
| `N changes are pending, more than sync.max_changes` | The large-change guard | Onboarding? `scripture lock --all`. Otherwise narrow with ids or `--allow-large` |
| `Claude Code X is too old` | `--permission-prompts` needs ≥ 2.1.259 | `npm install -g @anthropic-ai/claude-code@latest` |
| `guard: agent modified spec file … (restored)` | The agent touched the spec; it was reverted (copies under the run dir's `reverted/`) | Nothing. Consider tightening the instructions |
| `S004 broken-relation` | A ref doesn't resolve | Fix the id/path; see the hint |
| `S023 shadowed-ref` | A bare name resolved to a nearer entity than you may expect | Write the absolute id |
| `S026 digest-mismatch` | A spec file's git blob differs from its LF-normalised content | `git add --renormalize scripture/` |
| `reconcile needs full history` | Shallow clone in CI | `actions/checkout` with `fetch-depth: 0` |
| PR labelled `scripture:needs-attention` | Spec moved on but a human committed to the bot branch, or the PR covers entities that now have errors | Finish by hand + `scripture lock`, or add `scripture:regenerate` |
| PR labelled `scripture:failed` | The agent or verification failed, or publish rejected the output | Read the PR body and run artefacts; fix and dispatch with `retry` |

Run artefacts (prompts, transcripts, `summary.json`, `verify.log`) are in
`$XDG_STATE_HOME/scripture/runs/` locally (default `~/.local/state`), and uploaded as
workflow artefacts in CI.
