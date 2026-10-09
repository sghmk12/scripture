# CI setup (GitHub)

Scripture's CI turns merged spec changes into implementation PRs. Pick a mode.

## Evaluation mode (5 minutes, less isolated)

```bash
scripture init --github --mode eval
```

1. Add the repository secret `ANTHROPIC_API_KEY`.
2. Settings → Actions → General → enable **"Allow GitHub Actions to create and approve
   pull requests"**.
3. Push a spec change to `main`.

Caveats:

- The agent runs in a job holding a write token.
- PRs opened with `GITHUB_TOKEN` don't trigger your other workflows (so your CI won't
  run on them).

Use secure mode for real work.

## Secure mode (recommended)

```bash
scripture init --github     # --mode secure is the default
```

This writes `scripture-check.yml` and a two-job `scripture.yml`:

- **implement** runs the agent with only the model key and a read-only token.
- **publish** has the App token, runs no agent, re-derives every decision and validates
  the agent's output before pushing.

Setup:

1. **Create a GitHub App** (Settings → Developer settings → GitHub Apps):
   - Permissions: Contents, Pull requests, Issues: **read & write**. **Do not grant
     Workflows.**
   - Install it on the repository.
   - Set repository variable `SCRIPTURE_APP_ID`, and in `scripture/scripture.toml` set
     `[github] bot_login = "<app-slug>[bot]"`. Both jobs read it from the default
     branch, so they agree on which commits are the bot's.
2. **Environments** (Settings → Environments):
   - `scripture-agent`: secret `ANTHROPIC_API_KEY` (ideally a spend-limited key);
     deployment branches: your default branch.
   - `scripture-publish`: secret `SCRIPTURE_APP_PRIVATE_KEY`; deployment branches: your
     default branch.
   - *Private repositories on GitHub Free can't use environments:* use repository
     secrets and delete the `environment:` lines.
3. **Branch protection** on `main`:
   - require reviews and CODEOWNERS for `scripture/**`;
   - make `scripture-check` a required check;
   - give `scripture/scripture.toml` the same owners as `.github/workflows/` (the
     configuration executes in CI).
4. **Toolchain.** Add your language setup and dependency install to the implement job
   (the placeholder comment in `scripture.yml`), so `verify.commands` can run.
5. Avoid restoring Actions caches in other privileged workflows on `main`
   ([why](../plan/09-security.md)).

Bump `sghmk12/scripture@vX.Y.Z` in the workflows together with `requires` in
`scripture.toml`.

## What happens

- One PR per top-level system (`scripture/sync/<group>`), labelled `scripture`.
- A spec change on `main` while the PR is open regenerates the branch, unless a human
  has committed to it. Then the PR is labelled `scripture:needs-attention`. Add
  `scripture:regenerate` to hand it back (your commits are archived to
  `scripture/archive/...`).
- Failures get a `scripture:failed` PR and aren't retried until the spec changes.
  Retry with *Run workflow → retry: `<group>`*.
- Closing a PR unmerged means "not this": Scripture won't reopen it for the same spec.
- Each run's step summary shows a per-group table.
