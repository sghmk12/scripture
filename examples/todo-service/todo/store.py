from typing import Protocol

from .item import Item


class Store(Protocol):
    """The storage contract (scripture/todo/store.md)."""

    def add(self, title: str) -> Item: ...
    def complete(self, item_id: int) -> Item: ...
    def list(self, include_done: bool = True) -> list[Item]: ...


class MemoryStore:
    """In-memory Store (scripture/todo/memory-store.md)."""

    def __init__(self) -> None:
        self._items: dict[int, Item] = {}
        self._next = 1

    def add(self, title: str) -> Item:
        item = Item(self._next, title.strip())
        self._items[item.id] = item
        self._next += 1
        return item

    def complete(self, item_id: int) -> Item:
        if item_id not in self._items:
            raise KeyError(item_id)
        item = Item(item_id, self._items[item_id].title, True)
        self._items[item_id] = item
        return item

    def list(self, include_done: bool = True) -> list[Item]:
        items = sorted(self._items.values(), key=lambda i: i.id)
        return [i for i in items if include_done or not i.done]
