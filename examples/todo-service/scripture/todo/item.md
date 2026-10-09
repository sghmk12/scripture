---
kind: data
code: [todo/item.py]
---

# Item

One todo item. Immutable: changing an item produces a new value.

## Fields

| Name | Type | Notes |
|------|------|-------|
| `id` | `int` | Assigned by the store, starting at 1, never reused |
| `title` | `str` | Trimmed; must not be empty |
| `done` | `bool` | Defaults to `false` |

## Invariants

- Constructing an item with an empty or whitespace-only title raises `ValueError`.
