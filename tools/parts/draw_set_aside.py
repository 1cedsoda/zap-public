"""Draws the ten categories nobody looks at before the traits are written (docs/parts/21-taxonomy.typ, "Proof").

    uv run tools/parts/draw_set_aside.py > parts/data/taxonomy/set_aside.toml

The order is by a hash of seed, pool and id, so the draw can be repeated without a random generator. Of ETIM only
the names of groups and classes are read, never the features.
"""

import csv
import hashlib
import re
import tomllib
from pathlib import Path

SEED = "20261228"
ETIM = Path.home() / ".cache/zapsourcing/taxonomy/etim11"
# One class per group at most, so that five fasteners cannot stand for mechanics.
MECHANICAL_GROUPS = [
    "EG015910",  # Seals
    "EG020017",  # Machine element
    "EG020045",  # Fasteners and anchoring systems
    "EG021006",  # Accessories/components for fasteners
    "EG020069",  # Flow control valves
    "EG020066",  # Fans and ventilators
    "EG020071",  # Hydraulic fittings
    "EG019730",  # Rods, bands and wire material
]
NOT_A_CATEGORY = re.compile(r"accessor|spare part|assortment|\bset\b", re.I)


def rank(pool: str, key: str) -> str:
    return hashlib.sha256(f"{SEED}|{pool}|{key}".encode()).hexdigest()


def rows(name: str) -> list[dict[str, str]]:
    with open(ETIM / name, encoding="utf-16", newline="") as f:
        return list(csv.DictReader(f, delimiter=";"))


groups = {r["ARTGROUPID"]: r["GROUPDESC"] for r in rows("ETIMARTGROUP.csv")}
classes = rows("ETIMARTCLASS.csv")
ours = tomllib.loads(Path("parts/data/truth/taxonomy.toml").read_text())

print("# The ten categories set aside before any trait was written. Drawn by tools/parts/draw_set_aside.py; do not edit.")
print(f'seed = "{SEED}"')
for group in sorted(MECHANICAL_GROUPS, key=lambda g: rank("mechanical", g))[:5]:
    pool = [c for c in classes if c["ARTGROUPID"] == group and not NOT_A_CATEGORY.search(c["ARTCLASSDESC"])]
    c = min(pool, key=lambda c: rank("mechanical", c["ARTCLASSID"]))
    print(f'\n[[category]]\npool = "mechanical"\nschema = "etim"\nid = "{c["ARTCLASSID"]}"')
    print(f'name = "{c["ARTCLASSDESC"]}"\ngroup = "{groups[group]}"')
for pool, sections, count in [
    ("passive_electromechanical", ["passive", "protection", "electromechanical"], 3),
    ("semiconductor", ["discrete", "opto", "integrated"], 2),
]:
    ids = [(s, k) for s in sections for k in ours[s]]
    for section, key in sorted(ids, key=lambda p: rank(pool, p[1]))[:count]:
        print(f'\n[[category]]\npool = "{pool}"\nschema = "zs"\nid = "{key}"\nname = "{key}"\ngroup = "{section}"')
