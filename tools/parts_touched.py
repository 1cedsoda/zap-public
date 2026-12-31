#!/usr/bin/env python3
"""Whether a branch touches the parts side: python3 tools/parts_touched.py [BASE]

Prints the first reason and exits 0 if it does, exits 1 if not. BASE is what the branch is compared with, by default the
merge base with origin/main; files that are not committed count too. The parts side is `parts/`, `crates/parts/`, every crate
of ours that a crate there depends on (by the layer table), and what all crates share.
"""

import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import check_layers  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
SHARED = ("parts/", "crates/parts/", "Cargo.toml", "Cargo.lock", "rust-toolchain.toml", "tools/gates.sh")


def needed(layers):
    """The crates outside of the parts side that it is built from."""
    found = set()
    queue = [name for name in layers if name.startswith("zs-")]
    while queue:
        for dep in layers[queue.pop()]:
            if dep not in found and dep in layers:
                found.add(dep)
                queue.append(dep)
    return {name for name in found if not name.startswith("zs-")}


def reason(files, crates):
    """The first of `files` that belongs to the parts side."""
    for file in files:
        parts = Path(file).parts
        if file.startswith(SHARED) or (len(parts) > 2 and parts[0] == "crates" and parts[2] in crates):
            return file
        # The standard library is compiled into zap-lang.
        if file.startswith("spec/std/") and "zap-lang" in crates:
            return file
    return None


def git(*args):
    return subprocess.run(["git", *args], cwd=ROOT, check=True, capture_output=True, text=True).stdout.split("\n")


def main(argv):
    base = argv[0] if argv else git("merge-base", "HEAD", "origin/main")[0]
    files = git("diff", "--name-only", base) + git("ls-files", "--others", "--exclude-standard")
    found = reason([f for f in files if f], needed(check_layers.LAYERS))
    if found:
        print(found)
    return 0 if found else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
