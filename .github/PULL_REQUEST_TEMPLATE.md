## What & why

<!-- What does this change and why? Link the issue or the spec entity it implements. -->

## Spec

- [ ] This change is described in the spec (`scripture/**`) or the plan (`docs/plan/**`), or neither needs to change.
- [ ] If behaviour changed, the relevant entity file was updated in this PR.

## Checks

- [ ] `cargo fmt --all --check`
- [ ] `cargo clippy --workspace --all-targets -- -D warnings`
- [ ] `cargo test --workspace`
- [ ] `cargo run -p scripture-cli -- check` (dogfood spec still valid)
