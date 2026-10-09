from .item import Item


def render(items: list[Item]) -> str:
    """One line per item: `[x] 3 Buy milk` (scripture/todo/format.md)."""
    return "\n".join(f"[{'x' if i.done else ' '}] {i.id} {i.title}" for i in items)
