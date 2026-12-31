"""What the checks of `zap datasheet check` catch of the errors an agent makes when it reads a datasheet.

The drafts in `research/datasheets/corpus` (not public: `tools/data.py pull`) have values that were compared with the documents. This script puts one error at
a time into a copy, checks it, and counts what the checks say beyond what they say of the draft without it. No model runs.

    uv run tools/datasheet_corpus.py --zap target/debug/zap [--out research/datasheets/rates.md] [--list]

The PDFs are fetched from their makers into Zap's cache; one whose checksum is no longer that of the draft is left out and
named. `ZAP_PACKAGES` moves the cache. KiCad's symbols are compared where `zap library fetch` was run, and the table says so.
"""

import argparse
import json
import re
import shutil
import subprocess
import tempfile
from collections import Counter, defaultdict
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass
from pathlib import Path

CORPUS = Path(__file__).parent.parent / "research/datasheets/corpus"

# The checks were written, or changed, with these at hand. The others were drafted afterwards and run without a change to the
# checks: whoever changes the checks because of them moves them here and drafts others.
AT_HAND = [
    *["Ap2112", "Tps563201", "Tmp1075", "W25q16jv", "Usblc62", "Zhcs1000", "Bzx84c3v3", "Esda6v1l"],
    *["Tlv75533", "Mcp1700", "Ap63203", "N2n7002l"],
]

NUMBER = r"-?\d+(?:\.\d+)?"
QUANTITY = re.compile(rf"({NUMBER})(m|µ|n|k|M)?(V|A|W|Hz|Ω|F)\b")

# Errors that only somebody who saw the document can make: (component, what is there, what the agent writes).
# In the first list the words still are those of the right line, in the second they are those of the line that was read.
VARIANT_WORDS_KEPT = [
    ("Ap2112", "nominal: 250mV, max: 400mV", "nominal: 500mV, max: 700mV"),
    ("Tps563201", "nominal: 120µA, max: 200µA", "nominal: 350µA, max: 500µA"),
    ("Tmp1075", 'require(pwr.vcc, voltage: <= 6.5V', 'require(pwr.vcc, voltage: <= 4V'),
    ("Tmp1075", 'require(pwr.vcc, voltage: 1.7V .. 5.5V', 'require(pwr.vcc, voltage: 1.62V .. 3.6V'),
    ("Bzx84c3v3", "min: 3.1V, nominal: 3.3V, max: 3.5V", "min: 3.4V, nominal: 3.6V, max: 3.8V"),
    ("Esda6v1l", "6.1V .. 7.2V", "5.3V .. 5.9V"),
    ("Ap63203", "min: 3.27V, nominal: 3.30V, max: 3.33V", "min: 4.95V, nominal: 5.00V, max: 5.05V"),
    ("Ap63203", "nominal: 1100kHz", "nominal: 500kHz"),
    ("Ap63203", "nominal: 22µA", "nominal: 258µA"),
]
VARIANT_READ = [
    ("Ap2112", 'nominal: 250mV, max: 400mV } because "ds page 8: IOUT = 600mA"',
     'nominal: 500mV, max: 700mV } because "ds page 5: IOUT = 600mA"'),
    ("Tps563201", 'nominal: 120µA, max: 200µA } because "ds page 6: TPS563201 120"',
     'nominal: 350µA, max: 500µA } because "ds page 6: TPS563208 350"'),
    ("Tmp1075", '<= 6.5V, level: abs_max, because: "ds page 5: TMP1075 6.5"',
     '<= 4V, level: abs_max, because: "ds page 5: TMP1075N 4"'),
    ("Tmp1075", '1.7V .. 5.5V, because: "ds page 5: TMP1075 1.7"',
     '1.62V .. 3.6V, because: "ds page 5: TMP1075N 1.62"'),
    ("Bzx84c3v3", 'min: 3.1V, nominal: 3.3V, max: 3.5V } because "ds page 3: BZX84C3V3LT1G"',
     'min: 3.4V, nominal: 3.6V, max: 3.8V } because "ds page 3: BZX84C3V6LT1G"'),
    ("Esda6v1l", '6.1V .. 7.2V because "ds page 3: ESDA6V1L"', '5.3V .. 5.9V because "ds page 3: ESDA5V3L"'),
    ("Ap63203", '3.27V, nominal: 3.30V, max: 3.33V } because "ds page 5: CCM, AP63203"',
     '4.95V, nominal: 5.00V, max: 5.05V } because "ds page 5: CCM, AP63205"'),
    ("Ap63203", '1100kHz } because "ds page 5: AP63203/AP63205 — 1100"',
     '500kHz } because "ds page 5: AP63200/AP63201 — 500"'),
    ("Ap63203", '22µA } because "ds page 5: — 22"', '258µA } because "ds page 5: — 258"'),
]
# A line of the right part, read with its own words, that is about another condition.
CONDITION_READ = [
    ("Ap2112", 'nominal: 250mV, max: 400mV } because "ds page 8: IOUT = 600mA"',
     'nominal: 125mV, max: 200mV } because "ds page 8: IOUT = 300mA"'),
    ("Zhcs1000", 'nominal: 425mV, max: 500mV } because "ds page 2: 425 500 IF = 1A"',
     'nominal: 390mV, max: 450mV } because "ds page 2: 390 450 IF = 750mA"'),
    ("W25q16jv", 'nominal: 20mA, max: 25mA } because "ds page 60: Current Page Program"',
     'nominal: 10µA, max: 50µA } because "ds page 60: Standby Current"'),
    ("Tmp1075", 'max: 85µA } because "ds page 7: active conversion"',
     'nominal: 5.5µA, max: 9µA } because "ds page 7: R1 = 0, R0 = 1"'),
    ("Tlv75533", 'min: 14µA, nominal: 25µA, max: 31µA } because "ds page 5: TJ = 25°C, IOUT = 0mA"',
     'min: 0A, nominal: 0.1µA, max: 1µA } because "ds page 5: Shutdown current"'),
    ("Mcp1700", 'nominal: 178mV, max: 350mV } because "ds page 3: IL = 250 mA, (Note 1, Note 5)"',
     'nominal: 150mV, max: 350mV } because "ds page 3: IL = 200 mA, (Note 1, Note 5)"'),
    ("Tps54331", 'nominal: 110µA, max: 190µA } because "ds page 5: Operating – non-switching supply current"',
     'nominal: 1µA, max: 4µA } because "ds page 5: Shutdown supply current"'),
    ("D1n4148w", 'max: 855mV } because "ds page 2: 0.855 IF = 10mA"',
     'max: 715mV } because "ds page 2: 0.715 IF = 1.0mA"'),
]


@dataclass(frozen=True)
class Seed:
    kind: str
    component: str
    text: str
    what: str


def body(text: str) -> int:
    """Where the statements begin, behind `provenance`."""
    return text.index("\n  )\n", text.index("provenance("))


def replaced(text: str, at: tuple[int, int], new: str) -> str:
    return text[: at[0]] + new + text[at[1] :]


def seeds(name: str, text: str) -> list[Seed]:
    out: list[Seed] = []

    def add(kind: str, new: str, what: str) -> None:
        if new != text:
            out.append(Seed(kind, name, new, what))

    # Two pins next to each other in the table.
    pads = re.search(r"pads: \{Pin: PadId\} = \{(.*?)\}", text)
    assert pads, name
    entries = re.findall(r"([\w.]+): (\[[^\]]*\]|\d+)", pads[1])
    for i, (a, b) in enumerate(zip(entries, entries[1:])):
        swapped = [*entries]
        swapped[i], swapped[i + 1] = (a[0], b[1]), (b[0], a[1])
        new = ", ".join(f"{pin}: {pad}" for pin, pad in swapped)
        add("two pins swapped", replaced(text, pads.span(1), new), f"{a[0]} and {b[0]}")

    package = re.search(r"= (Sot23|Soic)\((\d)\)", text)
    # Not every kind of package has a number of pads to choose.
    if package:
        other = {"3": "5", "5": "6", "6": "5", "8": "14"}[package[2]]
        add("package with other pads", replaced(text, package.span(2), other), f"{package[1]}({other})")

    start = body(text)
    for line in re.finditer(r".*\n", text[start:]):
        at, said = start + line.start(), line[0]
        if "ds page" not in said and not said.lstrip().startswith("port"):
            continue
        value = said.split("because")[0]
        for number in QUANTITY.finditer(value):
            span = (at + number.start(), at + number.end())
            digits, prefix, unit = number[1], number[2] or "", number[3]
            if float(digits) == 0:
                continue
            other = {"": "m", "m": "" if unit in "VW" else "µ", "µ": "m", "n": "µ", "k": "M", "M": "k"}[prefix]
            add("unit off by a thousand", replaced(text, span, f"{digits}{other}{unit}"), f"{number[0]} in {said.strip()[:40]}")
            slipped = f"{float(digits) * 1.1:.4g}" if len(digits.strip("-").replace(".", "")) < 2 else swap_digits(digits)
            add("digits mixed up", replaced(text, span, f"{slipped}{prefix}{unit}"), f"{number[0]} to {slipped}")
            if digits.startswith("-"):
                add("minus lost", replaced(text, span, number[0][1:]), number[0])
        whole = (at, at + len(said))
        limits = re.search(r"nominal: ([^,} ]+), max: ([^,} ]+)", said)
        if limits:
            add("typical taken as maximum", replaced(text, whole, said.replace(limits[0], f"max: {limits[1]}")), said.strip()[:40])
        only = re.search(r"Range \{ nominal: ([^,} ]+) \}", said)
        if only:
            add("typical taken as maximum", replaced(text, whole, said.replace(only[0], f"<= {only[1]}")), said.strip()[:40])
        page = re.search(r"ds page (\d+)", said)
        if page and len(re.findall("ds page", said)) == 1:
            for step in (-1, 1):
                other = int(page[1]) + step
                if other > 0:
                    add("page that does not say it", replaced(text, whole, said.replace(page[0], f"ds page {other}")), f"{page[1]} to {other}")

    requires = re.findall(r'  require\(([\w.]+), voltage: (.*?)(, level: abs_max)?, because: "(.*?)"\)\n', text)
    for pin, value, absolute, words in requires:
        statement = f'  require({pin}, voltage: {value}{absolute}, because: "{words}")\n'
        if absolute:
            add("a limit left out", text.replace(statement, "", 1), f"{pin} abs_max")
            for p, v, a, w in requires:
                if p == pin and not a:
                    old = f'  require({p}, voltage: {v}, because: "{w}")\n'
                    add("absolute maximum taken as operating", text.replace(old, statement.replace(absolute, ""), 1), pin)
        others = [e[0] for e in entries if e[0] != pin and not any(r[0] == e[0] for r in requires)]
        if others:
            add("limit on another pin", text.replace(statement, statement.replace(f"({pin},", f"({others[0]},"), 1), f"{pin} to {others[0]}")

    for kind, known in [
        ("value of another variant, words of the right line", VARIANT_WORDS_KEPT),
        ("value of another variant, with its words", VARIANT_READ),
        ("value of another condition, with its words", CONDITION_READ),
    ]:
        for component, old, new in known:
            if component == name:
                assert old in text, (component, old)
                add(kind, text.replace(old, new, 1), new[:50])
    return out


def swap_digits(digits: str) -> str:
    """Two different neighbours changed places, as `6.5` and `5.6`; the last digit is another where all are equal."""
    plain = [i for i, c in enumerate(digits) if c.isdigit()]
    for a, b in reversed(list(zip(plain, plain[1:]))):
        if digits[a] != digits[b] and not (a == plain[0] and digits[b] == "0"):
            chars = list(digits)
            chars[a], chars[b] = chars[b], chars[a]
            if float("".join(chars)) != float(digits):
                return "".join(chars)
    return digits[:-1] + str((int(digits[-1]) + 1) % 10)


class Zap:
    def __init__(self, program: Path, scratch: Path):
        self.program, self.scratch = program, scratch

    def run(self, *args: str, cwd: Path) -> subprocess.CompletedProcess[str]:
        return subprocess.run([str(self.program), *args], cwd=cwd, capture_output=True, text=True)

    def check(self, index: int, file: str, component: str, text: str) -> dict:
        """The findings of `component` in a project that has nothing else."""
        project = self.scratch / str(index)
        (project / "src").mkdir(parents=True)
        shutil.copy(CORPUS / "zap.toml", project)
        shutil.copy(CORPUS / "src/main.zap", project / "src")
        (project / "src" / file).write_text(text)
        done = self.run("datasheet", "check", component, "--json", cwd=project)
        shutil.rmtree(project)
        if not done.stdout.startswith("{"):
            raise SystemExit(f"{component}: {done.stderr}")
        return json.loads(done.stdout) | {"stderr": done.stderr}


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--zap", type=Path, default=Path("target/debug/zap"))
    parser.add_argument("--out", type=Path)
    parser.add_argument("--list", action="store_true", help="name every error that no check contradicts")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(dir=Path("tmp") if Path("tmp").is_dir() else None) as scratch:
        zap = Zap(args.zap.resolve(), Path(scratch).resolve())
        drafts, left_out = {}, []
        for path in sorted((CORPUS / "src").glob("*.zap")):
            text = path.read_text()
            named = re.search(r"\ncomponent (\w+)\(", text)
            if not named:
                continue
            url, wanted = re.search(r'url: "(.*?)"', text), re.search(r'hash: "(.*?)"', text)
            assert url and wanted, path
            if zap.run("datasheet", "text", wanted[1], "--page", "1", cwd=CORPUS).returncode:
                added = zap.run("datasheet", "add", url[1], cwd=CORPUS).stdout.split("\n")[0]
                if added != wanted[1]:
                    left_out.append(f"{named[1]}: {url[1]} has another file now ({added or 'nothing'})")
                    continue
            drafts[named[1]] = (path.name, text)
        jobs = [(name, None) for name in drafts]
        jobs += [(name, seed) for name, (_, text) in drafts.items() for seed in seeds(name, text)]
        with ThreadPoolExecutor(6) as pool:
            def one(job):
                index, (name, seed) = job
                return zap.check(index, drafts[name][0], name, seed.text if seed else drafts[name][1])
            answers = list(pool.map(one, enumerate(jobs)))

    clean = {name: a for (name, seed), a in zip(jobs, answers) if seed is None}
    lines = ["| Draft without an error | Facts | Contradicted | To look at |", "| --- | --- | --- | --- |"]
    for name in sorted(clean, key=lambda n: (n not in AT_HAND, n)):
        levels = Counter(f["level"] for f in clean[name]["findings"])
        lines.append(f"| {name}{'' if name in AT_HAND else ' (held out)'} | {len(clean[name]['facts'])} | {levels['error']} | {levels['look']} |")

    counts: dict[str, dict[str, Counter]] = defaultdict(lambda: {"hand": Counter(), "held": Counter()})
    missed = []
    for (name, seed), answer in zip(jobs, answers):
        if seed is None:
            continue
        # `unconfirmed` is what holds a design back where no check does.
        assert answer["unconfirmed"] == len(answer["facts"]), name
        known = {(f["level"], f["message"]) for f in clean[name]["findings"]}
        new = {f["level"] for f in answer["findings"] if (f["level"], f["message"]) not in known}
        verdict = "error" if "error" in new else "look" if new else "none"
        counts[seed.kind]["hand" if name in AT_HAND else "held"][verdict] += 1
        if verdict != "error":
            missed.append(f"{verdict}: {seed.kind}: {name}: {seed.what}")
    lines += ["", "| Error | At hand: contradicted | to look at | nothing said | Held out: contradicted | to look at | nothing said |",
              "| --- | --- | --- | --- | --- | --- | --- |"]
    total = {"hand": Counter(), "held": Counter()}
    for kind, of in counts.items():
        cells = []
        for group in ("hand", "held"):
            total[group].update(of[group])
            n = sum(of[group].values())
            cells += [f"{of[group]['error']} of {n}" if n else "–", str(of[group]["look"]) if n else "–", str(of[group]["none"]) if n else "–"]
        lines.append(f"| {kind} | {' | '.join(cells)} |")
    cells = [c for g in ("hand", "held") for c in (f"{total[g]['error']} of {sum(total[g].values())}", str(total[g]["look"]), str(total[g]["none"]))]
    lines.append(f"| all | {' | '.join(cells)} |")
    symbols = not any("KiCad's libraries are not here" in a["stderr"] for a in answers)
    lines += ["", f"KiCad's symbols were {'compared where the library has the part' if symbols else 'not here'}."]
    lines += [f"Left out: {why}." for why in left_out]
    table = "\n".join(lines) + "\n"
    print(table)
    if args.out:
        args.out.write_text(table)
    if args.list:
        print("\n".join(missed))


if __name__ == "__main__":
    main()
