---
kind: system
code: [todo/**]
---

# Todo service

A minimal service for tracking todo items, used as Scripture's example codebase.

## Purpose

Let a user add items, complete them, and list them as text.

## Responsibilities

- Store items behind a [storage contract](./todo/store.md).
- Render items for display with the [formatter](./todo/format.md).

## Components

The [todo module](./todo/README.md) holds the domain model, storage and formatting.

## Acceptance criteria

- [ ] `python3 -m unittest` passes.
