---
kind: interface
uses: [item]
code: [todo/store.py]
---

# Store

The storage contract for [items](./item.md).

## Contract

- `add(title) -> Item`: trims the title, assigns the next id, stores and returns the item.
- `complete(id) -> Item`: marks the item done and returns it; raises `KeyError` for unknown ids.
- `list(include_done = true) -> [Item]`: items in ascending id order, optionally without completed ones.

## Acceptance criteria

- [ ] Ids are assigned in increasing order starting at 1.
- [ ] Completing an unknown id raises `KeyError`.
