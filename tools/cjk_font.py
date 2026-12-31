#!/usr/bin/env python3
"""Makes the Chinese font of the browser: a subset of Noto Sans SC in one weight.

    uv run --with fonttools tools/cjk_font.py NotoSansSC.ttf

NotoSansSC.ttf is the variable font of https://github.com/google/fonts/tree/main/ofl/notosanssc (OFL 1.1, version
2.004). The subset has the characters of GB 2312, which covers ordinary Simplified Chinese (names and comments in
designs), and every character of `zh.ftl` and of the std vocabulary. Latin letters stay with IBM Plex.

It is written to crates/app/zap-web/fonts/ under a name with a hash of its content, because `zap` lets browsers keep
files for good, and index.html and web.rs are to name it: `tools/check_strings.py` says when they do not.
"""

import argparse
import hashlib
import io
import sys
from pathlib import Path

from fontTools import subset
from fontTools.ttLib import TTFont
from fontTools.varLib import instancer

import check_strings

ROOT = Path(__file__).resolve().parent.parent


def gb2312():
    """The characters of GB 2312: rows 1 to 9 are signs, 16 to 87 Han characters."""
    found = set()
    for row in [*range(1, 10), *range(16, 88)]:
        for cell in range(1, 95):
            try:
                found.add(bytes([0xA0 + row, 0xA0 + cell]).decode("gb2312"))
            except UnicodeDecodeError:
                continue
    return found


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    parser.add_argument("source", type=Path)
    args = parser.parse_args()
    font = instancer.instantiateVariableFont(TTFont(args.source), {"wght": 400})
    # What the instancer leaves of the thin default: applications go by these names and weights.
    font["OS/2"].usWeightClass = 400
    for record in [r for r in font["name"].names if r.nameID in (16, 17, 21, 22, 25)]:
        font["name"].names.remove(record)
    for name, text in {1: "Noto Sans SC", 2: "Regular", 4: "Noto Sans SC", 6: "NotoSansSC-Regular"}.items():
        font["name"].setName(text, name, 3, 1, 0x409)
    wanted = gb2312() | check_strings.characters(ROOT)
    options = subset.Options()
    options.layout_features = ["locl"]
    options.hinting = False
    options.name_IDs = ["*"]
    options.notdef_outline = True
    subsetter = subset.Subsetter(options)
    subsetter.populate(unicodes=[ord(c) for c in wanted if ord(c) > 0x7F])
    subsetter.subset(font)
    # The same input gives the same bytes, and so the same name.
    font["head"].modified = font["head"].created
    font.recalcTimestamp = False
    out = io.BytesIO()
    font.save(out)
    data = out.getvalue()
    folder = ROOT / check_strings.FONTS
    folder.mkdir(parents=True, exist_ok=True)
    for old in folder.glob("NotoSansSC-*.ttf"):
        old.unlink()
    path = folder / f"NotoSansSC-{hashlib.sha256(data).hexdigest()[:12]}.ttf"
    path.write_bytes(data)
    print(f"{path.relative_to(ROOT)}: {len(font.getBestCmap())} characters, {len(data)} bytes")
    return 0


if __name__ == "__main__":
    sys.exit(main())
