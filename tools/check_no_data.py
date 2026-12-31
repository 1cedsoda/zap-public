#!/usr/bin/env python3
"""No collected data in the repository: python3 tools/check_no_data.py

What a distributor answered, a maker's document or a picture of a website may not be passed on. Only invented offers
(`tools/invent_offers.py`), and pictures only where they are part of a program or a test, are committed.
"""

import json
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
# A snapshot of `zap supply import` names the kind of its list; the two lists of the examples are made up.
# Where pictures and documents belong to a program, a test or a chapter.
PICTURES = ("crates/io/zap-io/tests/fixtures/", "crates/ui/zap-ui/assets/", "crates/app/zap-web/", "crates/app/zap-desktop/", "docs/img/", "parts/web/", "examples/")
KINDS = (".png", ".jpg", ".jpeg", ".webp", ".gif", ".pdf", ".sqlite", ".db", ".xlsx")
INVENTED = {"invented", "snapshot", "jlcpcb-account-csv", "csv"}


def problems(files):
    for name in files:
        path = ROOT / name
        if path.suffix.lower() in KINDS and not name.startswith(PICTURES):
            yield f"{name}: a {path.suffix[1:]} file; data and pictures belong into zap.data (tools/data.py)"
        if "/supply/" in f"/{name}" and path.suffix == ".json":
            sources = set(json.loads(path.read_text()).get("sources", []))
            if not sources <= INVENTED:
                yield f"{name}: offers of {', '.join(sorted(sources - INVENTED))}; tools/invent_offers.py makes them up"


def main():
    listed = subprocess.run(["git", "ls-files", "-z"], cwd=ROOT, check=True, capture_output=True, text=True).stdout
    found = list(problems(n for n in listed.split("\0") if n and (ROOT / n).is_file()))
    print("\n".join(found) or "check_no_data: 0 findings")
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main())
