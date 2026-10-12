# Scripture — Implementation Plan

> **Status:** Revision 5, accepted for v0.1 after five staff-review rounds ([1](reviews/round-1.md), [2](reviews/round-2.md), [3](reviews/round-3.md), [4: sign-off and code review](reviews/round-4.md), [5: change sets and stacking](reviews/round-5.md)) · **Owner:** [@sghmk12](https://github.com/sghmk12)

Scripture inverts how engineers work with coding agents. Today an engineer prompts an
agent, the agent writes a feature, and documentation is produced after the fact (if at
all). With Scripture, engineers author **object-oriented specifications**: one Markdown
file per system, module, class, interface or utility, linked together into a graph that
lives beside the codebase. Every committed change to that graph becomes an
**implementation pull request**, written by an agent and reviewed by a human.

Read this plan top to bottom once, then use it as a reference.

| #  | Document | What it answers |
|----|----------|-----------------|
| 01 | [Vision](01-vision.md) | Why Scripture exists; goals, non-goals, success metrics |
| 02 | [Workflows](02-workflows.md) | What engineers do, end to end |
| 03 | [Architecture](03-architecture.md) | Crates, boundaries, data flow, performance budgets |
| 04 | [Spec format](04-spec-format.md) | Rationale. **Normative contract:** [`scripture/spec-format.md`](../../scripture/spec-format.md) |
| 05 | [Sync model](05-sync-model.md) | Rationale. **Normative contract:** [`scripture/sync-model.md`](../../scripture/sync-model.md) |
| 06 | [Agent integration](06-agent-integration.md) | Runner contract, prompt contract, guardrails, verification |
| 07 | [Desktop GUI](07-desktop-gui.md) | Rationale, limitations, spike gate. **UX contract:** [`scripture/desktop/ux.md`](../../scripture/desktop/ux.md) |
| 08 | [GitHub integration](08-github-integration.md) | Action, workflow, tokens, PR lifecycle |
| 09 | [Security](09-security.md) | Threat model and mitigations |
| 10 | [Testing](10-testing.md) | Test pyramid, fixtures, CI gates |
| 11 | [Distribution](11-distribution.md) | Binaries, installers, versioning, releases |
| 12 | [Milestones](12-milestones.md) | Phased delivery with exit criteria |
| 13 | [Risks & open questions](13-risks-and-open-questions.md) | What could go wrong; what is undecided |
| —  | [Decision records](decisions/README.md) | ADRs for the load-bearing choices |
| —  | Reviews: [round 1](reviews/round-1.md) · [round 2](reviews/round-2.md) · [round 3](reviews/round-3.md) · [round 4](reviews/round-4.md) · [round 5](reviews/round-5.md) | Staff review findings and how each was resolved |

## Contracts and component designs live in the spec

Scripture is specified in Scripture. The **normative contracts** (spec format, sync
model, desktop UX) and every **component design** (responsibilities, interfaces,
invariants, acceptance criteria) are entity files under
[`/scripture`](../../scripture/README.md). The components declare `implements:` on the
contracts they realise, so editing a contract raises impact on exactly those
components ([ADR-0012](decisions/0012-normative-contracts-in-the-spec.md)). This
directory holds the rationale, sequencing and history. It deliberately does not
restate interfaces. Anything stated twice is a bug.

## Conventions

- The key words MUST, MUST NOT, SHOULD, SHOULD NOT and MAY in documents marked
  **Normative** are to be interpreted as described in RFC 2119.
- "Spec" means the Markdown sidecar directory. "Code" means everything else in the
  repository. "Agent" means an external coding agent process (e.g. Claude Code).
- Paths in examples are POSIX-style. Scripture normalises paths on Windows.
