#!/usr/bin/env python3
"""Take the boards of examples/boards/ the whole way a user goes, and hold what is found against what is known.

    python3 tools/twelve_boards.py [--zap target/debug/zap] [--out tmp/gates/boards] [-j 4] [--known] [board ..]

Every step runs on a copy, without the network: `zap lock` and `zap solve` have to leave `zap.lock` as it is committed, then
come `zap check`, `zap ready`, `zap drc` and the export for JLCPCB with assembly, and the tools that read the files without knowing how
`zap` wrote them: `tools/copper_check.py`, `tools/fab_check.py` and, where it is there, `tools/bom_check.py`.

`examples/boards/known.txt` lists the findings that are open, one per line as `board step code count`. One that is not listed fails, and so does one that is listed and gone: whoever repairs it takes
the line out. `--known` writes the file anew. The time of each step goes to `times.md` in the output folder; it depends on
the machine and is judged by nobody.
"""

import argparse
import collections
import concurrent.futures
import json
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
BOARDS = REPO / "examples" / "boards"
KNOWN = BOARDS / "known.txt"
STEPS = ("lock", "solve", "check", "ready", "drc", "export", "copper", "fab", "bom")


def boards():
    """The projects with a board: a parts package has no contexts."""
    return sorted(p.parent.parent.name for p in BOARDS.glob("*/src/contexts.zap"))


def run(args, log, cwd):
    done = subprocess.run([str(a) for a in args], cwd=cwd, capture_output=True, text=True)
    log.write_text(done.stdout + done.stderr)
    return done


def told(done):
    """The codes of the diagnostics `zap --message-format json` wrote; infos are not findings."""
    codes = collections.Counter()
    for line in done.stdout.splitlines():
        try:
            said = json.loads(line)
        except ValueError:
            continue
        if isinstance(said, dict) and said.get("severity") in ("error", "warning"):
            codes[said["code"]] += 1
    if done.returncode and not codes:
        codes["failed"] = 1
    return codes


def blocked(done):
    """What `zap ready` says keeps the board from being ordered. What it only wants looked at is no finding."""
    try:
        report = json.loads(done.stdout)
    except ValueError:
        return collections.Counter({"failed": 1})
    codes = collections.Counter(reason["finding"]["code"] for reason in report["blocks"])
    if not report["ready"] and not codes:
        codes["failed"] = 1
    return codes

def counted(done):
    """How many findings a tool counts in the last line that says so."""
    said = re.findall(r"(\d+) finding", done.stdout)
    count = int(said[-1]) if said else 0
    codes = collections.Counter({"finding": count} if count else {})
    if done.returncode and not codes:
        codes["failed"] = 1
    return codes


def files(folder):
    return {p.relative_to(folder): p.read_bytes() for p in folder.rglob("*") if p.is_file()}


def moved(before, after):
    names = {n for n in before.keys() | after.keys() if before.get(n) != after.get(n)}
    return collections.Counter({f"moved:{name}": 1 for name in names})


def way(name, zap, out):
    """All steps for one board: the findings and the seconds of each."""
    project = out / "src" / name
    logs = out / "logs" / name
    logs.mkdir(parents=True)
    made = out / "made" / name
    json_form = ["--message-format", "json"]
    found, times = {}, {}

    def step(what, args, read, cwd=REPO):
        start = time.monotonic()
        done = run(args, logs / f"{what}.log", cwd)
        times[what] = time.monotonic() - start
        found[what] = read(done)
        return done.returncode == 0

    def keeps(done):
        nonlocal lock
        now = files(project / "zap.lock")
        codes = moved(lock, now)
        lock = now
        if done.returncode:
            codes["failed"] = 1
        return codes

    lock = files(project / "zap.lock")
    step("lock", [zap, "lock"], keeps, project)
    step("solve", [zap, "solve"], keeps, project)
    step("check", [zap, "check", *json_form, project], told)
    step("ready", [zap, "ready", *json_form, project], blocked)
    step("drc", [zap, "drc", *json_form, project], told)
    export = [zap, "export", *json_form, project, "--fab", made, "--assembly", "jlcpcb", "--step", made / "board.step"]
    if not step("export", export, lambda done: collections.Counter({"failed": 1} if done.returncode else {})):
        return found, times
    fab = made / "fab" if (made / "fab").is_dir() else made
    step("copper", ["uv", "run", "-q", REPO / "tools" / "copper_check.py", fab], counted)
    step("fab", ["uv", "run", "-q", REPO / "tools" / "fab_check.py", fab], counted)
    bom = REPO / "tools" / "bom_check.py"
    if bom.is_file():
        lists = sorted({p.parent for p in made.rglob("*bom.csv")})
        step("bom", [sys.executable, bom, "--supply", project / "supply", *lists], counted)
    return found, times


def lines_of(found):
    return {
        (name, step, code): count
        for name, steps in found.items()
        for step, codes in steps.items()
        for code, count in codes.items()
        if count
    }


def read_known():
    known = {}
    for line in KNOWN.read_text().splitlines() if KNOWN.is_file() else []:
        if line and not line.startswith("#"):
            name, step, code, count = line.split()
            known[name, step, code] = int(count)
    return known


def table(times):
    head = "| Board | " + " | ".join(STEPS) + " | all |"
    rows = [head, "|---" * (len(STEPS) + 2) + "|"]
    for name, steps in sorted(times.items()):
        cells = [f"{steps[s]:.1f}" if s in steps else "" for s in STEPS]
        rows.append(f"| `{name}` | " + " | ".join(cells) + f" | {sum(steps.values()):.1f} |")
    return "\n".join(rows) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--zap", type=Path, default=REPO / "target" / "debug" / "zap")
    parser.add_argument("--out", type=Path, default=REPO / "tmp" / "gates" / "boards")
    parser.add_argument("-j", type=int, default=4, help="boards at a time")
    parser.add_argument("--known", action="store_true", help="write known.txt anew")
    parser.add_argument("boards", nargs="*")
    args = parser.parse_args()
    zap, out = args.zap.resolve(), args.out.resolve()
    names = args.boards or boards()
    if unknown := set(names) - set(boards()):
        parser.error(f"no board {', '.join(sorted(unknown))} (there are: {', '.join(boards())})")

    if out.is_dir():
        shutil.rmtree(out)
    shutil.copytree(BOARDS, out / "src", ignore=shutil.ignore_patterns("out", ".zap"))
    start = time.monotonic()
    with concurrent.futures.ThreadPoolExecutor(args.j) as pool:
        ways = dict(zip(names, pool.map(lambda name: way(name, zap, out), names)))
    now = lines_of({name: found for name, (found, _) in ways.items()})
    (out / "times.md").write_text(table({name: times for name, (_, times) in ways.items()}))
    print((out / "times.md").read_text())
    print(f"{len(names)} boards in {time.monotonic() - start:.0f} s, logs in {out / 'logs'}")

    if args.known:
        kept = {key: count for key, count in read_known().items() if key[0] not in names}
        text = "# Open findings of the boards: board, step, code, count.\n"
        text += "".join(f"{' '.join(key)} {count}\n" for key, count in sorted((kept | now).items()))
        KNOWN.write_text(text)
        print(f"wrote {KNOWN.relative_to(REPO)}")
        return 0
    known = {key: count for key, count in read_known().items() if key[0] in names}
    wrong = 0
    for key in sorted(now.keys() | known.keys()):
        is_now, was = now.get(key, 0), known.get(key, 0)
        if is_now != was:
            wrong += 1
            print(f"finding: {' '.join(key)}: {is_now}, known are {was}")
    print(f"{sum(now.values())} known findings" if not wrong else f"{wrong} differences")
    return 1 if wrong else 0


if __name__ == "__main__":
    sys.exit(main())
