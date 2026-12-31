#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.11"
# dependencies = ["shapely==2.1.1"]
# ///
"""Unit tests of tools/copper_check.py: uv run tools/test_copper_check.py"""

import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import copper_check  # noqa: E402

HEAD = "%TF.FileFunction,Copper,L{n},{side}*%\n%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\nG01*\n%ADD10C,1*%\n%ADD11C,0.2*%\n"


def at(x, y):
    return f"X{round(x * 1e6)}Y{round(y * 1e6)}"


def pad(name, net, x, y):
    ref, pin = name.split(".")
    return f"D10*\n%TO.P,{ref},{pin}*%\n%TO.N,{net}*%\n{at(x, y)}D03*\n%TD*%\n"


def track(*points):
    first, *rest = points
    return f"D11*\n{at(*first)}D02*\n" + "".join(f"{at(*p)}D01*\n" for p in rest)


def area(x0, y0, x1, y1):
    ring = [(x0, y0), (x1, y0), (x1, y1), (x0, y1), (x0, y0)]
    return f"G36*\n{at(*ring[0])}D02*\n" + "".join(f"{at(*p)}D01*\n" for p in ring[1:]) + "G37*\n"


def drill(first, last, *points):
    holes = "".join(f"X{x}Y{y}\n" for x, y in points)
    return f"M48\n; #@! TF.FileFunction,Plated,{first},{last},PTH\nMETRIC\nT1C0.3\n%\nT1\n{holes}M30\n"


class Board(unittest.TestCase):
    def check(self, layers, drills=(), nets=None, **options):
        """`layers` are the bodies of the copper files from the top; `nets` those of IPC-D-356, else those of the pads."""
        with tempfile.TemporaryDirectory() as folder:
            folder = Path(folder)
            found = {}
            for n, body in enumerate(layers, 1):
                (folder / f"b-{n}.gbr").write_text(HEAD.format(n=n, side="Top") + body + "M02*\n")
                for part in body.split("%TO.P,")[1:]:
                    ref, pin = part.split("*")[0].split(",")
                    found[ref, pin] = part.split("%TO.N,")[1].split("*")[0]
            for i, text in enumerate(drills):
                (folder / f"b-{i}.drl").write_text(text)
            records = (f"327{net:<14}   {ref:<6}-{pin:<4}\n" for (ref, pin), net in (nets or found).items())
            (folder / "b-netlist.ipc").write_text("".join(records))
            return copper_check.check(folder, **options)[0]

    def test_a_track_joins(self):
        pads = pad("R1.1", "a", 0, 0) + pad("R2.1", "a", 5, 0)
        self.assertEqual(self.check([pads + track((0, 0), (5, 0))]), [])
        self.assertEqual(self.check([pads]), ["open: a is in 2 pieces: R1.1 | R2.1"])

    def test_a_name_with_a_comma(self):
        pads = pad("R1.1", "b[(0\\u002C 1)].a", 0, 0) + pad("R2.1", "b[(0\\u002C 1)].a", 5, 0)
        nets = {("R1", "1"): "b[(0, 1)].a", ("R2", "1"): "b[(0, 1)].a"}
        self.assertEqual(self.check([pads], nets=nets), ["open: b[(0, 1)].a is in 2 pieces: R1.1 | R2.1"])

    def test_pads_of_one_part_are_apart(self):
        # The rail comes in at one supply pad and goes on at the other.
        pads = pad("U1.1", "a", 0, 0) + pad("U1.2", "a", 3, 0) + pad("R1.1", "a", 8, 0)
        board = [pads + track((3, 0), (8, 0))]
        self.assertEqual(self.check(board), ["open: a is in 2 pieces: R1.1 U1.2 | U1.1"])
        self.assertEqual(self.check(board, joined=[{"U1.1", "U1.2"}]), [])

    def test_pads_with_one_name_count_one_by_one(self):
        found = self.check([pad("J1.S", "a", 0, 0) + pad("J1.S", "a", 5, 0)])
        self.assertEqual(found, ["open: a is in 2 pieces: J1.S@(0, 0) | J1.S@(5, 0)"])

    def test_a_pour_is_as_many_pieces_as_it_is_cut_into(self):
        pour = area(-2, -2, 12, 2) + "%LPC*%\n" + area(4, -3, 5, 3) + "%LPD*%\n"
        pads = pad("R1.2", "gnd", 0, 0) + pad("R2.2", "gnd", 10, 0)
        self.assertEqual(self.check([pour + pads]), ["open: gnd is in 2 pieces: R1.2 | R2.2"])

    def test_an_exposed_pad_needs_a_via(self):
        top = pad("U1.57", "gnd", 0, 0)
        bottom = area(-5, -5, 15, 5) + pad("J1.1", "gnd", 10, 0)
        self.assertEqual(self.check([top, bottom]), ["open: gnd is in 2 pieces: J1.1 | U1.57"])
        self.assertEqual(self.check([top, bottom], [drill(1, 2, (0, 0))]), [])

    def test_a_via_joins_only_the_layers_it_spans(self):
        pads = [pad("U1.1", "a", 0, 0), track((-1, 0), (1, 0)), pad("U2.1", "a", 0, 0)]
        self.assertEqual(self.check(pads, [drill(1, 3, (0, 0))]), [])
        self.assertEqual(self.check(pads, [drill(1, 2, (0, 0))]), ["open: a is in 2 pieces: U1.1 | U2.1"])

    def test_copper_without_a_pad(self):
        found = self.check([pad("R1.1", "a", 0, 0) + area(5, 5, 7, 6)])
        self.assertEqual(found, ["isolated: 2.000 mm² of copper on layer 1 at (6, 5.5) has no pad"])

    def test_a_short_and_a_wrong_net(self):
        pads = pad("R1.1", "a", 0, 0) + pad("R2.1", "b", 5, 0)
        self.assertEqual(self.check([pads + track((0, 0), (5, 0))]), ["short: a and b are one piece of copper"])
        found = self.check([pads], nets={("R1", "1"): "a", ("R2", "1"): "c"})
        self.assertEqual(found, ["net: R2.1 is on b in the copper and on c in the netlist"])

    def test_a_hole_beside_the_copper(self):
        found = self.check([pad("R1.1", "a", 0, 0), pad("R1.1", "a", 0, 0)], [drill(1, 2, (0, 0), (9, 9))])
        self.assertEqual([line.split(" on layer")[0] for line in found], ["hole: the plated hole at (9, 9) touches no copper"] * 2)

    def test_what_is_not_understood_is_refused(self):
        with self.assertRaises(copper_check.Unreadable):
            self.check(["%SRX2Y1I5J0*%\n" + pad("R1.1", "a", 0, 0)])


if __name__ == "__main__":
    unittest.main()
