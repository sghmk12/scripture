---
kind: utility
uses: [item]
code: [todo/format.py]
---

# Format

Text rendering of [items](./item.md).

## Functions

### `render(items) -> str`

One line per item, in the given order: `[x] <id> <title>` for completed items,
`[ ] <id> <title>` otherwise, joined with newlines.
