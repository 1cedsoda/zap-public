#!/usr/bin/env python3
"""Unit tests of tools/bom_check.py: python3 tools/test_bom_check.py"""

import contextlib
import io
import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import bom_check  # noqa: E402

OFFERS = [
    ("C5184243", "Global Connector Technology", "USB4105-GF-A-120"),
    ("C3020560", "Global Connector Technology", "USB4105-GF-A"),
    ("C23380830", "TECH PUBLIC", "AP2112K-3.3TRG1"),
    ("C51118", "Diodes Incorporated", "AP2112K-3.3TRG1"),
    ("C25905", "UNI-ROYAL(Uniroyal Elec)", "0402WGF5101TCE"),
]
GENERAL = "Item,Qty,References,Part,Manufacturer,MPN,Value,Distributor,SKU,Alternates\n"
JLCPCB = "Comment,Designator,Footprint,LCSC Part #\n"


def general(maker, number, sku, alternates="", references="J1"):
    return f'1,1,"{references}","X","{maker}","{number}","","JLCPCB","{sku}","{alternates}"\n'


class BomCheck(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.dir = Path(folder.name)
        self.offers(OFFERS)

    def offers(self, offers, file="supply/jlcpcb/2026-12-16.json"):
        parts = {}
        for sku, maker, mpn in offers:
            parts.setdefault(mpn, []).append({"sku": sku, "manufacturer": maker, "mpn": mpn})
        path = self.dir / file
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(json.dumps({"version": 1, "parts": parts}))

    def run_on(self, **files):
        out = self.dir / "out"
        out.mkdir(exist_ok=True)
        for name, text in files.items():
            (out / name.replace("_", ".")).write_text(text)
        said = io.StringIO()
        with contextlib.redirect_stdout(said), contextlib.redirect_stderr(said):
            code = bom_check.main(["--supply", str(self.dir / "supply"), str(out)])
        lines = said.getvalue().splitlines()
        return code, [line.split(":")[0] for line in lines if not line.startswith("bom_check")], said.getvalue()

    def test_what_is_bought_is_what_is_written(self):
        rows = [
            general("GCT", "USB4105-GF-A-120", "C5184243", "GCT USB4105-GF-A"),
            general("TECH PUBLIC", "AP2112K-3.3TRG1", "C23380830", "Diodes Incorporated AP2112K-3.3TRG1"),
            general("Uniroyal", "0402WGF5101TCE", "C25905"),
            general("", "", "", references="J9"),
        ]
        jlcpcb = JLCPCB + '"USB4105-GF-A-120","J2","USB","C5184243"\n"5.1kOhm","R1,R2","R","C25905"\n'
        code, found, text = self.run_on(bom_csv=GENERAL + "".join(rows), jlcpcb_bom_csv=jlcpcb)
        self.assertEqual((code, found), (0, []), text)
        self.assertIn("5 lines compared, 1 without", text)

    def test_the_named_part_beside_the_number_of_another(self):
        code, found, _ = self.run_on(bom_csv=GENERAL + general("GCT", "USB4105-GF-A", "C5184243"))
        self.assertEqual((code, found), (1, ["number"]))

    def test_a_second_maker_under_the_same_number(self):
        row = general("Diodes Incorporated", "AP2112K-3.3TRG1", "C23380830")
        code, found, _ = self.run_on(bom_csv=GENERAL + row)
        self.assertEqual((code, found), (1, ["maker"]))

    def test_the_comment_of_jlcpcb(self):
        code, found, _ = self.run_on(bom_csv=JLCPCB + '"USB4105-GF-A","J2","USB","C5184243"\n')
        self.assertEqual((code, found), (1, ["number"]))
        # A part number may start as a value does.
        code, found, _ = self.run_on(bom_csv=JLCPCB + '"0402WGF1001TCE","R1","R","C25905"\n')
        self.assertEqual((code, found), (1, ["number"]))

    def test_the_bought_part_as_its_own_alternate(self):
        row = general("GCT", "USB4105-GF-A-120", "C5184243", "GCT USB4105-GF-A; GCT USB4105-GF-A-120")
        code, found, _ = self.run_on(bom_csv=GENERAL + row)
        self.assertEqual((code, found), (1, ["alternate"]))

    def test_json(self):
        line = {"references": ["J2"], "manufacturer": "GCT", "mpn": "USB4105-GF-A"}
        line["supply"] = {"sku": "C5184243", "alternates": ["GCT USB4105-GF-A"]}
        hand = {"references": ["J1"], "manufacturer": None, "mpn": None, "supply": None}
        code, found, text = self.run_on(bom_json=json.dumps({"name": "x", "lines": [line, hand]}))
        self.assertEqual((code, found), (1, ["number"]), text)

    def test_an_order_number_nobody_offers(self):
        code, found, _ = self.run_on(bom_csv=GENERAL + general("GCT", "USB4105-GF-A", "C1"))
        self.assertEqual((code, found), (1, ["unknown"]))

    def test_an_account_does_not_say_who_made_it(self):
        self.offers([("C7", "", "RP2040")], "supply/jlcpcb_private/a/2026-12-18.json")
        code, found, _ = self.run_on(bom_csv=GENERAL + general("Raspberry Pi", "RP2040", "C7"))
        self.assertEqual((code, found), (0, []))

    def test_what_cannot_be_read_or_compared_is_no_success(self):
        self.assertEqual(self.run_on(bom_csv="a,b\n1,2\n")[0], 2)
        self.assertEqual(self.run_on(bom_csv=GENERAL + general("", "", ""))[0], 2)
        self.assertEqual(self.run_on(bom_csv=GENERAL, bom_json="{")[0], 2)
        self.offers([])
        self.assertEqual(self.run_on(bom_csv=GENERAL + general("GCT", "USB4105-GF-A", "C1"))[0], 2)

    def test_makers(self):
        for a, b in [("Samsung", "Samsung Electro-Mechanics"), ("Uniroyal", "UNI-ROYAL(Uniroyal Elec)"), ("GCT", "Global Connector Technology"), ("Hirose", "HRS(Hirose)")]:
            self.assertTrue(bom_check.same_maker(a, b), (a, b))
        for a, b in [("TECH PUBLIC", "Diodes Incorporated"), ("", "GCT"), ("Yageo", "JLCPCB Assembly")]:
            self.assertFalse(bom_check.same_maker(a, b), (a, b))


if __name__ == "__main__":
    unittest.main()
