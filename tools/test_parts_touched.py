#!/usr/bin/env python3
"""Tests for parts_touched.py: python3 tools/test_parts_touched.py"""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from parts_touched import needed, reason  # noqa: E402


class PartsTouchedTest(unittest.TestCase):
    def test_crates_are_followed_through_the_table(self):
        layers = {"zs-a": {"zs-b"}, "zs-b": {"zap-io"}, "zap-io": {"zap-base"}, "zap-base": set(), "zap-ui": {"zap-base"}}
        self.assertEqual(needed(layers), {"zap-io", "zap-base"})

    def test_a_change_of_the_editor_alone_is_none(self):
        files = ["crates/ui/zap-ui/src/lib.rs", "docs/05-parts.typ", "docs/parts/main.typ", "tools/parts/draw_set_aside.py"]
        self.assertIsNone(reason(files, {"zap-base"}))

    def test_data_crates_and_what_they_use_count(self):
        for file in ("parts/data/seeds/poc.toml", "crates/parts/zs-ir/src/lib.rs", "crates/foundation/zap-base/src/lib.rs"):
            self.assertEqual(reason(["README.md", file], {"zap-base"}), file)


if __name__ == "__main__":
    unittest.main()
