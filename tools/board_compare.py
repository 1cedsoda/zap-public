#!/usr/bin/env python3
"""Compare the outputs of a board with a reference of spec/boards/ by meaning, not by bytes.

    python3 tools/board_compare.py spec/boards/sensor-node-v0.3 path/to/out [--limit N]
    python3 tools/board_compare.py --verify spec/boards/sensor-node-v0.3
    python3 tools/board_compare.py --write-manifest spec/boards/<board>

Both directories have the form of a project's `out/`: `<name>.netlist`, `<name>.step`, `fab/` as `zap export
--fab --assembly jlcpcb` writes it and `findings/<command>.jsonl` (`--message-format json` of check, drc and
export). Compared, each as sets, so order, numbering and formatting do not count:
- netlist: nets by name with their pins; a net with the same pins under another name is a rename;
- ipc-d-356: the test record of every pad, via and hole with its net;
- bom, placements: the rows by designator; numbers in placements by value, rotations modulo 360;
  `Chip { 0: I0603 }`, as 0.3 wrote a package, is `Chip(I0603)`;
- gerber <file function>: file attributes and every flash, draw, arc and region with its aperture's shape (macros
  expanded), polarity and attributes (net, pad, component, function), and what is drawn before or after a
  clear area. Tracks are compared as drawn: one split into two collinear draws is a difference;
- drill <file function>: every hole and slot with diameter and function;
- job: the board data and layer list of the job file;
- findings: severity, code, path and message per command, not the source position;
- step: the entity graph without its numbering, reported per occurrence (designator) of the assembly.
A missing or additional output is a difference. The reference is checked against its manifest first.

Exit status: 0 equal, 1 differences (all listed), 2 an input that cannot be read or a damaged reference.
"""

import argparse
import csv
import hashlib
import io
import json
import re
import sys
from collections import Counter, defaultdict
from fractions import Fraction
from pathlib import Path

MANIFEST = "manifest.sha256"
NM = 1_000_000
IGNORED_FILE_ATTRIBUTES = {".GenerationSoftware", ".CreationDate", ".ProjectId", ".MD5"}


class CompareError(Exception):
    """An input this tool cannot read. Never skipped: an unread part would compare as equal."""


# --- differences ------------------------------------------------------------------------------------------


def diff_records(what, old, new):
    """Differences of two dicts key -> {field: value}."""
    out = []
    for key in sorted(old.keys() | new.keys(), key=str):
        if key not in new:
            out.append(f"{what} {key}: only in the reference ({fields(old[key])})")
        elif key not in old:
            out.append(f"{what} {key}: only in the new output ({fields(new[key])})")
        else:
            for f in sorted(old[key].keys() | new[key].keys()):
                a, b = old[key].get(f), new[key].get(f)
                if a != b:
                    out.append(f"{what} {key}: {f} {show(a)} -> {show(b)}")
    return out


def fields(record):
    return ", ".join(f"{k} {show(v)}" for k, v in record.items() if v not in ("", None, [], {}))


def show(value):
    return "none" if value is None else value if isinstance(value, str) and value else repr(value)


def diff_counts(old, new, describe=str):
    out = []
    for item, n in sorted((old - new).items(), key=lambda x: str(x[0])):
        out.append(f"only in the reference: {describe(item)}{f' ({n} times)' if n > 1 else ''}")
    for item, n in sorted((new - old).items(), key=lambda x: str(x[0])):
        out.append(f"only in the new output: {describe(item)}{f' ({n} times)' if n > 1 else ''}")
    return out


# --- netlist ----------------------------------------------------------------------------------------------


def read_netlist(text):
    nets = {}
    for n, line in enumerate(text.splitlines(), 1):
        if not line.strip():
            continue
        name, colon, pins = line.partition(": ")
        if not colon or name in nets:
            raise CompareError(f"netlist line {n}: {'net twice' if colon else 'not `name: pins`'}: {line}")
        nets[name] = frozenset(pins.split(", "))
    return nets


def diff_netlist(old, new):
    old, new = read_netlist(old), read_netlist(new)
    out = []
    by_pins = {pins: name for name, pins in new.items() if name not in old}
    renamed = {name: by_pins[pins] for name, pins in old.items() if name not in new and pins in by_pins}
    for name, other in sorted(renamed.items()):
        out.append(f"net {name} is named {other}, same pins")
    for name in sorted((old.keys() | new.keys()) - renamed.keys() - set(renamed.values())):
        if name not in new:
            out.append(f"net {name}: only in the reference ({', '.join(sorted(old[name]))})")
        elif name not in old:
            out.append(f"net {name}: only in the new output ({', '.join(sorted(new[name]))})")
        else:
            out += [f"net {name}: pin {p} only in the reference" for p in sorted(old[name] - new[name])]
            out += [f"net {name}: pin {p} only in the new output" for p in sorted(new[name] - old[name])]
    return out


IPC_RECORD = re.compile(
    r"(?P<kind>[3]\d7)(?P<net>.{14})   (?P<ref>.{6})(?P<dash>[- ])(?P<pin>.{4})(?P<mid>[ M])"
    r"(?:D(?P<drill>\d{4})(?P<plated>[PU])|\s{6})A(?P<access>\d\d)"
    r"X(?P<x>[+-]\d{6})Y(?P<y>[+-]\d{6})X(?P<w>\d{4})Y(?P<h>\d{4})R(?P<rot>\d{3}) S(?P<mask>\d)\s*"
)


def read_ipc(text):
    names, records, units = {}, defaultdict(list), None
    for n, line in enumerate(text.splitlines(), 1):
        if alias := re.match(r"P  (NNAME\d+)\s+(.*\S)", line):
            names[alias[1]] = alias[2]
        elif unit := re.match(r"P  UNITS (.*\S)", line):
            units = unit[1]
        elif re.match(r"C  |P  (JOB|CODE|DIM)\b|999", line):
            continue
        elif m := IPC_RECORD.fullmatch(line):
            net = m["net"].strip()
            if net.startswith("NNAME") and net not in names:
                raise CompareError(f"IPC-D-356 line {n}: {net} is not declared")
            where = f"({int(m['x']) / 1000:g}, {int(m['y']) / 1000:g})"
            pad = m["ref"].strip() + (f"-{m['pin'].strip()}" if m["pin"].strip() else "")
            records[f"{pad} at {where}"].append(
                {"net": names.get(net, net)}
                | {k: (m[k] or "").strip() for k in ("kind", "mid", "drill", "plated", "access", "w", "h", "rot", "mask")}
            )
        else:
            raise CompareError(f"IPC-D-356 line {n}: not understood: {line}")
    if units != "CUST 1":
        raise CompareError(f"IPC-D-356: units {units}, expected CUST 1 (mm)")
    return numbered(records)


def numbered(lists):
    """key -> [record, ..] as key -> record, with `#2`, .. for repeated keys."""
    out = {}
    for key, records in lists.items():
        for i, record in enumerate(sorted(records, key=str)):
            out[key if i == 0 else f"{key} #{i + 1}"] = record
    return out


def diff_ipc(old, new):
    return diff_records("record", read_ipc(old), read_ipc(new))


# --- BOM and placements -----------------------------------------------------------------------------------


def designators(refs):
    order = lambda r: [int(p) if p.isdigit() else p for p in re.split(r"(\d+)", r)]  # noqa: E731
    return ",".join(sorted((r.strip() for r in refs), key=order))


def read_bom_json(text):
    data, lines = json.loads(text), defaultdict(list)
    for line in data["lines"]:
        record = flatten({k: v for k, v in line.items() if k not in ("item", "references")})
        lines[designators(line["references"])].append({k: spelled(v) for k, v in record.items()})
    return numbered(lines)


def spelled(text):
    """A variant with one unnamed value (`Chip { 0: I0603 }`) as the language writes it."""
    return re.sub(r"\b(\w+) \{ 0: ([^{},]*) \}", r"\1(\2)", text)


def read_table(text, key, ignored=(), numbers=False):
    rows = defaultdict(list)
    reader = csv.DictReader(io.StringIO(text))
    if key not in (reader.fieldnames or []):
        raise CompareError(f"no column `{key}` in {reader.fieldnames}")
    for row in reader:
        if None in row or None in row.values():
            raise CompareError(f"line {reader.line_num}: not as many cells as columns")
        record = {k: spelled(v) for k, v in row.items() if k != key and k not in ignored}
        if numbers:
            record = {k: number(k, v) for k, v in record.items()}
        rows[designators(re.split(r"[,\s]+", row[key].strip()))].append(record)
    return numbered(rows)


def number(column, text):
    """A placement's number without its unit and spelling (`31mm`, `31.0`); a rotation modulo 360."""
    m = re.fullmatch(r"([+-]?\d+(?:\.\d+)?)(?:mm)?", text)
    if not m:
        return text
    value = Fraction(m[1])
    return plain(value % 360 if column in ("Rot", "Rotation") else value)


def plain(value):
    """A Fraction as a decimal number."""
    return f"{float(value):.9f}".rstrip("0").rstrip(".") if value else "0"


def flatten(value, path=""):
    if isinstance(value, dict) and value:
        out = {}
        for k, v in value.items():
            out |= flatten(v, f"{path}.{k}" if path else str(k))
        return out
    return {path: json.dumps(value, ensure_ascii=False) if not isinstance(value, str) else value}


def diff_bom_json(old, new):
    return diff_records("line", read_bom_json(old), read_bom_json(new))


def table_diff(what, key, ignored=(), numbers=False):
    def diff(old, new):
        return diff_records(what, read_table(old, key, ignored, numbers), read_table(new, key, ignored, numbers))

    return diff


# --- job file ---------------------------------------------------------------------------------------------


def read_job(text):
    data = json.loads(text)
    header = {k: v for k, v in data.pop("Header", {}).items() if k not in ("GenerationSoftware", "CreationDate")}
    files = {f"file {f['FileFunction']}": json.dumps({k: v for k, v in f.items() if k != "Path"}, sort_keys=True)
             for f in data.pop("FilesAttributes", [])}  # fmt: skip
    return {"file": flatten({"Header": header} | data) | files}


def diff_job(old, new):
    return diff_records("job", read_job(old), read_job(new))


# --- geometry ---------------------------------------------------------------------------------------------


def mm(nm):
    return plain(Fraction(nm) / NM)


def point(p):
    return f"({mm(p[0])}, {mm(p[1])})"


def segment(a, b):
    return ("line", *sorted((a, b)))


def arc(a, b, center, ccw):
    return ("arc", a, b, center) if ccw else ("arc", b, a, center)


def ring(edges):
    """A closed contour of (start, end, center or None, ccw) independent of its start and direction."""
    edges = [e for e in edges if e[0] != e[1] or e[2] is not None]
    back = [(b, a, c, not ccw if c else ccw) for a, b, c, ccw in reversed(edges)]
    best = None
    for way in (edges, back):
        if not way:
            continue
        low = min((a, b, c or (), ccw) for a, b, c, ccw in way)
        for i, (a, b, c, ccw) in enumerate(way):
            if (a, b, c or (), ccw) == low:
                turned = tuple((a, b, c or (), ccw) for a, b, c, ccw in way[i:] + way[:i])
                best = turned if best is None else min(best, turned)
    return best or ()


# --- Gerber -----------------------------------------------------------------------------------------------


def evaluate(text, variables):
    """A macro expression: numbers, `$n`, `+ - x /`, parentheses."""
    tokens = re.findall(r"\d+\.?\d*|\.\d+|\$\d+|[-+xX/()]", text)
    if "".join(tokens) != text or not tokens:
        raise CompareError(f"aperture macro: cannot read `{text}`")
    at = 0

    def take():
        nonlocal at
        if at == len(tokens):
            raise CompareError(f"aperture macro: `{text}` ends early")
        at += 1
        return tokens[at - 1]

    def factor():
        t = take()
        if t in "+-":
            return factor() if t == "+" else -factor()
        if t == "(":
            value = total()
            if take() != ")":
                raise CompareError(f"aperture macro: unbalanced `{text}`")
            return value
        if t[0] == "$":
            return variables.get(t, Fraction(0))
        return Fraction(t)

    def product():
        value = factor()
        while at < len(tokens) and tokens[at] in "xX/":
            value = value / factor() if take() == "/" else value * factor()
        return value

    def total():
        value = product()
        while at < len(tokens) and tokens[at] in "+-":
            value = value - product() if take() == "-" else value + product()
        return value

    value = total()
    if at != len(tokens):
        raise CompareError(f"aperture macro: cannot read `{text}`")
    return value


def expand(body, params):
    """The primitives of a macro with its variables replaced; sorted when none of them clears."""
    variables = {f"${i}": Fraction(p) for i, p in enumerate(params, 1)}
    out = []
    for statement in body:
        statement = re.sub(r"\s", "", statement) if not statement.startswith("0 ") else "0"
        if statement == "0" or not statement:
            continue
        if m := re.fullmatch(r"(\$\d+)=(.+)", statement):
            variables[m[1]] = evaluate(m[2], variables)
            continue
        code, *values = [evaluate(v, variables) for v in statement.split(",")]
        if code == 4:
            exposure, count, *rest = values
            points = list(zip(rest[0 : 2 * int(count) + 2 : 2], rest[1 : 2 * int(count) + 2 : 2]))
            edges = [(a, b, None, True) for a, b in zip(points, points[1:])]
            out.append((4, exposure, ring(edges), rest[2 * int(count) + 2 :][0]))
        elif code in (20, 2):
            exposure, width, x0, y0, x1, y1, *rotation = values
            out.append((20, exposure, (width, *sorted(((x0, y0), (x1, y1)))), (rotation or [0])[0]))
        elif code == 1:
            exposure, diameter, x, y, *rotation = values
            out.append((1, exposure, (diameter, x, y), (rotation or [0])[0] if (x, y) != (0, 0) else 0))
        elif code in (5, 21):
            *values, rotation = values
            out.append((int(code), values[0], tuple(values[1:]), rotation))
        elif code == 7:
            *values, rotation = values
            out.append((7, 1, tuple(values), rotation))
        else:
            raise CompareError(f"aperture macro: primitive {code} is not supported")
    return tuple(sorted(set(out)) if all(p[1] == 1 for p in out) else out)


class Gerber:
    """The objects of a Gerber file, each (polarity, geometry, attributes) in drawing order.

    Reads what the format has for a plain image. Step and repeat, block apertures, aperture transforms,
    inches and the other deprecated forms raise, since ignoring them would hide a difference."""

    def __init__(self, text):
        self.attributes = {}
        self.objects = []
        self.labels = {}
        self._macros, self._apertures = {}, {}
        self._object, self._aperture = {}, {}
        self._current, self._at, self._mode, self._polarity = None, (0, 0), 1, "dark"
        self._region, self._scale, self._ended = None, None, False
        for block in re.finditer(r"%([^%]*)%|([^%*]+)\*", text.replace("\r", "").replace("\n", "")):
            if self._ended:
                raise CompareError("data after M02")
            if block[1] is not None:
                self._extended(block[1])
            else:
                self._word(block[2])
        rest = re.sub(r"%[^%]*%|[^%*]+\*", "", text.replace("\r", "").replace("\n", "")).strip()
        if rest or not self._ended or self._region is not None:
            raise CompareError("the file is cut off or damaged")

    def _extended(self, block):
        commands = [c for c in block.split("*") if c]
        if commands and commands[0].startswith("AM"):
            self._macros[commands[0][2:]] = commands[1:]
            return
        for c in commands:
            if m := re.fullmatch(r"FSLAX\d(\d)Y\d(\d)", c):
                if m[1] != m[2]:
                    raise CompareError(f"{c}: different resolutions of X and Y")
                self._scale = Fraction(NM, 10 ** int(m[1]))
            elif c in ("MOMM", "LMN", "LR0", "LR0.0", "LS1", "LS1.0"):
                continue
            elif c in ("LPD", "LPC"):
                self._polarity = "dark" if c == "LPD" else "clear"
            elif m := re.fullmatch(r"ADD(\d+)([A-Za-z_.$][\w.$-]*)(?:,(.*))?", c):
                self._define(int(m[1]), m[2], m[3].split("X") if m[3] else [])
            elif c[:2] in ("TF", "TA", "TO"):
                name, *values = c[2:].split(",")
                store = {"TF": self.attributes, "TA": self._aperture, "TO": self._object}[c[:2]]
                if c[:2] != "TF" or name not in IGNORED_FILE_ATTRIBUTES:
                    store[name] = ",".join(values)
            elif c == "TD":
                self._aperture.clear()
                self._object.clear()
            elif c.startswith("TD"):
                self._aperture.pop(c[2:], None)
                self._object.pop(c[2:], None)
            else:
                raise CompareError(f"`{c}` is not supported")

    def _define(self, code, name, params):
        if name in ("C", "R", "O", "P"):
            shape = (name, *(Fraction(p) for p in params))
            label = f"{name} {'x'.join(plain(Fraction(p)) for p in params)}"
        elif name in self._macros:
            shape = ("macro", expand(self._macros[name], params))
            label = f"{name} {'x'.join(params)}"
        else:
            raise CompareError(f"aperture D{code}: no macro {name}")
        self.labels.setdefault(shape, label)
        self._apertures[code] = (shape, dict(self._aperture))

    def _word(self, word):
        word = word.strip()
        if word.startswith("G04") or not word:
            return
        if word in ("M02", "M00"):
            self._ended = True
            return
        m = re.fullmatch(r"(?:G(\d+))?(?:X([+-]?\d+))?(?:Y([+-]?\d+))?(?:I([+-]?\d+))?(?:J([+-]?\d+))?(?:D(\d+))?", word)
        if not m:
            raise CompareError(f"`{word}` is not understood")
        g, x, y, i, j, d = m.groups()
        g, d = g and int(g), d and int(d)
        if g in (1, 2, 3):
            self._mode = g
        elif g == 36:
            self._region = []
        elif g == 37:
            self._close()
            self._region = None
        elif g not in (None, 54, 75):
            raise CompareError(f"G{g:02} is not supported")
        if d is not None and d >= 10:
            if d not in self._apertures:
                raise CompareError(f"aperture D{d} is not defined")
            self._current = d
            return
        if d is None:
            if x or y:
                raise CompareError(f"`{word}`: coordinates without an operation")
            return
        if self._scale is None:
            raise CompareError("coordinates before the format (FS)")
        to = tuple(self._at[k] if v is None else self._nm(v) for k, v in enumerate((x, y)))
        if d == 1:
            self._draw(to, (self._nm(i or 0), self._nm(j or 0)))
        elif d == 2:
            self._close()
        elif d == 3:
            shape, attributes = self._selected()
            self._add(("flash", shape, to), attributes)
        else:
            raise CompareError(f"D{d:02} is not an operation")
        self._at = to

    def _nm(self, digits):
        value = int(digits) * self._scale
        return int(value) if value.denominator == 1 else value

    def _draw(self, to, offset):
        center = None if self._mode == 1 else (self._at[0] + offset[0], self._at[1] + offset[1])
        if self._region is not None:
            self._region.append((self._at, to, center, self._mode == 3))
            return
        shape, attributes = self._selected()
        path = segment(self._at, to) if center is None else arc(self._at, to, center, self._mode == 3)
        self._add(("draw", shape, path), attributes)

    def _selected(self):
        if self._current is None or self._region is not None:
            raise CompareError("a flash or draw without an aperture or inside a region")
        return self._apertures[self._current]

    def _close(self):
        if self._region:
            if self._region[0][0] != self._region[-1][1]:
                raise CompareError(f"an open region contour at {point(self._region[0][0])}")
            self._add(("region", ring(self._region)), self._aperture)
            self._region = []

    def _add(self, geometry, attributes):
        both = tuple(sorted((attributes | self._object).items()))
        self.objects.append((self._polarity, geometry, both))


def area(edges):
    """The area of a contour (mm^2) with arcs taken as their chords; only for messages."""
    return abs(sum(a[0] * b[1] - b[0] * a[1] for a, b, _, _ in edges)) / 2 / NM**2


def describe_geometry(polarity, geometry, labels):
    kind = geometry[0]
    prefix = "" if polarity == "dark" else "clear "
    if kind == "flash":
        return f"{prefix}flash {labels.get(geometry[1])} at {point(geometry[2])}"
    if kind == "draw":
        path = geometry[2]
        about = f" about {point(path[3])}" if path[0] == "arc" else ""
        return f"{prefix}{path[0]} {labels.get(geometry[1])} from {point(path[1])} to {point(path[2])}{about}"
    corners = [e[0] for e in geometry[1]]
    low = (min(p[0] for p in corners), min(p[1] for p in corners))
    high = (max(p[0] for p in corners), max(p[1] for p in corners))
    digest = hashlib.sha256(repr(geometry).encode()).hexdigest()[:8]
    return (f"{prefix}region {digest} of {len(corners)} corners, {area(geometry[1]):.4f} mm2, "
            f"{point(low)} to {point(high)}")  # fmt: skip


def describe_attributes(attributes):
    return ", ".join(f"{k} {v}" for k, v in attributes) or "no attributes"


def polarity_runs(objects, common):
    """The objects of `common` as sets, split where the polarity changes: what clears what."""
    runs, left = [], Counter(common)
    for o in objects:
        if left[o] > 0:
            left[o] -= 1
            if not runs or runs[-1][0] != o[0]:
                runs.append((o[0], Counter()))
            runs[-1][1][o] += 1
    return runs


def diff_gerber(old, new):
    old, new = Gerber(old), Gerber(new)
    labels = new.labels | old.labels
    out = diff_records("file", {"attributes": old.attributes}, {"attributes": new.attributes})
    a, b = Counter(old.objects), Counter(new.objects)
    gone, added = defaultdict(list), defaultdict(list)
    for side, counts in ((gone, a - b), (added, b - a)):
        for (polarity, geometry, attributes), n in counts.items():
            side[(polarity, geometry)] += [attributes] * n
    lines = []
    for key in gone.keys() | added.keys():
        text = describe_geometry(*key, labels)
        was, now = sorted(gone.get(key, [])), sorted(added.get(key, []))
        for x, y in zip(was, now):
            lines.append(f"{text}: {describe_attributes(x)} -> {describe_attributes(y)}")
        for x in was[len(now) :]:
            lines.append(f"only in the reference: {text} ({describe_attributes(x)})")
        for y in now[len(was) :]:
            lines.append(f"only in the new output: {text} ({describe_attributes(y)})")
    out += sorted(lines)
    if polarity_runs(old.objects, a & b) != polarity_runs(new.objects, a & b):
        out.append("the same objects are drawn in another order relative to the clear areas")
    return out


# --- drill ------------------------------------------------------------------------------------------------


def read_drill(text):
    """(file attributes, holes and slots) of an Excellon file in millimetres with decimal points."""
    attributes, tools, hits = {}, {}, Counter()
    function, tool, at, down, header, ended = "", None, None, False, True, False
    metric = False
    xy = r"X([+-]?\d*\.\d+)Y([+-]?\d*\.\d+)"
    pair = lambda x, y: (int(Fraction(x) * NM), int(Fraction(y) * NM))  # noqa: E731
    for n, line in enumerate(text.splitlines(), 1):
        line = line.strip()
        if m := re.fullmatch(r"; #@! TF(\.\w+),(.*)", line):
            if m[1] not in IGNORED_FILE_ATTRIBUTES:
                attributes[m[1]] = m[2]
        elif m := re.fullmatch(r"; #@! TA\.AperFunction,(.*)", line):
            function = m[1]
        elif m := re.fullmatch(r"T0*(\d+)C([\d.]+)", line):
            tools[m[1]] = (plain(Fraction(m[2])), function)
        elif line.startswith("METRIC"):
            metric = True
        elif line == "%":
            header = False
        elif line in ("", "M48", "FMAT,2", "G90", "G05") or line.startswith(";"):
            continue
        elif line == "M30":
            ended = True
        elif header or ended:
            raise CompareError(f"drill line {n}: `{line}` is not understood")
        elif m := re.fullmatch(r"T0*(\d+)", line):
            if m[1] not in tools and m[1] != "":
                raise CompareError(f"drill line {n}: tool {m[1]} is not defined")
            tool = tools[m[1]]
        elif line in ("M15", "M16", "M17"):
            down = line == "M15"
        elif m := re.fullmatch(r"G00" + xy, line):
            at = pair(*m.groups())
        elif (m := re.fullmatch(r"G01" + xy, line)) and down and tool:
            to = pair(*m.groups())
            hits[(*tool, segment(at, to)[1:])] += 1
            at = to
        elif (m := re.fullmatch(xy + "G85" + xy, line)) and tool:
            hits[(*tool, segment(pair(m[1], m[2]), pair(m[3], m[4]))[1:])] += 1
        elif (m := re.fullmatch(xy, line)) and tool:
            hits[(*tool, (pair(*m.groups()),))] += 1
        else:
            raise CompareError(f"drill line {n}: `{line}` is not understood")
    if not metric or not ended:
        raise CompareError("drill file: not metric or cut off")
    return attributes, hits


def diff_drill(old, new):
    (old_attributes, old_hits), (new_attributes, new_hits) = read_drill(old), read_drill(new)

    def describe(hit):
        diameter, function, at = hit
        what = "hole" if len(at) == 1 else "slot"
        return f"{what} {diameter} mm at {' to '.join(map(point, at))} ({function})"

    out = diff_records("file", {"attributes": old_attributes}, {"attributes": new_attributes})
    return out + diff_counts(old_hits, new_hits, describe)


# --- findings ---------------------------------------------------------------------------------------------


def read_findings(text):
    out = Counter()
    for line in filter(str.strip, text.splitlines()):
        d = json.loads(line)
        out[(d["severity"], d["code"], d.get("path") or "", d["message"])] += 1
    return out


def diff_findings(old, new):
    return diff_counts(
        read_findings(old), read_findings(new), lambda f: f"{f[0]}[{f[1]}]{f' {f[2]}' if f[2] else ''}: {f[3]}"
    )


# --- STEP -------------------------------------------------------------------------------------------------

STEP_TOKEN = re.compile(r"'(?:[^']|'')*'|#\d+|[-+]?\d+\.\d*(?:E[-+]?\d+)?|\s+")
STEP_SETS = ("CLOSED_SHELL", "ADVANCED_BREP_SHAPE_REPRESENTATION", "SHAPE_REPRESENTATION",
             "MECHANICAL_DESIGN_GEOMETRIC_PRESENTATION_REPRESENTATION")  # fmt: skip


def read_step(text):
    """(schema, entity counts by (type, name, hash of the entity with everything it refers to))."""
    schema = re.search(r"FILE_SCHEMA\((.*?)\);", text, re.S)
    data = re.search(r"\bDATA;(.*)ENDSEC;\s*END-ISO-10303-21;", text, re.S)
    if not schema or not data:
        raise CompareError("STEP: no schema or data section")
    entities = {}
    for m in re.finditer(r"#(\d+)\s*=\s*((?:'(?:[^']|'')*'|[^;'])*);", data[1]):
        entities[m[1]] = m[2]
    kinds, refs, hashes = {}, {}, {}
    for i, body in entities.items():
        kinds[i] = re.match(r"\(?\s*([A-Z_0-9]*)", body)[1]
        if kinds[i] == "NEXT_ASSEMBLY_USAGE_OCCURRENCE":
            entities[i] = re.sub(r"\('[^']*'", "(''", body, count=1)  # a running number
        refs[i] = [t[1:] for t in STEP_TOKEN.findall(body) if t[0] == "#"]
    for root in entities:
        stack = [root]
        while stack:
            i = stack[-1]
            if i in hashes:
                stack.pop()
                continue
            if any(r not in entities for r in refs[i]):
                raise CompareError(f"STEP: #{i} refers to an entity that does not exist")
            waiting = [r for r in refs[i] if r not in hashes]
            if waiting:
                if len(stack) > len(entities):
                    raise CompareError("STEP: entities refer to each other in a cycle")
                stack += waiting
                continue

            def token(m):
                t = m[0]
                if t[0] == "'":
                    return t
                return hashes[t[1:]] if t[0] == "#" else "" if t.isspace() else plain(Fraction(t))

            body = STEP_TOKEN.sub(token, entities[i])
            if kinds[i] in STEP_SETS:
                body = re.sub(r"\((\w{64}(?:,\w{64})*)\)", lambda m: ",".join(sorted(m[1].split(","))), body)
            hashes[i] = hashlib.sha256(body.encode()).hexdigest()
            stack.pop()

    def name(i):
        if kinds[i] == "CONTEXT_DEPENDENT_SHAPE_REPRESENTATION":
            usage = next((u for s in refs[i] for u in refs[s] if kinds[u] == "NEXT_ASSEMBLY_USAGE_OCCURRENCE"), None)
            return name(usage) if usage else ""
        at = 1 if kinds[i] == "NEXT_ASSEMBLY_USAGE_OCCURRENCE" else 0
        texts = re.findall(r"'((?:[^']|'')*)'", entities[i])
        return texts[at] if len(texts) > at else ""

    def identity(i):
        """An occurrence without the assembly's own representation, which lists the places of all of them."""
        if kinds[i] != "CONTEXT_DEPENDENT_SHAPE_REPRESENTATION":
            return hashes[i]
        own = [r for s in refs[i] for r in refs[s] if kinds[r] != "SHAPE_REPRESENTATION"]
        return " ".join(hashes[r] for r in own)

    named = ("CONTEXT_DEPENDENT_SHAPE_REPRESENTATION", "PRODUCT")
    return schema[1], Counter((kinds[i], name(i) if kinds[i] in named else "", identity(i)) for i in entities)


def diff_step(old, new):
    (old_schema, a), (new_schema, b) = read_step(old), read_step(new)
    out = [] if old_schema == new_schema else [f"schema {old_schema} -> {new_schema}"]
    gone, added = a - b, b - a
    for kind, what in (("PRODUCT", "product"), ("CONTEXT_DEPENDENT_SHAPE_REPRESENTATION", "occurrence")):
        was = Counter({k[1]: 0 for k in gone if k[0] == kind})
        now = Counter({k[1]: 0 for k in added if k[0] == kind})
        for k, n in gone.items():
            was[k[1]] += n if k[0] == kind else 0
        for k, n in added.items():
            now[k[1]] += n if k[0] == kind else 0
        for name in sorted(k for k in was.keys() | now.keys() if was[k] or now[k]):
            if was[name] and now[name]:
                out.append(f"{what} {name}: its shape, placement or product data differs")
            else:
                out.append(f"{what} {name}: only in the {'reference' if was[name] else 'new output'}")
    totals = Counter(), Counter()
    for total, counts in zip(totals, (gone, added)):
        for (kind, _, _), n in counts.items():
            total[kind or "complex entity"] += n
    for kind in sorted(totals[0].keys() | totals[1].keys()):
        out.append(f"{kind}: {totals[0][kind]} only in the reference, {totals[1][kind]} only in the new output")
    return out


# --- directories ------------------------------------------------------------------------------------------


def outputs(folder):
    """section name -> (file, comparison) of the outputs in `folder`."""
    out = {}

    def add(section, path, compare):
        if section in out:
            raise CompareError(f"{folder}: both {out[section][0].name} and {path.name} are the output `{section}`")
        out[section] = (path, compare)

    if not folder.is_dir():
        raise CompareError(f"{folder} is not a directory")
    for path in sorted(folder.glob("*.netlist")):
        add("netlist", path, diff_netlist)
    fab = folder / "fab"
    tables = (
        ("-jlcpcb-bom.csv", "bom jlcpcb", table_diff("line", "Designator")),
        ("-jlcpcb-cpl.csv", "placements jlcpcb", table_diff("part", "Designator", numbers=True)),
        ("-bom.csv", "bom csv", table_diff("line", "References", ignored=("Item",))),
        ("-bom.json", "bom", diff_bom_json),
        ("-pos.csv", "placements", table_diff("part", "Ref", numbers=True)),
        (".gbrjob", "job", diff_job),
        (".ipc", "ipc-d-356", diff_ipc),
    )
    for path in sorted(fab.glob("*")):
        if path.suffix in (".gbr", ".drl"):
            m = re.search(r"TF\.FileFunction,([^*\n]+)", read(path))
            if not m:
                raise CompareError(f"{path} has no .FileFunction")
            is_drill = path.suffix == ".drl"
            add(f"{'drill' if is_drill else 'gerber'} {m[1].strip()}", path, diff_drill if is_drill else diff_gerber)
        elif known := next((t for t in tables if path.name.endswith(t[0])), None):
            add(known[1], path, known[2])
    for path in sorted((folder / "findings").glob("*.jsonl")):
        add(f"findings {path.stem}", path, diff_findings)
    for path in sorted(folder.glob("*.step")):
        add("step", path, diff_step)
    return out


def read(path):
    try:
        return path.read_text(encoding="utf-8")
    except (OSError, UnicodeDecodeError) as e:
        raise CompareError(f"{path}: {e}") from e


def compare(reference, new):
    """[(section, differences)] of every output of the two directories."""
    old, new_outputs = outputs(reference), outputs(new)
    if not old:
        raise CompareError(f"{reference} holds no outputs")
    out = []
    for section in list(old) + [s for s in new_outputs if s not in old]:
        if section not in new_outputs:
            out.append((section, [f"no such output in {new}"]))
        elif section not in old:
            out.append((section, [f"{new_outputs[section][0].name} is not in the reference"]))
        else:
            (a, diff), (b, _) = old[section], new_outputs[section]
            texts = read(a), read(b)
            try:
                out.append((section, [] if texts[0] == texts[1] else diff(*texts)))
            except (CompareError, ValueError, KeyError, TypeError, IndexError, AttributeError, ZeroDivisionError) as e:
                raise CompareError(f"{a} or {b}: {type(e).__name__}: {e}") from e
    return out


# --- manifest ---------------------------------------------------------------------------------------------


def manifest(folder):
    """The manifest text of a reference: SHA-256 of every file but itself and the README (`sha256sum -c`)."""
    files = sorted(p for p in folder.rglob("*") if p.is_file() and p.relative_to(folder).as_posix() not in (MANIFEST, "README.md"))
    return "".join(f"{hashlib.sha256(p.read_bytes()).hexdigest()}  {p.relative_to(folder).as_posix()}\n" for p in files)


def verify(folder):
    """What is wrong with a reference by its manifest."""
    if not (folder / MANIFEST).is_file():
        return [f"{folder} has no {MANIFEST}"]
    listed = {name: digest for digest, name in (line.split("  ", 1) for line in read(folder / MANIFEST).splitlines())}
    actual = {name: digest for digest, name in (line.split("  ", 1) for line in manifest(folder).splitlines())}
    out = [f"{n} is listed but missing" for n in sorted(listed.keys() - actual.keys())]
    out += [f"{n} is not listed" for n in sorted(actual.keys() - listed.keys())]
    return out + [f"{n} has another hash" for n in sorted(listed.keys() & actual.keys()) if listed[n] != actual[n]]


def main(argv=None):
    ap = argparse.ArgumentParser(description="Compare a board's outputs with a reference of spec/boards/ by meaning.")
    ap.add_argument("reference", type=Path)
    ap.add_argument("new", type=Path, nargs="?")
    ap.add_argument("--limit", type=int, default=0, help="differences listed per output (default: all)")
    mode = ap.add_mutually_exclusive_group()
    mode.add_argument("--verify", action="store_true", help="only check the reference against its manifest")
    mode.add_argument("--write-manifest", action="store_true", help="write the manifest of a new reference")
    args = ap.parse_args(argv)
    if (args.new is None) != (args.verify or args.write_manifest):
        ap.error("give a new output directory, or --verify or --write-manifest without one")
    if args.write_manifest:
        (args.reference / MANIFEST).write_text(manifest(args.reference), encoding="utf-8")
        return 0
    if damage := verify(args.reference):
        print(f"board_compare: damaged reference {args.reference}", *damage, sep="\n  ", file=sys.stderr)
        return 2
    if args.verify:
        print(f"board_compare: {args.reference} matches its manifest")
        return 0
    try:
        result = compare(args.reference, args.new)
    except CompareError as e:
        print(f"board_compare: {e}", file=sys.stderr)
        return 2
    total = 0
    for section, lines in result:
        total += len(lines)
        print(f"{section}: {'equal' if not lines else f'{len(lines)} differences'}")
        shown = lines[: args.limit] if args.limit > 0 else lines
        for line in shown:
            print(f"  {line}")
        if len(shown) < len(lines):
            print(f"  .. and {len(lines) - len(shown)} more")
    print(f"board_compare: {len(result)} outputs, {total} differences")
    return 1 if total else 0


if __name__ == "__main__":
    sys.exit(main())
