---
kind: class
implements: [store]
code: [todo/store.py]
---

# Memory store

A [Store](./store.md) that keeps items in a dictionary. Not persistent.

## Responsibilities

- Implement the store contract exactly, in memory.

## Behavior

- Ids come from a counter that starts at 1 and only increases.
