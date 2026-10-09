# Scripture guides

| Guide | For |
|-------|-----|
| [Getting started](getting-started.md) | Install, init, first spec, first `apply` |
| [Writing good specs](writing-specs.md) | What belongs in a spec, per kind, at the right granularity |
| [CI setup](ci-setup.md) | GitHub App, environments, workflows, evaluation mode |
| [Configuration reference](../../scripture/spec-format.md#71-scripturetoml) | Every `scripture.toml` key (normative) |
| [Troubleshooting](troubleshooting.md) | Common errors and what they mean |

## Glossary

| Term | Meaning |
|------|---------|
| **Spec root** | The directory containing `scripture.toml`, usually `scripture/` |
| **Entity** | One Markdown file describing one system, module, class, interface, utility, … |
| **Folder entity** | The `README.md` (or `index.md`) that represents its directory |
| **Kind** | An entity's object-oriented role (`system`, `class`, `interface`, …), with expected sections |
| **Relation** | `extends`, `implements` or `uses`, declared in frontmatter |
| **Lock** | `scripture.lock`: for each entity, the spec content the code implements |
| **Pending change** | A difference between the spec and the lock: added, modified, removed or renamed |
| **Cosmetic** | A change with no semantic effect (e.g. re-wrapping). It is locked without an agent run |
| **Frozen** | A lock entry whose entity is a draft or has load errors. It is never treated as removed |
| **Group** | A top-level system. Reconcile keeps one implementation PR per group |
| **Apply** | One local agent run that implements pending changes |
| **Reconcile** | The CI loop that keeps implementation PRs in sync with the spec |
| **Publish** | The CI phase that validates and pushes reconcile's results, holding the write token |
