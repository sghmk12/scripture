import unittest

from todo.format import render
from todo.item import Item
from todo.store import MemoryStore


class StoreTest(unittest.TestCase):
    def test_add_and_list(self):
        s = MemoryStore()
        a = s.add("  Buy milk ")
        self.assertEqual(a, Item(1, "Buy milk"))
        s.add("Write spec")
        self.assertEqual([i.id for i in s.list()], [1, 2])

    def test_complete(self):
        s = MemoryStore()
        s.add("x")
        self.assertTrue(s.complete(1).done)
        self.assertEqual(s.list(include_done=False), [])
        with self.assertRaises(KeyError):
            s.complete(99)

    def test_empty_titles_are_rejected(self):
        with self.assertRaises(ValueError):
            MemoryStore().add("   ")

    def test_render(self):
        self.assertEqual(render([Item(1, "a"), Item(2, "b", True)]), "[ ] 1 a\n[x] 2 b")


if __name__ == "__main__":
    unittest.main()
