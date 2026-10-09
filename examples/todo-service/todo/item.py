from dataclasses import dataclass


@dataclass(frozen=True)
class Item:
    """A single todo item (scripture/todo/item.md)."""

    id: int
    title: str
    done: bool = False

    def __post_init__(self) -> None:
        if not self.title.strip():
            raise ValueError("title must not be empty")
