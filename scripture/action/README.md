---
kind: service
uses: [cli/commands/reconcile, cli/commands/publish, cli/commands/check]
code: [action.yml]
---

# GitHub Action

A composite action that packages `scripture` for GitHub Actions
([08 §3](../../docs/plan/08-github-integration.md)).

## Responsibilities

- Install `scripture`:
  - `version: source` (default) runs `cargo install --path` from the action's own
    pinned tree, with the cache restored and saved **before** any agent step;
  - a release version is downloaded and verified (M6).
- Install Claude Code (pinned, `--ignore-scripts`), only for `reconcile` and before
  any secret is in the environment.
- Run the command, with the tokens mapped only into that step's environment and the
  command passed through `env`.
- Hand off the plan artefact between the implement and publish jobs. Upload summaries
  and logs (and transcripts, if opted in) with 7-day retention.

## Interface

Inputs: `command`, `version`, `github-token`, `anthropic-api-key`, `claude-version`,
`retry`, `allow-large`, `upload-transcripts`, `working-directory`. Outputs: `summary` (path to
`summary.json`).

## Acceptance criteria

- [ ] `command: check --format github` works on `ubuntu-latest` and `macos-latest` without secrets.
