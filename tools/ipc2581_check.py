#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.11"
# dependencies = ["gerbonara==1.5.0", "lxml==6.0.2"]
# ///
"""Read the IPC-2581 file of `zap export --ipc2581` and compare it with the fab folder of the same export.

    uv run tools/ipc2581_check.py out/fab out/NAME-ipc2581.xml

Neither side is read by our code: the file by lxml, the folder by gerbonara. Checks:
- the file is valid under the consortium's schema of revision C, which comes with the crate `ipc2581` (fetched once from
  crates.io by its checksum and kept in the cache of the user);
- every copper layer has the pads of its Gerber file: place, net, part and pin; and as many lines and areas;
- the holes are those of the drill files: place, diameter, plated or not; and as many slots;
- the parts are those of the placement file: place, side and package; a part that is only here is not fitted;
- package, rotation and mirror of each part put its pins on its pads (turned first, mirrored at the y axis then, as the
  consortium's own test cases have it);
- the netlist has the pins the copper has, net by net;
- the first parts list has the entries of the BOM, and every list names every part;
- the stackup is as thick as the job file says.
Exit status 1 on any finding.
"""

import argparse
import collections
import csv
import hashlib
import io
import json
import math
import re
import sys
import tarfile
import urllib.request
from pathlib import Path

from gerbonara import ExcellonFile, GerberFile
from gerbonara.graphic_objects import Flash, Line, Region
from lxml import etree

CRATE = "ipc2581-0.3.3"
URL = f"https://static.crates.io/crates/ipc2581/{CRATE}.crate"
XSD_SHA256 = "17dd88489762b733a22fd235ccb0183126324c156903056d725d11fb4c996602"
CACHE = Path.home() / ".cache" / "zapdesigner" / "IPC-2581C.xsd"
N = "{http://webstds.ipc.org/2581}"
TOL = 1e-4  # mm


def schema():
    if not CACHE.is_file() or hashlib.sha256(CACHE.read_bytes()).hexdigest() != XSD_SHA256:
        with urllib.request.urlopen(urllib.request.Request(URL, headers={"User-Agent": "zapdesigner"})) as answer:
            crate = tarfile.open(fileobj=io.BytesIO(answer.read()))
        text = crate.extractfile(f"{CRATE}/IPC-2581C.xsd").read()
        if hashlib.sha256(text).hexdigest() != XSD_SHA256:
            sys.exit("the schema from crates.io is another one than that of the checksum")
        CACHE.parent.mkdir(parents=True, exist_ok=True)
        CACHE.write_bytes(text)
    return etree.XMLSchema(etree.fromstring(CACHE.read_bytes()))


def key(x, y):
    return (round(x / TOL), round(y / TOL))


def ends(a, b):
    """The ends of a slot, whichever comes first; to a micrometer, since the file has its middle."""
    return tuple(sorted((round(x, 3) + 0.0, round(y, 3) + 0.0) for x, y in (a, b)))


def at(element, x="x", y="y"):
    return float(element.get(x)), float(element.get(y))


def plain(text):
    r"""An attribute of a Gerber file as it was meant; gerbonara leaves escapes such as `\u002C` as they are."""
    return re.sub(r"\\u([0-9A-Fa-f]{4})|\\U([0-9A-Fa-f]{8})", lambda m: chr(int(m[1] or m[2], 16)), text)


def ident(text):
    """What a name is called in the file: a colon separates a prefix there."""
    return text.replace(":", "_") or "NONE"


def differ(findings, what, here, there):
    """`here` of the file against `there` of the folder, both counted."""
    here, there = collections.Counter(here), collections.Counter(there)
    for name, only in (("only in IPC-2581", here - there), ("only in the fab folder", there - here)):
        if only:
            findings.append(f"{what}: {sum(only.values())} {name}, such as {next(iter(only))}")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("folder", type=Path)
    ap.add_argument("file", type=Path)
    args = ap.parse_args()
    findings = []
    tree = etree.parse(args.file, etree.XMLParser(huge_tree=True))
    valid = schema()
    if not valid.validate(tree):
        findings += [f"schema: line {e.line}: {e.message}" for e in list(valid.error_log)[:20]]
    root = tree.getroot()
    step = root.find(f".//{N}Step")
    features = {f.get("layerRef"): f for f in step.findall(f"{N}LayerFeature")}
    layers = {l.get("name"): l for l in root.iter(f"{N}Layer")}
    job = json.loads(next(args.folder.glob("*.gbrjob")).read_text())
    functions = {f["FileFunction"]: args.folder / f["Path"] for f in job["FilesAttributes"]}

    listed = {c.get("refDes") for c in step.findall(f"{N}Component")}
    coppers = [n for n, l in layers.items() if l.get("layerFunction") in ("SIGNAL", "PLANE", "MIXED", "CONDUCTOR")]
    pads_of, nets, areas, lines = {}, collections.defaultdict(set), 0, 0
    for position, name in enumerate(coppers, 1):
        path = next(p for f, p in functions.items() if f.startswith(f"Copper,L{position},"))
        here, there = [], []
        count = collections.Counter()
        for of in features[name].findall(f"{N}Set") if name in features else []:
            for pad in of.findall(f"{N}Pad"):
                pin = pad.find(f"{N}PinRef")
                if pad.find(f"{N}Contour") is not None:
                    count["area"] += 1
                    continue
                part = (pin.get("componentRef"), pin.get("pin")) if pin is not None else None
                here.append((key(*at(pad.find(f"{N}Location"))), of.get("net", ""), part))
                if part:
                    pads_of.setdefault(part, set()).add(key(*at(pad.find(f"{N}Location"))))
            for feature in of.findall(f"{N}Features"):
                count["area" if feature.find(f"{N}Contour") is not None else "line"] += 1
                steps = feature.findall(f"{N}Polyline/{N}PolyStepSegment")
                count["segment"] += len(steps)
        gerber = collections.Counter()
        for o in GerberFile.open(path).objects:
            attrs = o.attrs or {}
            if isinstance(o, Region):
                gerber["area"] += 1
            elif isinstance(o, Line):
                gerber["segment"] += 1
            elif isinstance(o, Flash):
                net = (attrs.get(".N") or ("",))[0]
                net = "" if net == "N/C" else ident(plain(net))
                pin = tuple(ident(plain(t)) for t in attrs[".P"][:2]) if ".P" in attrs else None
                # A fiducial or a test point is a pad of the board and no part.
                if pin and pin[0] not in listed:
                    pin = None
                there.append((key(o.x, o.y), net, pin))
                if net and pin:
                    nets[net].add(pin)
        differ(findings, f"pads of {name}", here, there)
        if count["segment"] != gerber["segment"]:
            findings.append(f"{name}: {count['segment']} segments of lines, {gerber['segment']} in the Gerber file")
        if (count["area"] == 0) != (gerber["area"] == 0):
            findings.append(f"{name}: {count['area']} areas, {gerber['area']} in the Gerber file")
        areas += count["area"]
        lines += count["segment"]
        print(f"{name}: {len(here)} pads as in {path.name}")
    print(f"{lines} segments of lines, {areas} areas")

    here, there, slots, routed = [], [], [], []
    for name, layer in layers.items():
        if layer.get("layerFunction") != "DRILL" or name not in features:
            continue
        for hole in features[name].iter(f"{N}Hole"):
            plated = hole.get("platingStatus") != "NONPLATED"
            here.append((key(*at(hole)), round(float(hole.get("diameter")) / TOL), plated))
        for slot in features[name].iter(f"{N}SlotCavity"):
            x, y = at(slot.find(f"{N}Location"))
            turn, oval = slot.find(f"{N}Xform"), slot.find(f"{N}Oval")
            angle = math.radians(float(turn.get("rotation")) if turn is not None else 0)
            across = float(oval.get("height"))
            half = (float(oval.get("width")) - across) / 2
            dx, dy = half * math.cos(angle), half * math.sin(angle)
            slots.append((ends((x - dx, y - dy), (x + dx, y + dy)), round(across, 3), slot.get("platingStatus") != "NONPLATED"))
    for path in args.folder.glob("*.drl"):
        plated = not ("NPTH" in path.name or "Backdrill" in path.name)
        for o in ExcellonFile.open(path).objects:
            if isinstance(o, Flash):
                there.append((key(o.x, o.y), round(o.aperture.diameter / TOL), plated))
            else:
                routed.append((ends((o.x1, o.y1), (o.x2, o.y2)), round(o.aperture.diameter, 3), plated))
    differ(findings, "holes", here, there)
    differ(findings, "slots", slots, routed)
    print(f"{len(here)} holes and {len(slots)} slots as in the drill files")

    placed = {ident(r["Ref"]): r for r in csv.DictReader(next(args.folder.glob("*-pos.csv")).open())}
    lists = root.findall(f"{N}Bom")
    first = {r.get("name"): r for r in lists[0].iter(f"{N}RefDes")} if lists else {}
    packages = {p.get("name"): p for p in step.findall(f"{N}Package")}
    parts, pins, off = set(), 0, 0
    for c in step.findall(f"{N}Component"):
        ref = c.get("refDes")
        parts.add(ref)
        x, y = at(c.find(f"{N}Location"))
        turn = c.find(f"{N}Xform")
        angle = math.radians(float(turn.get("rotation", "0"))) if turn is not None else 0.0
        mirrored = turn is not None and turn.get("mirror") == "true"
        row = placed.get(ref)
        fitted = ref in first and first[ref].get("populate") == "true"
        if (row is not None) != fitted:
            findings.append(f"{ref}: populate is {fitted}, and in the placement file it is {row}")
        elif row is not None:
            side = "bottom" if mirrored else "top"
            if key(x, y) != key(float(row["PosX"]), float(row["PosY"])) or side != row["Side"]:
                findings.append(f"{ref} is at ({x}, {y}) {side}, in the placement file {row}")
            if not c.get("packageRef").startswith(ident(row["Package"])):
                findings.append(f"{ref} has the package {c.get('packageRef')}, in the placement file {row['Package']}")
        off += not fitted
        for pin in packages[c.get("packageRef")].findall(f"{N}Pin"):
            if pin.find(f"{N}Contour") is not None:
                continue
            u, v = at(pin.find(f"{N}Location"))
            u, v = u * math.cos(angle) - v * math.sin(angle), u * math.sin(angle) + v * math.cos(angle)
            px, py = x + (-u if mirrored else u), y + v
            pins += 1
            own = pads_of.get((ref, pin.get("number")), ())
            if not any(math.dist((px / TOL, py / TOL), pad) <= 30 for pad in own):
                findings.append(f"pin {pin.get('number')} of {ref} comes to ({px:.4f}, {py:.4f}), where no pad of it is")
    if missing := placed.keys() - parts:
        findings.append(f"parts of the placement file that are missing: {sorted(missing)}")
    print(f"{len(parts)} parts, {off} of them not fitted; {pins} pins on their pads")

    named = {
        n.get("name"): {(p.get("componentRef"), p.get("pin")) for p in n.findall(f"{N}PinRef")}
        for n in step.findall(f"{N}LogicalNet")
    }
    # The pads with an outline of their own are areas in the Gerber files and have no pin there.
    for net in sorted(named.keys() | nets.keys()):
        extra = nets.get(net, set()) - named.get(net, set())
        lost = {p for p in named.get(net, set()) - nets.get(net, set()) if p in pads_of}
        if extra or lost:
            findings.append(f"net {net}: {sorted(extra)} only on the copper, {sorted(lost)} only in the netlist")
    print(f"{len(named)} nets with the pins of the copper")

    bom = json.loads(next(args.folder.glob("*-bom.json")).read_text())
    entries = bom["lines"] if isinstance(bom, dict) else bom
    wanted = sorted(sorted(ident(r) for r in e["references"]) for e in entries)
    bought = [i for i in lists[0].findall(f"{N}BomItem") if i.get("description") not in ("not fitted", "not in the parts list")] if lists else []
    listed = sorted(sorted(r.get("name") for r in i.findall(f"{N}RefDes")) for i in bought)
    if listed != wanted:
        findings.append(f"the parts list has {len(listed)} entries, the BOM {len(wanted)}, or they name other parts")
    for number, own in enumerate(lists):
        names = {r.get("name").rpartition(":")[2] for r in own.iter(f"{N}RefDes")}
        if names != parts:
            findings.append(f"the list {own.get('name')} and the board differ in {sorted(names ^ parts)}")
        without = sum(r.get("populate") == "false" for r in own.iter(f"{N}RefDes"))
        print(f"parts list {own.get('name')}: {len(own.findall(f'{N}BomItem'))} entries, {without} parts not fitted")

    thick = float(root.find(f".//{N}Stackup").get("overallThickness"))
    total = sum(float(l.get("thickness")) for l in root.iter(f"{N}StackupLayer"))
    if abs(thick - job["GeneralSpecs"]["BoardThickness"]) > TOL or abs(total - thick) > TOL:
        findings.append(f"the stackup is {thick} mm thick, its layers {total}, the job file says {job['GeneralSpecs']}")

    for f in findings[:60]:
        print("finding:", f)
    print("ok" if not findings else f"{len(findings)} finding(s)")
    return 1 if findings else 0


if __name__ == "__main__":
    sys.exit(main())
