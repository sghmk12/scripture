# Governance

Scripture is an open-source project maintained by [@sghmk12](https://github.com/sghmk12)
(the **maintainer**). Anyone may propose changes by pull request. The maintainer
reviews and approves every merge.

## Decision making

- The maintainer is the sole code owner (`.github/CODEOWNERS`). Every PR needs the
  maintainer's approval and green CI.
- Significant design changes start as an issue or a PR against the spec, and are
  recorded as an ADR in [`docs/plan/decisions`](docs/plan/decisions/README.md).
- New maintainers may be invited as the project grows. This document will then
  describe how they are added.

## Spec-first development (we use Scripture on itself)

This repository is specified in Scripture: see [`scripture/`](scripture/README.md).

1. **Behaviour changes start in the spec.** A PR that changes behaviour updates the
   relevant entity, and the contract if the format or sync semantics change. A PR may
   carry spec + code together (the local `scripture apply` loop), or the spec alone.
2. **Spec and lock stay consistent.** CI runs `scripture status --check --since
   origin/main`. It fails only when a PR changes an entity's spec **and** code outside the
   spec without recording the implementation (`scripture lock <ids>`, or `scripture
   apply`, which does it). Spec-only PRs pass. Their implementation follows.
3. **Code-only PRs** (refactors, fixes that don't change specified behaviour, tests,
   docs) are welcome, and need no spec change.
4. **Unbuilt functionality is `status: draft`.** When a milestone lands, its entities
   become `active` and are locked in the same PR. `scripture ls --status draft` is
   therefore the list of remaining work.
5. **Automated implementation PRs** (reconcile) will be enabled on this repository
   after M4, with a dedicated spend-limited key and `max_run_budget_usd` set. They are
   reviewed like any other PR.

## Licensing of contributions

Scripture is licensed under [Apache-2.0](LICENSE). Under §5 of the licence,
contributions you submit are licensed under the same terms (inbound = outbound). There
is no CLA. A `Signed-off-by` line ([DCO](https://developercertificate.org/)) is welcome
but not required.

## Code of conduct

Participation is governed by the [Code of Conduct](CODE_OF_CONDUCT.md).
