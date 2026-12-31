#!/usr/bin/env python3
"""Tests for check_docs_samples.py: python3 tools/test_check_docs_samples.py"""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from check_docs_samples import problems, samples  # noqa: E402

GOOD = """
Text.

```zap
module Divider(top: Resistance) {
  net mid
  let r1 = Resistor(value: top)
}
```

#note[Indented][
  ```zap
  connect r1.a, mid
  ```
]
"""


class Samples(unittest.TestCase):
    def test_finds_blocks_and_removes_their_indent(self):
        self.assertEqual([line for line, _ in samples(GOOD)], [4, 12])
        self.assertEqual(samples(GOOD)[1][1], "connect r1.a, mid")
        self.assertEqual(problems("a.typ", GOOD), ([], 2))

    def test_other_tags_are_not_read(self):
        text = "```rust\nlet x = {;\n```\n\n```\na ~ b ~\n```\n"
        self.assertEqual(problems("a.md", text), ([], 0))

    def test_reports_the_line_in_the_document(self):
        text = "one\n\n```zap\nnet a\nlet = 3\n```\n"
        found, count = problems("a.md", text)
        self.assertEqual(count, 1)
        self.assertEqual(len(found), 1)
        self.assertTrue(found[0].startswith("a.md:5: "), found[0])

    def test_a_block_on_one_line_opens_nothing(self):
        self.assertEqual(samples("```zap net a```\n\n```zap\nnet b\n```\n"), [(3, "net b")])

    def test_an_unclosed_block_is_a_problem(self):
        self.assertEqual(problems("a.md", "```zap\nnet a\n"), (["a.md: line 1: the block is never closed"], 0))


if __name__ == "__main__":
    unittest.main()
