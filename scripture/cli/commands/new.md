---
kind: command
implements: [spec-format]
uses: [core/config, core/workspace]
code: [crates/scripture-cli/src/commands/new.rs]
---

# new

Scaffolds an entity file from a kind template ([spec format §8](../../spec-format.md)).

## Usage

```
scripture new <kind> <id> [--title <title>] [--folder] [--active]
```

## Behavior

1. Validate `<kind>` against the registry (an unknown kind exits 2 with suggestions)
   and `<id>` against the id rules.
2. The target path is `<id>.md`, or `<id>/README.md` with `--folder`. Refuse to
   overwrite a file or an existing id.
3. Template: `_templates/<kind>.md`, else the kind's `template`, else the built-in one.
   Substitute `{{id}}`, `{{name}}`, `{{title}}` and `{{kind}}`. Write `status: draft`
   unless `--active` (onboarding existing code).
4. Print the created path.

## Acceptance criteria

- [ ] `new class billing/invoice` creates `scripture/billing/invoice.md` with `kind: class` and `status: draft`.
