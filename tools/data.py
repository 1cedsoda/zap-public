#!/usr/bin/env python3
"""The collected data of the parts side, which is not in this repository: python3 tools/data.py pull|push|status

Labels, recorded answers, quotes and work notes are partly other people's: they lie in a repository or folder of their own, at the
paths they have here, and are ignored here (`.gitignore`, `parts/data/.gitignore`). Say once where that is:

    git config zap.data <url or folder>

`pull` copies the files here, `push` brings changed ones back as a commit, `status` lists what differs. Without that data
everything builds and its tests pass; the stages `parts-loop` and `parts-eval` and the tests that name this file are left out. How to
make such data yourself is in `parts/README.md`, "Data".
"""

import filecmp
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CACHE = Path.home() / ".cache" / "zap-data"
# Where data lies. Under each, only what is ignored here counts.
PLACES = ("parts/data", "parts/reports", "research")


def git(*args, cwd=ROOT, check=True):
    return subprocess.run(["git", *args], cwd=cwd, check=check, capture_output=True, text=True).stdout


def store():
    """The folder with the data, brought up to date where it is a clone of ours."""
    where = git("config", "zap.data", check=False).strip()
    if not where:
        sys.exit("no data is configured: git config zap.data <url or folder> (see the head of tools/data.py)")
    folder = Path(where).expanduser()
    if folder.is_dir():
        return folder
    if (CACHE / ".git").is_dir():
        git("pull", "-q", "--ff-only", cwd=CACHE)
    else:
        git("clone", "-q", where, str(CACHE))
    return CACHE


def ignored(names):
    """Those of `names` that this repository ignores."""
    said = subprocess.run(["git", "check-ignore", "--stdin"], cwd=ROOT, input="\n".join(names), capture_output=True, text=True)
    return set(said.stdout.split("\n")) - {""}


def files(folder):
    found = (p for place in PLACES for p in (folder / place).rglob("*") if p.is_file())
    return ignored(sorted(str(p.relative_to(folder)) for p in found))


def differing(a, b, names):
    return sorted(n for n in names if not (b / n).is_file() or not filecmp.cmp(a / n, b / n, shallow=False))


def copy(a, b, names):
    for name in names:
        (b / name).parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(a / name, b / name)
        print(name)


def main(argv):
    if argv not in (["pull"], ["push"], ["status"]):
        sys.exit(__doc__)
    there = store()
    if argv == ["pull"]:
        copy(there, ROOT, differing(there, ROOT, files(there)))
    elif argv == ["push"]:
        changed = differing(ROOT, there, files(ROOT))
        copy(ROOT, there, changed)
        if changed:
            git("add", "--", *changed, cwd=there)
            git("commit", "-qm", "Data from zap " + git("rev-parse", "--short", "HEAD").strip(), "--", *changed, cwd=there)
            git("push", "-q", cwd=there)
    else:
        here = files(ROOT)
        print("\n".join(f"changed here: {n}" for n in differing(ROOT, there, here)))
        print("\n".join(f"only there: {n}" for n in sorted(files(there) - here)))


if __name__ == "__main__":
    main(sys.argv[1:])
