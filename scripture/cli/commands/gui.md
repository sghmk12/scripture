---
kind: command
uses: [desktop]
code: [crates/scripture-cli/src/commands/gui.rs]
---

# gui

Launches the [desktop app](../../desktop/README.md) on the current workspace.

## Usage

```
scripture gui [<path>]
```

## Behavior

1. Resolve the spec root, or use `<path>`.
2. Find `scripture-desktop`, first next to the running executable, then on `PATH`.
3. Spawn it detached, with the spec root as its argument, and return immediately.
4. If it isn't found, print install instructions and exit 2 (environment error).

## Acceptance criteria

- [ ] Returns within 100 ms, without waiting for the GUI to exit.
