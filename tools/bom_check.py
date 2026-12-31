#!/usr/bin/env python3
"""Is a parts list ordered by its order numbers what it says it is? Read from the exported files and the offers alone.

    python3 tools/bom_check.py --supply examples/sensor-node/supply out/fab [out/smt/bom.csv ..]

A fab buys by the order number (JLCPCB's `C5184243`); the maker and the maker's number beside it are for people. Nothing
here knows how `zap` chooses parts or groups lines: the order number of each line is looked up in the offers that were
fetched (`supply/**/*.json`), and what the line says about itself has to be what the offer says. Files: every `*bom.csv` and
`*bom.json` in a folder, JLCPCB's form (`Comment, Designator, Footprint, LCSC Part #`), PCBWay's and the general one.
Reported, each as one line:
- `unknown`: an order number that no offer has;
- `number`: the maker's number is not that of the offer (in JLCPCB's form the comment, where it is no value like `100nF`);
- `maker`: another manufacturer than the offer's;
- `alternate`: the part that is bought, listed as its own alternate.

Lines without an order number are counted and not judged. Exit status: 0 the lists say what is bought, 1 findings, 2 a file this
tool cannot read, or lists without a single order number.
"""

import argparse
import csv
import json
import re
import sys
from pathlib import Path

GENERAL = {"References", "Manufacturer", "MPN"}
JLCPCB = {"Comment", "Designator", "LCSC Part #"}
PCBWAY = {"Reference Designator", "Manufacturer Name", "Manufacturer Part Number", "Distributor Part Number"}
# `100nF`, `4.7kOhm`, `1uF +-10%`, `27pF .. 33pF`: a number with a unit, not the digits a part number starts with.
VALUE = re.compile(r"[\d.]+ ?(?:[pnumkMGµ]?(?:F|H|Hz|Ohm|Ω|V|A|W)|%)(?=$|[ ,;±+/@.])")


class Unreadable(Exception):
    """An input this tool cannot read. Never skipped: an unread list would look right."""


class Line:
    def __init__(self, file, references, sku, maker, number, alternates=()):
        self.file, self.references, self.sku = file, references, sku
        self.maker, self.number, self.alternates = maker, number, list(alternates)


# --- the offers ---------------------------------------------------------------------------------------------


def read_offers(paths):
    """What each order number stands for: a set of (maker, number), as several files may have it."""
    files = []
    for path in paths:
        files += sorted(path.rglob("*.json")) if path.is_dir() else [path]
    offers = {}
    for file in files:
        try:
            parts = json.loads(file.read_text(encoding="utf-8"))["parts"]
            for offer in (o for of in parts.values() for o in of):
                if offer["sku"]:
                    offers.setdefault(offer["sku"], set()).add((offer["manufacturer"], offer["mpn"].strip()))
        except (OSError, ValueError, KeyError, TypeError, AttributeError) as e:
            raise Unreadable(f"{file}: no offers: {e!r}") from e
    if not offers:
        raise Unreadable(f"no offers in {', '.join(map(str, paths))}")
    return offers


# --- the lists ----------------------------------------------------------------------------------------------


def read_csv(file, text):
    rows = csv.DictReader(text.splitlines())
    columns = set(rows.fieldnames or [])
    if JLCPCB <= columns:
        for row in rows:
            comment = row["Comment"].strip()
            number = None if VALUE.match(comment) else comment
            yield Line(file, row["Designator"].replace(",", " "), row["LCSC Part #"].strip(), None, number)
    elif PCBWAY <= columns:
        for row in rows:
            sku, maker = row["Distributor Part Number"].strip(), row["Manufacturer Name"]
            yield Line(file, row["Reference Designator"].replace(",", " "), sku, maker, row["Manufacturer Part Number"])
    elif GENERAL <= columns:
        for row in rows:
            alternates = [a.strip() for a in (row.get("Alternates") or "").split(";") if a.strip()]
            sku = (row.get("SKU") or "").strip()
            yield Line(file, row["References"], sku, row["Manufacturer"], row["MPN"], alternates)
    else:
        raise Unreadable(f"{file}: not a parts list, its columns are {sorted(columns)}")


def read_json(file, text):
    for line in json.loads(text)["lines"]:
        supply = line.get("supply") or {}
        yield Line(
            file,
            " ".join(line["references"]),
            supply.get("sku") or "",
            line["manufacturer"] or "",
            line["mpn"] or "",
            supply.get("alternates") or [],
        )


def read_lists(paths):
    files = []
    for path in paths:
        if path.is_dir():
            files += sorted(f for f in path.rglob("*bom.*") if f.suffix in (".csv", ".json"))
        else:
            files.append(path)
    if not files:
        raise Unreadable(f"no parts list in {', '.join(map(str, paths))}")
    for file in files:
        try:
            read = read_json if file.suffix == ".json" else read_csv
            yield from read(file, file.read_text(encoding="utf-8"))
        except (OSError, ValueError, KeyError, TypeError, AttributeError) as e:
            raise Unreadable(f"{file}: {e!r}") from e


# --- what they say ------------------------------------------------------------------------------------------


def words(maker):
    """`UNI-ROYAL(Uniroyal Elec)` is `uniroyal`, `uniroyal`, `elec`."""
    split = (re.sub(r"[^a-z0-9]", "", w) for w in re.split(r"[\s(),]+", maker.lower()))
    return [w for w in split if w]


def same_maker(a, b):
    """Distributors spell makers their own way: the first word counts (`Samsung Electro-Mechanics`), also in
    brackets (`HRS(Hirose)`), or the initials (`GCT`, `Global Connector Technology`)."""
    leads = lambda name: {words(part)[0] for part in (name, *re.findall(r"\(([^)]*)\)", name)) if words(part)}
    if leads(a) & leads(b):
        return True
    a, b = words(a), words(b)
    if not a or not b:
        return False
    initials = lambda short, long: len(short) == 1 and len(long) > 1 and short[0] == "".join(w[0] for w in long)
    return initials(a, b) or initials(b, a)


def check(lines, offers):
    """The findings as text, how many lines were compared, and how many have no order number."""
    findings, compared, without = [], 0, 0
    for line in lines:
        if not line.sku:
            without += 1
            continue
        compared += 1
        where = f"{line.file}: {line.references} ({line.sku})"
        sold = offers.get(line.sku)
        if sold is None:
            findings.append(f"unknown: {where}: no offer has this order number")
            continue
        is_text = " or ".join(sorted(f"{maker} {number}".strip() for maker, number in sold))
        fits = [(m, n) for m, n in sold if line.number is None or n.upper() == line.number.strip().upper()]
        if not fits:
            findings.append(f"number: {where}: says `{line.number}`, the order number is {is_text}")
        # The list of a JLCPCB account does not say who made a part.
        makers = {m for m, _ in sold if m}
        if line.maker is not None and makers and not any(same_maker(line.maker, m) for m in makers):
            findings.append(f"maker: {where}: says `{line.maker}`, the order number is {is_text}")
        for alternate in line.alternates:
            for maker, number in sold:
                own = alternate.upper().endswith(" " + number.upper())
                if own and same_maker(alternate[: -len(number)], maker):
                    findings.append(f"alternate: {where}: `{alternate}` is the part that is bought")
    return findings, compared, without


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("lists", nargs="+", type=Path, help="exported lists, or folders with them")
    ap.add_argument("--supply", action="append", required=True, type=Path, help="a file of offers, or a folder of them")
    args = ap.parse_args(argv)
    try:
        findings, compared, without = check(list(read_lists(args.lists)), read_offers(args.supply))
    except Unreadable as e:
        print(f"bom_check: {e}", file=sys.stderr)
        return 2
    for finding in findings:
        print(finding)
    print(f"bom_check: {compared} lines compared, {without} without an order number, {len(findings)} findings")
    if not compared:
        print("bom_check: no line has an order number, nothing was compared", file=sys.stderr)
        return 2
    return 1 if findings else 0


if __name__ == "__main__":
    sys.exit(main())
