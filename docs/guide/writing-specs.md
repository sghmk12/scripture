# Writing good specs

A spec says **what must be true**, precisely enough that two competent engineers would
build compatible implementations. It does not say *how* line by line. Agents and
reviewers fill that in.

## Granularity

| Too vague | Right | Too detailed |
|-----------|-------|--------------|
| "Handles invoices." | "Accumulates line items; totals are computed by the tax calculator; immutable once finalized; `finalize()` fails with `AlreadyFinalized` the second time." | A paragraph per private helper, loop variables, exact log lines. |

Rules of thumb:

- **One entity per thing a reviewer would name.** A class, a module, a public utility, a
  service, an API surface. Private helpers usually live inside their parent's spec.
- **Describe behaviour at the boundary**: inputs, outputs, errors, state transitions,
  invariants. Those are what tests check.
- **Write acceptance criteria as checkboxes.** Agents turn them into tests.
- **Prefer links to repetition.** If `Invoice` uses `TaxCalculator`, link it (`uses:
  [tax-calculator]`) rather than restating its rules.

## Kinds and their sections

| Kind | Use for | Required | Recommended |
|------|---------|----------|-------------|
| `system` | an application or bounded context | Purpose | Responsibilities, Components, Acceptance criteria |
| `module` | a package / namespace | — | Purpose, Contents |
| `class` | a type with behaviour | Responsibilities | Interface, Behavior, Invariants, Acceptance criteria |
| `interface` | a trait / protocol / contract | Contract | Acceptance criteria |
| `utility` | free functions | — | Functions, Acceptance criteria |
| `data` | a schema, DTO, table | Fields | Invariants |
| `service` | a process, worker, integration | Responsibilities | Interface, Behavior (incl. failure modes) |
| `api` | endpoints | — | Endpoints, Errors |
| `event` | messages | — | Payload, Producers and consumers |

`scripture new <kind> <id>` scaffolds these sections. Add project kinds in
`scripture.toml` (`[kinds.command]`, …).

## Relationships

- **Folders = containment.** `billing/README.md` is the `billing` system, and the files
  inside are its members.
- **`extends`**: is-a. Changes to a base flag every descendant as possibly impacted.
- **`implements`**: realises an `interface` (or any `implementable` kind). Changes to
  the interface flag every implementor.
- **`uses`**: depends on. Changes flag direct dependents.
- **Links in prose** are references. They help agents and readers but carry no sync
  semantics.

Refs: a bare name (`tax-calculator`) is looked up from the entity's folder outward. A
path with `/` (`core/serializable`) is absolute. `./x.md` / `../x.md` are relative
paths. Shadowing is reported (S023).

## Lifecycle

- `status: draft`: work in progress, ignored by sync.
- `status: active`: the desired state of the code.
- `status: deprecated`: still desired, scheduled for removal (agents add deprecation
  markers).
- Deleting a file removes the entity, and the agent removes code that exists only for
  it (the PR is labelled `scripture:removal`). Fix references first: removing an entity
  others still `use` is an error.
- **Moving** a file changes its id unless you pin `id:` in frontmatter. Pin before big
  moves.

## Example

See [`examples/todo-service`](../../examples/todo-service/scripture/README.md), and
Scripture's own spec in [`scripture/`](../../scripture/README.md).
