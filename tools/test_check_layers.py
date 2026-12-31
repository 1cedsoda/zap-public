#!/usr/bin/env python3
"""Tests for check_layers.py: python3 tools/test_check_layers.py"""

import graphlib
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import check_layers  # noqa: E402


def package(name, *deps):
    return {
        "id": f"path+file:///ws/{name}#0.0.0",
        "name": name,
        "dependencies": [{"name": dep, "kind": kind} for dep, kind in deps],
    }


def metadata(*packages):
    return {"packages": list(packages), "workspace_members": [p["id"] for p in packages]}


class CheckLayersTest(unittest.TestCase):
    def test_allowed_edges_pass(self):
        meta = metadata(
            package("zap-base", ("libm", None)),
            package("zap-model", ("zap-base", None), ("zap-test", "dev")),
            package("zap-test", ("zap-base", None)),
        )
        self.assertEqual(check_layers.check(meta), [])

    def test_upward_edge_is_a_violation(self):
        meta = metadata(package("zap-base", ("zap-model", None)), package("zap-model", ("zap-base", None)))
        self.assertEqual(check_layers.check(meta), ["zap-base: may not depend on zap-model (normal)"])

    def test_dev_dependency_outside_row_is_a_violation(self):
        meta = metadata(package("zap-syntax", ("zap-model", "dev")), package("zap-model"))
        self.assertEqual(check_layers.check(meta), ["zap-syntax: may not depend on zap-model (dev)"])

    def test_zap_test_only_as_dev_dependency(self):
        meta = metadata(
            package("zap-model", ("zap-test", None)),
            package("zap-test", ("zap-base", None)),
            package("zap-base"),
        )
        self.assertEqual(check_layers.check(meta), ["zap-model: may not depend on zap-test (normal)"])

    def test_the_browser_bundle_reaches_no_compiler_crate(self):
        # Every edge is allowed by the table given here, so only the path rule can object.
        meta = metadata(
            package("zap-web", ("zap-client", None)),
            package("zap-client", ("zap-scene", None), ("zap-session", "dev")),
            package("zap-scene", ("zap-lang", "build")),
            package("zap-lang"),
            package("zap-session"),
        )
        layers = {
            "zap-web": {"zap-client"},
            "zap-client": {"zap-scene", "zap-session"},
            "zap-scene": {"zap-lang"},
            "zap-lang": set(),
            "zap-session": set(),
        }
        self.assertEqual(
            check_layers.check(meta, layers),
            ["zap-web: reaches the compiler crate zap-lang (zap-web -> zap-client -> zap-scene -> zap-lang)"],
        )

    def test_the_table_lets_no_bundle_crate_reach_the_compiler(self):
        table = metadata(*(package(name, *((dep, None) for dep in deps)) for name, deps in check_layers.LAYERS.items()))
        self.assertEqual(check_layers.check(table), [])

    def test_the_table_has_no_cycle(self):
        order = graphlib.TopologicalSorter(check_layers.LAYERS).static_order()
        self.assertEqual(set(order), set(check_layers.LAYERS))

    def test_banned_crates_and_unknown_crate(self):
        meta = metadata(
            package("zap-base", ("thiserror", None), ("anyhow", "dev")),
            package("zap-new"),
        )
        self.assertEqual(
            check_layers.check(meta),
            [
                "zap-base: depends on anyhow (dev); banned in our crates",
                "zap-base: depends on thiserror (normal); banned in our crates",
                "zap-new: not in the layer table (tools/check_layers.py, AGENTS.md)",
            ],
        )

    def test_table_matches_agents_md(self):
        agents = Path(__file__).resolve().parent.parent / "AGENTS.md"
        rows = {}
        for line in agents.read_text().splitlines():
            cells = [c.strip() for c in line.strip().strip("|").split("|")]
            if len(cells) == 2 and (cells[0] in ("zap", "tree-sitter-zap") or cells[0].startswith("zap-")):
                deps = cells[1].split("(")[0]
                rows[cells[0]] = {d.strip() for d in deps.split(",") if d.strip()}
        # The parts side has one row for all its crates: their table is LAYERS itself.
        named = {crate: deps for crate, deps in check_layers.LAYERS.items() if not crate.startswith("zs-")}
        self.assertEqual(rows, named)


if __name__ == "__main__":
    unittest.main()
