---
kind: command
implements: [spec-format]
uses: [core/config, core/lockfile]
code: [crates/scripture-cli/src/commands/init.rs, crates/scripture-cli/src/templates/**]
---

# init

Creates a Scripture workspace in the current repository.

## Usage

```
scripture init [--dir <path>] [--github [--mode secure|eval]] [--force]
```

## Behavior

1. The target is `--dir`, by default `<repo root>/scripture`.
2. Refuse if `scripture.toml` already exists there, unless `--force`. `--force`
   rewrites only the files below and never touches entities.
3. Write four files:
   - `scripture.toml`, with `code_root` computed relative to the spec root and
     `requires` pinned to the running minor version;
   - an empty canonical `scripture.lock`;
   - `.gitattributes`;
   - a root `README.md` entity (`kind: system`), which is **locked** so a fresh
     workspace has nothing pending.
4. With `--github`, also write `.github/workflows/scripture-check.yml` and
   `scripture.yml`: the two-job version with `--mode secure` (default), or the
   single-job version with `--mode eval`
   ([08 §2](../../../docs/plan/08-github-integration.md)). Paths are adjusted to `--dir`,
   and the Scripture action is pinned to this binary's release tag (source builds use `main`). Existing files are never overwritten. Print the
   recommended CODEOWNERS lines (T11) instead of writing CODEOWNERS.
5. Print next steps: the onboarding baseline, the local loop, and the CI guide.

## Exit codes

| Code | Meaning |
|------|---------|
| 0 | Created |
| 2 | Already initialised (without `--force`), or not writable |

## Acceptance criteria

- [ ] `init` then `check` exits 0 with no diagnostics.
- [ ] Only the listed files are created (sidecar test).
