#!/usr/bin/env python3
"""Check that the specification of language 0.4 is complete and agrees with its corpus.

Reads spec/spec.md, spec/std/, spec/corpus/ and spec/projects/ and reports
- a std or corpus file the grammar of section 3 does not accept, and a case that expects a `syntax.*` error at a line
  where the grammar accepts the text,
- a kernel form without a corpus case,
- a std fact without a section in the text or without a case that states it,
- an expected code that section 17 lacks or lists with another severity, a code of section 17 marked "check" without a
  case, a code named in the text but not in section 17,
- a section number cited in std that does not exist, and a reference output without its case.

Exit status 1 on any problem. It checks form, not meaning: no compiler of 0.4 takes part.
"""

import re
import sys
from pathlib import Path

from spec_grammar import SyntaxProblem, cases, parse

ROOT = Path(__file__).resolve().parent.parent / "spec"

# The tuples of the recogniser that stand for a kernel form, by the name the grammar gives them.
FORMS = """use module derived struct enum type interface connection meaning exclusive pairs dim unit prefixes kind fn
extern port portall net let connect chain assert out when with default override replace disconnect transform moved gen if
for rel relin match ifx lam sketch withx of fact where prefer because range bound tol tol2 inst rec wild istest""".split()
HEADER = ["lang", "params", "extends", "for", "facets", "through", "title", "is", "from"]
MARKERS = ["ambient", "resolved", "key", ".."]

# Codes of section 17 that no text case can show: they need a project file.
NEEDS_PROJECT_FILE = {
    "style.non_ascii",
    "import.unreadable",
    "import.incomplete",
    "project.unknown_context",
    "footprint.unknown_package",
}
# The iteration limit of the sketch solver, which no known sketch reaches: crates/geom/zap-geom/tests/solve_diagnose.rs lowers it.
NEEDS_LOW_LIMIT = {"solve.no_convergence"}

EXPECTATION = re.compile(r"//~(\^*) *(error|warning|info|hint) ([a-z0-9_]+\.[a-z0-9_]+)")


def forms_in(tree, found):
    """Collects the tags of every tuple below `tree`."""
    if isinstance(tree, dict):
        found.update(f"header {k}" for k in tree)
        tree = list(tree.values())
    if isinstance(tree, tuple) and tree and isinstance(tree[0], str):
        found.add(tree[0])
    if isinstance(tree, (tuple, list)):
        for part in tree:
            forms_in(part, found)


def markers_in(text):
    found = {m for m in ("ambient", "resolved", "key") if re.search(rf"\b{m} (\.\.)?\w+:", text)}
    return found | ({".."} if re.search(r"[(,] *(key )?\.\.\w+:", text) else set())


def code_table(spec):
    """`{code: (severity, by)}` from the table of section 17."""
    table = {}
    section = spec.split("\n## 17. ", 1)[1].split("\n## 18. ", 1)[0]
    for line in section.splitlines():
        cells = [c.strip() for c in line.split("|")]
        if len(cells) == 6 and cells[1].startswith("`"):
            for code in re.findall(r"`([a-z0-9_.]+)`", cells[1]):
                table[code] = (cells[2], cells[3])
    return table


def main():
    problems = []
    spec = (ROOT / "spec.md").read_text()
    std = {p: p.read_text() for p in sorted((ROOT / "std").rglob("*.zap"))}
    paths = [*(ROOT / "corpus").rglob("*.zap"), *(ROOT / "projects").rglob("*.zap")]
    corpus = {p: p.read_text() for p in sorted(paths)}
    forms, names, expected, own_codes = set(), set(), {}, set()

    for path, text in std.items():
        try:
            forms_in(parse(text), forms)
        except SyntaxProblem as e:
            problems.append(f"{path.name}: {e}")

    for path, text in corpus.items():
        for case, files in cases(text):
            names.add(f"{path.stem}.{case}")
            for name, source, first in files:
                where = f"{path.name}:{case}:{name}"
                syntax = set()
                unclosed = False  # its span is the opening bracket, the grammar fails at the end
                for i, line in enumerate(source.splitlines(), 1):
                    if m := EXPECTATION.search(line):
                        expected.setdefault(m[3], []).append((m[2], f"{path.name}:{first + i}"))
                        unclosed |= m[3] == "syntax.unclosed_delimiter"
                        if m[3].startswith("syntax."):
                            syntax.add(i - len(m[1]))
                if not name.endswith(".zap"):  # a `zap.toml`
                    continue
                own_codes.update(re.findall(r'finding\(\w+, "([a-z0-9_.]+)"', source))
                try:
                    forms_in(parse(source), forms)
                    if syntax:
                        problems.append(f"{where}: expects a syntax error, but the grammar accepts it")
                except SyntaxProblem as e:
                    at = int(re.match(r"line (\d+)", str(e))[1])
                    if not syntax:
                        problems.append(f"{where}: {e} (file line {first + at})")
                    elif not unclosed and at not in syntax and at - 1 not in syntax:
                        problems.append(f"{where}: the grammar fails at line {at}, not where the case expects it")

    everything = "\n".join(corpus.values())
    problems += [f"kernel form without a case: {f}" for f in FORMS if f not in forms]
    problems += [f"module header part without a case: {h}" for h in HEADER if f"header {h}" not in forms]
    used = markers_in(everything + "\n".join(std.values()))
    problems += [f"parameter marker without a case: {m}" for m in MARKERS if m not in used]

    facts = 0
    for path, text in std.items():
        types = set(re.findall(r"fact\(\w+\) struct (\w+)", text))
        for name, result in re.findall(r"^fn (\w+)\((?:[^()]|\([^()]*\)|\n)*\) -> (\w+)", text, re.M):
            if result not in types:
                continue
            facts += 1
            if not re.search(rf"\b{name}\(", everything):
                problems.append(f"std fact without a case: std::{path.stem}::{name}")
            if not re.search(rf"`{name}[`(]", spec):
                problems.append(f"std fact without a section: std::{path.stem}::{name}")
        for number in re.findall(r"\bsection (\d+(?:\.\d+)?)", text):
            if not re.search(rf"^##+ {re.escape(number)}\.? ", spec, re.M):
                problems.append(f"{path.name} cites section {number}, which does not exist")

    table = code_table(spec)
    for code, places in sorted(expected.items()):
        if code in own_codes:
            continue
        for severity, place in places:
            if code not in table:
                problems.append(f"{place}: `{code}` is not in section 17")
            elif severity not in table[code][0].split(", "):
                problems.append(f"{place}: `{code}` is {table[code][0]} in section 17, {severity} here")
    for code, (_, by) in table.items():
        if by == "check" and code not in expected and code not in NEEDS_PROJECT_FILE | NEEDS_LOW_LIMIT:
            problems.append(f"code without a case: {code}")
        if by == "build" and code in expected:
            problems.append(f"`{code}` is marked build but expected by a case")
    for code in sorted(set(re.findall(r"\[`([a-z0-9_]+\.[a-z0-9_]+)`\]", spec)) - set(table) - {"area.reason"}):
        problems.append(f"`{code}` is named in the text but not in section 17")

    refs = sorted((ROOT / "corpus").rglob("*.ref"))
    for ref in refs:
        if ".".join(ref.name.split(".")[:2]) not in names:
            problems.append(f"{ref.name}: no such case")

    print("\n".join(problems))
    print(
        f"{len(names)} cases, {len(refs)} references, {facts} std facts, {len(FORMS)} kernel forms, "
        f"{len(table)} codes: {len(problems)} problems"
    )
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
