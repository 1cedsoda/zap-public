#!/usr/bin/env python3
"""Turns supply snapshots into invented ones: python3 tools/invent_offers.py SNAPSHOT..

What a distributor answers may not be passed on, so the snapshots of the examples and tests are made up. Part numbers, makers
and order numbers stay, because a wrong order number would order a wrong part. Price, stock and quantities are computed here
from the part number and its package alone; none is read from the snapshot. Only the parts that the lock of the project
beside the snapshot chose or names as alternates are kept, and the chosen one is the cheapest.
"""

import hashlib
import json
import re
import sys
from pathlib import Path

SOURCE = "invented"
# USD for one passive by the package a snapshot gives it.
PASSIVE = {"0201": 0.002, "0402": 0.002, "0603": 0.004, "0805": 0.01, "1206": 0.04, "1210": 0.08}
# Different contexts of the sensor node chose different lengths of its connector; the first is that of `Proto`.
PRICES = {"USB4105-GF-A-120": 0.2, "USB4105-GF-A-060": 0.25, "USB4105-GF-A": 0.3}
FAMILIES = re.compile(r"^(\d{4}W[AG]|RC\d{4}|GRM|CL\d\d|CC\d{4}|\d{4}(CG|B|X)\d)")


def number(text, below):
    return int(hashlib.sha256(text.encode()).hexdigest()[:8], 16) % below


def locked(project):
    """The part numbers and order numbers a lock chose, and the part numbers it names as alternates."""
    chosen, named = set(), set()
    for file in sorted(project.glob("zap.lock/select/*.toml")):
        for line in file.read_text().splitlines():
            if "result = {" not in line:
                continue
            alternates, _, rest = line.partition("], def = ")
            if rest:
                named.update(re.findall(r"mpn = \"([^\"]+)\"", alternates))
            chosen.update(re.findall(r"(?:mpn|sku) = \"([^\"]+)\"", rest or line))
    return chosen, named


def price(old):
    """USD for one."""
    mpn, package = old["mpn"], old.get("package") or ""
    if not FAMILIES.match(mpn):
        return PRICES.get(mpn) or 0.05 * 2 ** number(mpn, 5)
    base = PASSIVE.get(package[:4], 0.1)
    return base / 2 if mpn.startswith("RC") or re.match(r"\d{4}W", mpn) else base


def offer(old, unit):
    breaks = [{"quantity": q, "unit_price": f"{unit * part:.4f}"} for q, part in ((1, 1), (100, 0.8), (1000, 0.6))]
    return {
        **{key: old[key] for key in ("distributor", "sku", "manufacturer", "mpn")},
        "stock": 10_000 * (1 + number(old["mpn"], 9)),
        "moq": 1,
        "currency": "USD",
        "price_breaks": breaks,
        "lifecycle": "unknown",
        "package": old.get("package") or "",
        "attributes": {"jlcpcb.library": "basic" if FAMILIES.match(old["mpn"]) else "extended"},
    }


def invented(snapshot, chosen, named):
    parts = {}
    for key, offers in snapshot["parts"].items():
        order = sorted(
            offers,
            key=lambda o: (o["sku"] not in chosen, o["mpn"] not in chosen, o["mpn"] not in named, o["mpn"], o["sku"]),
        )
        kept = [o for o in order if o["mpn"] in chosen or o["mpn"] in named] or order[:1]
        # Beside a chosen offer the others cost more, also those that stand under a part number of their own.
        first = 0 if kept and kept[0]["sku"] in chosen else 1
        made = [offer(old, price(kept[0]) * (1 + 0.5 * (first + rank))) for rank, old in enumerate(kept)]
        parts[key] = sorted(made, key=lambda o: (o["distributor"], o["sku"]))
    return {**snapshot, "sources": [SOURCE], "parts": parts}


def main(files):
    for file in map(Path, files):
        projects = [p for p in file.resolve().parents if (p / "zap.lock").is_dir()]
        chosen, named = locked(projects[0]) if projects else (set(), set())
        made = invented(json.loads(file.read_text()), chosen, named)
        file.write_text(json.dumps(made, indent=2, ensure_ascii=False) + "\n")
        print(file, sum(map(len, made["parts"].values())), "offers")


if __name__ == "__main__":
    main(sys.argv[1:])
