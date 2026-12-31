#!/usr/bin/env python3
"""Tests for board_compare.py: python3 tools/test_board_compare.py

Each reader is tested both ways on the sensor node's reference: the same board written differently is equal, and
a seeded difference is listed, alone."""

import contextlib
import io
import json
import re
import shutil
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import board_compare as bc  # noqa: E402

REFERENCE = Path(__file__).resolve().parent.parent / "spec" / "boards" / "sensor-node"


def load(name):
    return (REFERENCE / name).read_text(encoding="utf-8")


def seed(text, old, new, count=1):
    """`text` with the first `count` places of `old` replaced; fails when there is none."""
    assert old in text, f"{old!r} is not in the reference"
    return text.replace(old, new, count)


def gerber(body, head="%ADD10C,0.2*%\n%ADD11R,1X0.5*%\n"):
    return f"%TF.FileFunction,Copper,L1,Top*%\n%FSLAX46Y46*%\n%MOMM*%\n{head}%LPD*%\nG01*\nG75*\n{body}M02*\n"


class Netlist(unittest.TestCase):
    text = load("sensor-node.netlist")

    def test_order_does_not_count(self):
        lines = []
        for line in reversed(self.text.splitlines()):
            name, pins = line.split(": ")
            lines.append(f"{name}: {', '.join(reversed(pins.split(', ')))}")
        self.assertEqual(bc.diff_netlist(self.text, "\n".join(lines)), [])

    def test_moved_pin(self):
        new = seed(self.text, "avcc: c_a.a, ", "avcc: ")
        new = seed(new, "boot: ", "boot: c_a.a, ")
        self.assertEqual(
            bc.diff_netlist(self.text, new),
            ["net avcc: pin c_a.a only in the reference", "net boot: pin c_a.a only in the new output"],
        )

    def test_renamed_net(self):
        new = seed(self.text, "avcc: ", "analog: ")
        self.assertEqual(bc.diff_netlist(self.text, new), ["net avcc is named analog, same pins"])

    def test_missing_net(self):
        new = "\n".join(line for line in self.text.splitlines() if not line.startswith("cc1: "))
        self.assertEqual(
            bc.diff_netlist(self.text, new), ["net cc1: only in the reference (j_usb.pin[Cc1], r_cc1.a)"]
        )


class Ipc(unittest.TestCase):
    text = load("fab/sensor-node-netlist.ipc")

    def test_order_and_alias_numbers_do_not_count(self):
        lines = self.text.replace("NNAME1 ", "NNAME9 ").splitlines()
        records = [line for line in lines if line[0] == "3"]
        new = [line for line in lines if line[0] in "CP"] + records[::-1] + ["999"]
        self.assertEqual(bc.diff_ipc(self.text, "\n".join(new)), [])

    def test_every_record_is_read(self):
        self.assertEqual(len(bc.read_ipc(self.text)), 226)

    def test_pad_on_another_net(self):
        new = seed(self.text, "327avcc             C1 ", "327gnd              C1 ")
        self.assertEqual(bc.diff_ipc(self.text, new), ["record C1-1 at (30.23, 29.5): net avcc -> gnd"])

    def test_unreadable_record_is_an_error(self):
        with self.assertRaises(bc.CompareError):
            bc.diff_ipc(self.text, seed(self.text, "X+030230", "X030230"))


class Bom(unittest.TestCase):
    text = load("fab/sensor-node-bom.json")

    def change(self, change):
        data = json.loads(self.text)
        change(data["lines"])
        return bc.diff_bom_json(self.text, json.dumps(data))

    def test_line_numbers_and_order_do_not_count(self):
        def change(lines):
            lines.reverse()
            for i, line in enumerate(lines, 1):
                line["item"] = i
                line["references"].reverse()

        self.assertEqual(self.change(change), [])

    def test_another_part(self):
        found = self.change(lambda lines: lines[1].update(mpn="AP2112K-3.3TRG2"))
        self.assertEqual(found, ["line U3: mpn AP2112K-3.3TRG1 -> AP2112K-3.3TRG2"])

    def test_spelling_of_packages_does_not_count(self):
        self.assertEqual(self.change(lambda lines: lines[1].update(package="Sot23(5)")), [])
        found = self.change(lambda lines: lines[1].update(package="Sot23(6)"))
        self.assertEqual(found, ["line U3: package Sot23(5) -> Sot23(6)"])

    def test_another_supplier_number(self):
        found = self.change(lambda lines: lines[1]["supply"].update(sku="C1"))
        self.assertEqual(found, ["line U3: supply.sku C23380830 -> C1"])

    def test_missing_line(self):
        found = self.change(lambda lines: lines.pop(0))
        self.assertEqual(len(found), 1)
        self.assertTrue(found[0].startswith("line Y1: only in the reference (quantity 1"), found)

    def test_assembly_house_bom(self):
        text = load("fab/sensor-node-jlcpcb-bom.csv")
        diff = bc.table_diff("line", "Designator")
        rows = text.splitlines()
        self.assertEqual(diff(text, "\n".join([rows[0], *rows[:0:-1]])), [])
        self.assertEqual(
            diff(text, seed(text, '"C596894"', '"C596895"')), ["line Y1: LCSC Part # C596894 -> C596895"]
        )


class Placements(unittest.TestCase):
    text = load("fab/sensor-node-jlcpcb-cpl.csv")
    diff = staticmethod(bc.table_diff("part", "Designator", numbers=True))

    def test_spelling_of_numbers_does_not_count(self):
        new = seed(self.text, '"C1",31mm,29.5mm,Top,0', '"C1",31.000,29.50mm,Top,360')
        self.assertEqual(self.diff(self.text, new), [])

    def test_moved_and_turned_part(self):
        new = seed(self.text, '"C1",31mm,29.5mm,Top,0', '"C1",31.001mm,29.5mm,Top,90')
        self.assertEqual(self.diff(self.text, new), ["part C1: Mid X 31 -> 31.001", "part C1: Rotation 0 -> 90"])

    def test_missing_part(self):
        new = "\n".join(line for line in self.text.splitlines() if not line.startswith('"U4"'))
        found = self.diff(self.text, new)
        self.assertEqual(len(found), 1)
        self.assertTrue(found[0].startswith("part U4: only in the reference"), found)


class Gerber(unittest.TestCase):
    text = load("fab/sensor-node-F_Cu.gbr")

    def test_aperture_numbers_and_macro_names_do_not_count(self):
        new = re.sub(r"(%ADD|^D)(\d\d)(?=\D)", lambda m: f"{m[1]}{int(m[2]) + 100}", self.text, flags=re.M)
        new = new.replace("RoundRect", "Pad")
        self.assertNotEqual(new, self.text)
        self.assertEqual(bc.diff_gerber(self.text, new), [])

    def test_order_and_direction_do_not_count(self):
        a = gerber("D10*\nX0Y0D02*\nX1000000Y0D01*\nD11*\nX5000000Y0D03*\n")
        b = gerber("D11*\nX5000000Y0D03*\nD10*\nX1000000Y0D02*\nX0D01*\n")
        self.assertEqual(bc.diff_gerber(a, b), [])

    def test_start_and_direction_of_a_region_do_not_count(self):
        a = gerber("G36*\nX0Y0D02*\nX9Y0D01*\nX9Y9D01*\nX0Y0D01*\nG37*\n")
        b = gerber("G36*\nX9Y9D02*\nX9Y0D01*\nX0Y0D01*\nX9Y9D01*\nG37*\n")
        self.assertEqual(bc.diff_gerber(a, b), [])

    def test_an_arc_drawn_backwards_is_the_same(self):
        a = gerber("D10*\nX1000000Y0D02*\nG03X0Y1000000I-1000000J0D01*\n")
        b = gerber("D10*\nX0Y1000000D02*\nG02X1000000Y0I0J-1000000D01*\n")
        other = gerber("D10*\nX0Y1000000D02*\nG03X1000000Y0I0J-1000000D01*\n")
        self.assertEqual(bc.diff_gerber(a, b), [])
        self.assertEqual(len(bc.diff_gerber(a, other)), 2)

    def test_a_macro_is_its_expanded_shape(self):
        a = gerber("D12*\nX0Y0D03*\n", "%AMA*1,1,$1,$2,0*21,1,$1x2,1,0,0,0*%\n%ADD12A,0.5X0.1*%\n")
        b = gerber("D12*\nX0Y0D03*\n", "%AMB*0 note*21,1,1,1,0,0,0*1,1,0.5,0.1,0*%\n%ADD12B*%\n")
        self.assertEqual(bc.diff_gerber(a, b), [])

    def test_moved_flash(self):
        x, y = re.search(r"^X(-?\d+)Y(-?\d+)D03\*$", self.text, re.M).groups()
        new = seed(self.text, f"X{x}Y{y}D03*", f"X{int(x) + 1}Y{y}D03*")
        found = bc.diff_gerber(self.text, new)
        self.assertEqual(len(found), 2, found)
        self.assertTrue(found[0].startswith("only in the new output: flash"), found)
        self.assertTrue(found[1].startswith("only in the reference: flash"), found)

    def test_changed_aperture(self):
        found = bc.diff_gerber(
            gerber("D11*\nX0Y0D03*\n"), gerber("D11*\nX0Y0D03*\n", "%ADD11R,1X0.6*%\n")
        )
        self.assertEqual(
            found,
            [
                "only in the new output: flash R 1x0.6 at (0, 0) (no attributes)",
                "only in the reference: flash R 1x0.5 at (0, 0) (no attributes)",
            ],
        )

    def test_changed_net_of_a_pad(self):
        a = gerber("%TO.N,gnd*%\nD11*\nX0Y0D03*\n%TD*%\n")
        found = bc.diff_gerber(a, a.replace("gnd", "vcc"))
        self.assertEqual(found, ["flash R 1x0.5 at (0, 0): .N gnd -> .N vcc"])

    def test_changed_zone(self):
        contour = re.search(r"G36\*\nX-?\d+Y-?\d+D02\*\n(X-?\d+Y-?\d+D01\*\n)", self.text)
        new = self.text[: contour.start(1)] + self.text[contour.end(1) :]
        found = bc.diff_gerber(self.text, new)
        self.assertEqual(len(found), 2, found)
        self.assertTrue(all("region" in line for line in found), found)

    def test_changed_polarity(self):
        region = "G36*\nX0Y0D02*\nX9Y0D01*\nX9Y9D01*\nX0Y0D01*\nG37*\n"
        found = bc.diff_gerber(gerber(region), gerber("%LPC*%\n" + region))
        self.assertEqual(len(found), 2, found)

    def test_order_across_a_clear_area_counts(self):
        clear = "%LPC*%\nG36*\nX0Y0D02*\nX9Y0D01*\nX9Y9D01*\nX0Y0D01*\nG37*\n%LPD*%\n"
        flash = "D11*\nX0Y0D03*\n"
        found = bc.diff_gerber(gerber(flash + clear), gerber(clear + flash))
        self.assertEqual(found, ["the same objects are drawn in another order relative to the clear areas"])

    def test_layer_attribute(self):
        found = bc.diff_gerber(self.text, seed(self.text, "FilePolarity,Positive", "FilePolarity,Negative"))
        self.assertEqual(found, ["file attributes: .FilePolarity Positive -> Negative"])

    def test_what_is_not_read_is_an_error(self):
        for bad in ("%SRX2Y1I1J0*%\n", "%LR90*%\n", "G74*\n", "D77*\n", "X0Y0D04*\n"):
            with self.subTest(bad), self.assertRaises(bc.CompareError):
                bc.Gerber(gerber(bad))
        with self.assertRaises(bc.CompareError):
            bc.Gerber(gerber("D11*\nX0Y0D03*\n").replace("M02*\n", ""))


class Drill(unittest.TestCase):
    text = load("fab/sensor-node-PTH.drl")

    def test_order_and_tool_numbers_do_not_count(self):
        a = "M48\nMETRIC\nT1C0.3\nT2C1.0\n%\nT1\nX1.0Y2.0\nX3.0Y4.0\nT2\nX5.0Y6.0\nM30\n"
        b = "M48\nMETRIC\nT1C1.00\nT5C0.30\n%\nT1\nX5.0Y6.0\nT5\nX3.0Y4.0\nX1.0Y2.0\nM30\n"
        self.assertEqual(bc.diff_drill(a, b), [])

    def test_both_forms_of_a_slot_are_the_same(self):
        head = "M48\nMETRIC\nT1C0.6\n%\nT1\n"
        a = head + "G00X1.0Y2.0\nM15\nG01X3.0Y2.0\nM16\nG05\nM30\n"
        self.assertEqual(bc.diff_drill(a, head + "X3.0Y2.0G85X1.0Y2.0\nM30\n"), [])

    def test_missing_hole(self):
        self.assertEqual(
            bc.diff_drill(self.text, seed(self.text, "X16.5Y19.6\n", "")),
            ["only in the reference: hole 0.3 mm at (16.5, 19.6) (Plated,PTH,ViaDrill)"],
        )

    def test_changed_diameter(self):
        found = bc.diff_drill(self.text, seed(self.text, "T3C1.0", "T3C1.1"))
        self.assertEqual(len(found), 8, found)

    def test_changed_slot(self):
        found = bc.diff_drill(self.text, seed(self.text, "G01X8.655Y15.68", "G01X8.755Y15.68"))
        self.assertEqual(len(found), 2, found)
        self.assertIn("slot 0.6 mm at (7.555, 15.68) to (8.755, 15.68)", found[1])


class Findings(unittest.TestCase):
    text = load("findings/export.jsonl")

    def test_order_and_position_do_not_count(self):
        rows = [json.loads(line) for line in self.text.splitlines()]
        for row in rows:
            row["location"] = None
            row["rendered"] = ""
        self.assertEqual(bc.diff_findings(self.text, "\n".join(map(json.dumps, reversed(rows)))), [])

    def test_new_and_lost_finding(self):
        new = seed(self.text, '"code":"route.pair_skew"', '"code":"drc.clearance"')
        found = bc.diff_findings(self.text, new)
        self.assertEqual(len(found), 2, found)
        self.assertTrue(found[0].startswith("only in the reference: info[route.pair_skew] bundle@"), found)
        self.assertTrue(found[1].startswith("only in the new output: info[drc.clearance]"), found)


class Step(unittest.TestCase):
    text = load("sensor-node.step")

    def test_numbering_order_and_date_do_not_count(self):
        head, data = self.text.split("DATA;\n")
        lines = data.split("ENDSEC;")[0].splitlines()
        lines = [re.sub(r"#(\d+)", lambda m: f"#{int(m[1]) * 3 + 7}", line) for line in reversed(lines)]
        new = head.replace("1970-01-01", "2026-12-24") + "DATA;\n" + "\n".join(lines) + "\nENDSEC;\nEND-ISO-10303-21;\n"
        self.assertEqual(bc.diff_step(self.text, new), [])

    def test_moved_part(self):
        """Another origin of the placement of one occurrence."""
        entity = lambda i: re.search(rf"^#{i}=(.*);$", self.text, re.M)[1]  # noqa: E731
        usage = re.search(r"^#(\d+)=NEXT_ASSEMBLY_USAGE_OCCURRENCE\('\d+','U4'", self.text, re.M)[1]
        shape = re.search(rf"^#(\d+)=PRODUCT_DEFINITION_SHAPE\([^#]*#{usage}\)", self.text, re.M)[1]
        placed = re.search(rf"^#\d+=CONTEXT_DEPENDENT_SHAPE_REPRESENTATION\(#(\d+),#{shape}\)", self.text, re.M)[1]
        transform = re.findall(r"#(\d+)", entity(placed))[-1]
        self.assertTrue(entity(transform).startswith("ITEM_DEFINED_TRANSFORMATION"), entity(transform))
        axis = re.findall(r"#(\d+)", entity(transform))[1]
        origin = re.findall(r"#(\d+)", entity(axis))[0]
        # A point of its own: the origin may be shared with other geometry.
        moved = entity(axis).replace(f"#{origin}", "#999999", 1)
        new = seed(self.text, f"#{axis}={entity(axis)};", f"#999999=CARTESIAN_POINT('',(1.,2.,3.));\n#{axis}={moved};")
        found = bc.diff_step(self.text, new)
        self.assertIn("occurrence U4: its shape, placement or product data differs", found)
        self.assertEqual([line for line in found if line.startswith(("occurrence", "product"))], found[:1])

    def test_renamed_product(self):
        found = bc.diff_step(self.text, self.text.replace("'LTST-C191KGKT'", "'LTST-C191KRKT'"))
        self.assertIn("product LTST-C191KGKT: only in the reference", found)
        self.assertIn("product LTST-C191KRKT: only in the new output", found)

    def test_a_dangling_reference_is_an_error(self):
        with self.assertRaises(bc.CompareError):
            bc.diff_step(self.text, seed(self.text, "VERTEX_POINT('',#10)", "VERTEX_POINT('',#9999999)"))


class Job(unittest.TestCase):
    text = load("fab/sensor-node-job.gbrjob")

    def test_changed_thickness(self):
        found = bc.diff_job(self.text, seed(self.text, '"BoardThickness": 1.6', '"BoardThickness": 1.2'))
        self.assertEqual(found, ["job file: GeneralSpecs.BoardThickness 1.6 -> 1.2"])

    def test_writer_and_file_names_do_not_count(self):
        new = self.text.replace('"0.0.0"', '"0.4.0"').replace("sensor-node-F_Cu", "x-F_Cu")
        self.assertEqual(bc.diff_job(self.text, new), [])


class Folder(unittest.TestCase):
    """The command on whole directories."""

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.new = Path(folder.name) / "out"
        shutil.copytree(REFERENCE, self.new)

    def run_tool(self, *args):
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            status = bc.main([str(a) for a in args])
        return status, out.getvalue(), err.getvalue()

    def edit(self, name, old, new):
        path = self.new / name
        path.write_text(seed(path.read_text(encoding="utf-8"), old, new), encoding="utf-8")

    def test_the_reference_matches_its_manifest(self):
        self.assertEqual(bc.verify(REFERENCE), [])

    def test_every_reader_reads_the_reference(self):
        """`compare` skips equal bytes, so the readers run here."""
        found = bc.outputs(REFERENCE)
        self.assertEqual(len(found), 24)
        for section, (path, diff) in found.items():
            with self.subTest(section):
                self.assertEqual(diff(bc.read(path), bc.read(path)), [])

    def test_equal_outputs(self):
        status, out, _ = self.run_tool(REFERENCE, self.new)
        self.assertEqual(status, 0)
        self.assertIn("24 outputs, 0 differences", out)

    def test_differences_are_listed_and_fail(self):
        self.edit("sensor-node.netlist", "avcc: ", "analog: ")
        self.edit("fab/sensor-node-PTH.drl", "X16.5Y19.6\n", "")
        status, out, _ = self.run_tool(REFERENCE, self.new)
        self.assertEqual(status, 1)
        self.assertIn("netlist: 1 differences\n  net avcc is named analog, same pins\n", out)
        self.assertIn("hole 0.3 mm at (16.5, 19.6)", out)
        self.assertIn("24 outputs, 2 differences", out)

    def test_missing_and_additional_outputs_are_differences(self):
        (self.new / "sensor-node.step").unlink()
        self.edit("fab/sensor-node-B_Cu.gbr", "Copper,L2,Bot", "Copper,L4,Bot")
        status, out, _ = self.run_tool(REFERENCE, self.new)
        self.assertEqual(status, 1)
        self.assertIn("step: 1 differences\n  no such output in", out)
        self.assertIn("gerber Copper,L2,Bot: 1 differences", out)
        self.assertIn("gerber Copper,L4,Bot: 1 differences\n  sensor-node-B_Cu.gbr is not in the reference", out)

    def test_an_unreadable_output_is_an_error(self):
        self.edit("fab/sensor-node-F_Cu.gbr", "%MOMM*%", "%MOIN*%")
        status, _, err = self.run_tool(REFERENCE, self.new)
        self.assertEqual(status, 2)
        self.assertIn("MOIN", err)

    def test_a_damaged_reference_is_an_error(self):
        self.edit("sensor-node.netlist", "avcc: ", "analog: ")
        (self.new / "fab" / "sensor-node-pos.csv").unlink()
        (self.new / "extra.txt").write_text("x", encoding="utf-8")
        status, _, err = self.run_tool(self.new, REFERENCE)
        self.assertEqual(status, 2)
        self.assertIn("sensor-node.netlist has another hash", err)
        self.assertIn("fab/sensor-node-pos.csv is listed but missing", err)
        self.assertIn("extra.txt is not listed", err)
        self.assertEqual(self.run_tool(self.new, "--write-manifest")[0], 0)
        self.assertEqual(self.run_tool(self.new, "--verify")[0], 0)


if __name__ == "__main__":
    unittest.main()
