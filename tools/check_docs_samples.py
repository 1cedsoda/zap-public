#!/usr/bin/env python3
"""Check that the code samples of the documentation are written in the language of the specification.

Every fenced block tagged `zap` in docs/, spec/, README.md and AGENTS.md must be accepted by the grammar of
the specification. A block that shows something else (a rejected alternative, another program's syntax) carries another
tag or none.

    python3 tools/check_docs_samples.py [file ..]

Exit status 1 on any problem. It checks syntax only: names and types of a sample are not resolved.
"""

import re
import sys
import textwrap
from pathlib import Path

from spec_grammar import SyntaxProblem, parse

ROOT = Path(__file__).resolve().parent.parent

FENCE = re.compile(r"^\s*(`{3,})\s*([\w-]*)")


def samples(text):
    """`[(line of the fence, source)]` of the `zap` blocks of a Typst or Markdown text."""
    found, fence, tag, start, body = [], None, "", 0, []
    for number, line in enumerate(text.splitlines(), 1):
        if fence is None:
            if m := FENCE.match(line):
                # A block that ends on its own line (` ```zap x``` `) opens nothing.
                if m[1] not in line[m.end() :]:
                    fence, tag, start, body = m[1], m[2], number, []
        elif line.strip().startswith(fence):
            if tag == "zap":
                found.append((start, textwrap.dedent("\n".join(body))))
            fence = None
        else:
            body.append(line)
    if fence is not None:
        raise ValueError(f"line {start}: the block is never closed")
    return found


def problems(name, text):
    """The problems of one document, and the number of its samples."""
    try:
        found = samples(text)
    except ValueError as e:
        return [f"{name}: {e}"], 0
    out = []
    for start, source in found:
        try:
            parse(source)
        except SyntaxProblem as e:
            at, message = re.match(r"line (\d+): (.*)", str(e), re.S).groups()
            out.append(f"{name}:{start + int(at)}: {message}")
    return out, len(found)


def documents():
    yield from sorted((ROOT / "docs").glob("*.typ"))
    for directory in ("docs", "spec"):
        yield from sorted((ROOT / directory).glob("*.md"))
    yield from (ROOT / "spec/boards/README.md", ROOT / "README.md", ROOT / "AGENTS.md")


def main():
    paths = [Path(a).resolve() for a in sys.argv[1:]] or list(documents())
    found, count = [], 0
    for path in paths:
        name = path.relative_to(ROOT) if path.is_relative_to(ROOT) else path
        more, number = problems(name, path.read_text())
        found += more
        count += number
    print("\n".join([*found, f"{count} samples: {len(found)} problems"]))
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main())
