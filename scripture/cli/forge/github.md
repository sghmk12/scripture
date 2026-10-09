---
kind: class
implements: [forge]
code: [crates/scripture-cli/src/forge/github.rs]
---

# GitHub forge

The [Forge](./README.md) over GitHub REST v3, for github.com and GHES
([08 §4, §6](../../../docs/plan/08-github-integration.md)).

## Responsibilities

- Resolve the repository: `GITHUB_REPOSITORY`, else the `origin` URL (https, ssh, or
  scp-like, with or without `.git`).
- Resolve the API base: `GITHUB_API_URL`, else `https://api.github.com` for
  github.com, or `https://<host>/api/v3` for GHES.
- Resolve the token: `SCRIPTURE_GITHUB_TOKEN`, then `GITHUB_TOKEN`, then `GH_TOKEN`,
  then `gh auth token --hostname <host>`. A token is never sent to any other host.
- Make JSON requests with `ureq` (rustls), using the `Accept`, `X-GitHub-Api-Version`
  and `User-Agent` headers.

## Behavior

| Method | Endpoint |
|--------|----------|
| `default_branch` | `GET /repos/{o}/{r}` |
| `find_open_pr` | `GET /repos/{o}/{r}/pulls?state=open&head={o}:{head}` |
| `find_last_closed_pr` | `GET …/pulls?state=closed&head={o}:{head}&per_page=100`, max by `closed_at` |
| `create_pr` / `update_pr` | `POST` / `PATCH /repos/{o}/{r}/pulls[/{n}]` |
| labels | `POST /issues/{n}/labels` (creates missing labels via `POST /labels`); `DELETE /issues/{n}/labels/{name}` (404 = ok) |
| comments | `POST` / `GET /issues/{n}/comments` (paginated via `Link`) |

- **Retries:** secondary rate limits (403/429 with `Retry-After`) wait at most 60 s,
  3 attempts. Primary limits fail fast with the reset time. 5xx is retried twice for
  `GET`. `POST` is never retried blindly.
- **Errors** include the method, path, status and GitHub's `message`, and never the
  token.

## Acceptance criteria

- [ ] Mock-server tests cover pagination, label creation, `Retry-After`, no blind POST retry, and GHES base derivation.
