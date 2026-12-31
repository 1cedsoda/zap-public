#!/usr/bin/env python3
"""Every text the editor shows goes through `t!` (docs/19-next.typ, "UI languages: English and Chinese").

Reads the view code (SOURCES) and the Fluent files of `zap-ui/i18n`, and reports
- string literals that read as text for people and are not the key of a `t!`,
- keys that `t!` names and a language lacks, keys no code names, languages with different keys or arguments,
- what the engine says to people (SPEAKING: quotes, drawings, routes, intents) and `zap_protocol::phrases` does not have, and
  phrases whose messages lack or differ,
- codes of diagnostics that lack their headline in a language: those of the crates, of std and of section 17 of the spec,
- characters of the Chinese file and of the std vocabulary that the browser's font (tools/cjk_font.py) lacks.

What reads as text: a literal with two words, with a capitalised word, or, where the enclosing call shows its
argument (SHOWN), any word at all. Not text: ids, key names, assets, patterns of a match, attributes, tests, and the
arguments of calls that never reach the screen (HIDDEN). A literal that is right all the same has a comment with
`Untranslated:` and the reason in the lines above it, up to the next blank line.

Exit status 1 on any finding. `--root DIR` checks another tree (the unit tests do).
"""

import argparse
import re
import struct
import sys
from pathlib import Path

import check_spec

SOURCES = ("crates/ui/zap-ui/src", "crates/app/zap-desktop/src", "crates/app/zap-web/src")
# Crates below the UI that name texts by their key, which the UI then shows.
NAMING = ("crates/session/zap-client/src",)
# The phrases of the engine that the UI translates, and who says them: the calls whose texts reach a panel, or None for
# every text of the file.
PHRASES = "crates/session/zap-protocol/src/phrases.rs"
SPEAKING = {
    "crates/engine/zap-solvers/src/quote.rs": None,
    "crates/engine/zap-solvers/src/quote/fees.rs": None,
    "crates/engine/zap-solvers/src/quote/providers.rs": None,
    "crates/engine/zap-solvers/src/quote/list.rs": {"push", "terms.push"},
    "crates/engine/zap-build/src/quote.rs": {"Err", "part"},
    "crates/engine/zap-build/src/testing/measure.rs": None,
    "crates/engine/zap-build/src/testing/circuit.rs": {"bench.notes.push", "notes.push", "Some"},
    "crates/engine/zap-build/src/testing.rs": {"run.notes.push", "causes.push"},
    "crates/io/zap-io/src/drawing/svg.rs": {"add", "left_out", "self.notes.add", "self.notes.left_out"},
    "crates/io/zap-io/src/drawing/svg/css.rs": {"add"},
    "crates/io/zap-io/src/drawing/svg/style.rs": {"add"},
    "crates/io/zap-io/src/drawing/dxf/entity.rs": {"add", "left_out"},
    "crates/io/zap-io/src/drawing/dxf.rs": {"add", "{"},
    "crates/io/zap-io/src/raster/halftone.rs": None,
    "crates/io/zap-io/src/raster/outline.rs": None,
    "crates/session/zap-session/src/editor/exchange.rs": {"push", "change", "self.change", "self.left_out.push"},
    "crates/session/zap-session/src/editor/core/assets.rs": {"intent.push_str"},
    "crates/io/zap-io/src/idx/read.rs": {"push", "extend", "insert", "self.left_out.insert"},
    "crates/io/zap-io/src/idf/read.rs": {"push", "self.notes.push"},
    "crates/io/zap-io/src/kicad/library.rs": {"new", "lose", "mismatches.push"},
    "crates/io/zap-io/src/kicad/footprint.rs": {"new"},
    "crates/io/zap-io/src/kicad/footprint/drawings.rs": {"loss"},
    "crates/io/zap-io/src/kicad/footprint/pads.rs": {"loss"},
    "crates/engine/zap-build/src/library/kicad.rs": {"missing.push", "files.missing.push"},
    "crates/session/zap-session/src/editor/parts/page.rs": {"map", "push", "vec!", "=", "Some"},
}
I18N = "crates/ui/zap-ui/i18n"
LANGUAGES = ("en", "zh")
FONTS = "crates/app/zap-web/fonts"
VOCABULARY = "spec/std/translations.zap"

# Calls whose string arguments are drawn or read out: one lower-case word is text there too.
SHOWN = {
    "child", "label", "title", "placeholder", "tooltip", "aria_label", "aria_description", "description", "hint",
    "detail", "message", "text", "Label::new", "MenuItem::new", "Tooltip::new", "EmptyState::new",
    "SelectOption::new", "Property::new", "PropertyGroup::new", "Column::new", "Toast::new", "Button::new",
    "IconButton::new", "StatusItem::new", "Dialog::new", "prompt", "set_placeholder", "set_label", "toast",
    "set_window_title", "say", "push_log", "name", "said",
}
# Of these the first argument is an id.
ID_FIRST = {"Button::new", "IconButton::new", "StatusItem::new", "Dialog::new", "SelectOption::new", "label"}
# Their literals are keys.
KEYS = {"t!", "Text::of", "Text::Named"}
# Calls whose string arguments never reach the screen.
HIDDEN = {
    "id", "key_context", "KeyBinding::new", "primary!", "concat!", "include_str!", "include_bytes!", "debug!",
    "log", "info!", "warn!", "error!", "trace!", "println!", "eprintln!", "print!", "env!", "option_env!", "cfg!",
    "get", "get_item", "set_item", "var", "var_os", "probe", "probe_line", "panic!", "unreachable!", "assert!",
    "strip_prefix", "strip_suffix", "starts_with", "ends_with", "split", "split_once", "rsplit_once", "join",
    "contains", "find", "trim_start_matches", "trim_end_matches", "Language::parse", "expect",
    "matches!", "ElementId::from", "ElementId::Name", "debug_struct", "debug_tuple", "field", "write_str", "write!",
    "set_probe", "sent",
}
# Wrappers that hand their argument on: the call around them decides.
THROUGH = {
    "", "format!", "vec!", "Some", "Ok", "Err", "SharedString::from", "SharedString::new", "SharedString::new_static",
    "String::from", "into", "from", "Box::new", "unwrap_or", "unwrap_or_else", "map_or", "map", "Rc::from",
}

TOKEN = re.compile(
    r'//[^\n]*|/\*.*?\*/|b?r(?P<h>#*)".*?"(?P=h)|b?"(?:\\.|[^"\\])*"|\'(?:\\.[^\']*|[^\'\\])\'|\'\w+'
    r"|[A-Za-z_][\w]*(?:(?:::<[^()<>]*>)?::[A-Za-z_]\w*)*!?|[()\[\]{}]|=>|\S",
    re.S,
)
KEY = re.compile(r"[a-z][a-z0-9-]*\Z")
FTL_ENTRY = re.compile(r"^([a-z][a-z0-9-]*) *=(.*(?:\n(?:[ \t]+.*|(?=\n[ \t])))*)", re.M)


def without_tests(source):
    cut = re.search(r"^#\[cfg\(test\)\]\s*\nmod \w+ \{", source, re.M)
    return source[: cut.start()] if cut else source


def words(literal):
    """The words of a literal: what is left without placeholders, escapes and code in backticks."""
    text = re.sub(r"\{\{|\}\}", " ", literal)
    text = re.sub(r"\{[^{}]*\}|\\u\{[^}]*\}|\\.", " ", text)
    return text


def reads_as_text(literal, shown):
    text = words(literal)
    if re.search(r"[^\W\d_]", text) is None:
        return False
    if re.search(r"[\u0370-\uffff]", re.sub(r"[…—–→←↑↓⇧⌘⌥⌃⏎⌫ⓘ×·Ωµμ▾▸±≤≥]", "", text)):
        return True
    if re.search(r"(?<![\w./:#-])[A-Za-z][a-z']+[,;:.!?]? +\W?[A-Za-z][a-z']*", text):
        return True
    if re.search(r"(?<![\w./:#-])[A-Z][a-z]+(?![\w:./])", text):
        return True
    # `{count} rows`, `{what}: removed`: a word of its own beside a placeholder.
    beside = re.sub(r"\{[^{}]*\}", "\0", literal)
    if "\0" in beside and "\\" not in literal and re.search(r"(?:^|[\s,(])[a-z]{3,}:?(?=[\s,)]|$)", beside):
        return True
    return shown and re.search(r"(?<![\w./:#-])[a-z]{2,}(?![\w:/-])", text) is not None


def literals(source):
    """`(line, literal, context, argument)` of every string literal. The context is the innermost call that is not a
    wrapper, `#` inside an attribute and `=>` for a pattern; the argument counts from 0 in that call."""
    source = without_tests(source)
    tokens = [m for m in TOKEN.finditer(source)]
    stack, previous, found, branch = [], "", [], False
    for index, m in enumerate(tokens):
        token = m.group(0)
        if token.startswith(("//", "/*")):
            continue
        if token in "([{" and len(token) == 1:
            if token == "[" and previous in ("#", "!") and source[: m.start()].rstrip().endswith(("#", "#!")):
                name = "#"
            elif token == "{":
                # The block of an `if` or `match` in an argument gives the argument.
                name = "" if branch else "{"
            else:
                name = previous if re.match(r"[A-Za-z_]", previous) else ""
            stack.append([name, 0])
            branch = False if token == "{" else branch
        elif token in ")]}" and len(token) == 1:
            if stack:
                stack.pop()
        elif token == "," and stack:
            stack[-1][1] += 1
        elif token in ("if", "match", "else"):
            branch = True
        elif token in (";", "=>"):
            branch = False
        elif re.match(r'b?r?#*"', token) and '"' in token:
            context, argument = next((c for c in reversed(stack) if c[0] not in THROUGH), ("", 0))
            if any(name == "#" for name, _ in stack):
                context = "#"
            after = next((t.group(0) for t in tokens[index + 1 :] if not t.group(0).startswith("//")), "")
            if after == "=>" or (after == "|" and context == "{"):
                context = "=>"
            first = token.find('"') + 1
            line = source.count("\n", 0, m.start()) + 1
            found.append((line, token[first : token.rfind('"')], context, argument))
        previous = token
    return found


def excused(lines, line):
    """Whether a comment above `line` (1-based), up to the next blank line, says why the text stays as it is."""
    for text in reversed(lines[: line]):
        if not text.strip():
            return False
        if re.search(r"//.*\bUntranslated:", text):
            return True
    return False


def ftl(path):
    """Key to the set of its arguments, and key to its text."""
    source = path.read_text(encoding="utf-8")
    entries, twice = {}, []
    for m in FTL_ENTRY.finditer(source):
        if m.group(1) in entries:
            twice.append(m.group(1))
        entries[m.group(1)] = m.group(2)
    return entries, twice


def arguments(text):
    return set(re.findall(r"\$([a-zA-Z][\w-]*)", text))


def unnamed(text):
    """A text with its placeholders without names; code in backticks fills one as well."""
    text = re.sub(r"\\\n\s*", "", text)
    return re.sub(r"\{[^{}]*\}", "{}", re.sub(r"`[^`]*`", "{}", text))


def phrases(root, texts):
    """The problems of the phrases, and the keys of their messages."""
    path = root / PHRASES
    if not path.exists():
        return [], set()
    table = re.findall(r'^    \(\s*"([a-z-]+)",\s+"([^"]*)",?\s*\),$', path.read_text(encoding="utf-8"), re.M)
    problems, known = [], {unnamed(phrase) for _, phrase in table}
    for key, phrase in table:
        for language, messages in texts.items():
            message = messages.get(f"said-{key}")
            if message is None:
                problems.append(f"{language}.ftl lacks `said-{key}`: {phrase}")
            elif arguments(message) != set(re.findall(r"\{([a-z]+)\}", phrase)):
                problems.append(f"{language}.ftl: `said-{key}` takes other arguments than its phrase")
            elif language == LANGUAGES[0] and re.sub(r"\{ \$([a-z]+) \}", r"{\1}", message).strip() != phrase:
                problems.append(f"{language}.ftl: `said-{key}` is not what the engine says: {phrase}")
    for name, calls in SPEAKING.items():
        if not (root / name).exists():
            continue
        source = (root / name).read_text(encoding="utf-8")
        lines = source.split("\n")
        for line, literal, context, _ in literals(source):
            if calls is not None and context.split("::")[-1] not in calls or context in ("#", "=>"):
                continue
            if not re.search(r"[a-z]{2,}.* .*[a-z]{2,}", words(literal)) or excused(lines, line):
                continue
            if unnamed(literal.replace('\\"', '"')) not in known:
                problems.append(f'{name}:{line}: "{literal}" is no phrase of {PHRASES}')
    return problems, {f"said-{key}" for key, _ in table}

def check(root):
    problems, used, prefixes, named = [], {}, set(), set()
    for folder in SOURCES + NAMING:
        for path in sorted((root / folder).rglob("*.rs")):
            if path.name in ("tests.rs", "i18n.rs"):
                continue
            source = path.read_text(encoding="utf-8")
            lines = source.split("\n")
            name = path.relative_to(root)
            for line, literal, context, argument in literals(source):
                if KEY.match(literal):
                    named.add(literal)
                if folder in NAMING:
                    continue
                if context in KEYS:
                    # The arguments of `t!` after the key are values and may be literals.
                    if argument == 0 or context != "t!":
                        used.setdefault(literal, f"{name}:{line}")
                    continue
                if context.endswith("lookup"):
                    prefixes.add(literal.split("{", 1)[0])
                    continue
                if context in HIDDEN or context in ("#", "=>"):
                    continue
                shown = context in SHOWN and not (context in ID_FIRST and argument == 0 and KEY.match(literal))
                if not reads_as_text(literal, shown) or excused(lines, line):
                    continue
                cut = literal if len(literal) < 60 else literal[:57] + "…"
                problems.append(f'{name}:{line}: "{cut}" is not in t! (in {context or "no call"})')
    texts = {}
    for language in LANGUAGES:
        path = root / I18N / f"{language}.ftl"
        if not path.exists():
            problems.append(f"{I18N}/{language}.ftl is missing")
            continue
        texts[language], twice = ftl(path)
        problems += [f"{language}.ftl: `{key}` is there twice" for key in twice]
    wrong, said = phrases(root, texts)
    problems += wrong
    named |= said
    for key, place in sorted(used.items()):
        problems += [f"{place}: `{key}` is not in {lang}.ftl" for lang in texts if key not in texts[lang]]
    if len(texts) == len(LANGUAGES):
        english = texts[LANGUAGES[0]]
        for language in LANGUAGES[1:]:
            other = texts[language]
            problems += [f"{language}.ftl lacks `{key}`" for key in english if key not in other and key not in used]
            problems += [f"{language}.ftl has `{key}`, en.ftl does not" for key in other if key not in english]
            for key in sorted(english.keys() & other.keys()):
                if arguments(english[key]) != arguments(other[key]):
                    problems.append(f"`{key}` takes other arguments in {language}.ftl than in en.ftl")
        for key in english:
            if key not in used and key not in named and not any(p and key.startswith(p) for p in prefixes):
                problems.append(f"en.ftl: no code names `{key}`")
    return problems


CODE = r'"([a-z0-9_]+\.[a-z0-9_.]+)"'
# The codes of refusals are plain strings: known by their first word. What ends so is a file.
PLAIN = r'"((?:session|server|datasheet|release|typst)\.(?!(?:json|toml)")[a-z0-9_]+)"'


def codes(root):
    """`{code: where}` of every diagnostic: `Code("..")` and the tables of codes in the crates, the findings of std, and
    section 17 of the spec."""
    out = {}
    for path in sorted((root / "crates").glob("*/*/src/**/*.rs")):
        if path.name == "tests.rs" or "tests" in path.parts:
            continue
        source = without_tests(path.read_text(encoding="utf-8"))
        found = re.findall(rf"\bCode\({CODE}\)", source) + re.findall(PLAIN, source)
        if path.name == "codes.rs":
            found += re.findall(rf"^\s*[A-Z][A-Z0-9_]* = {CODE},", source, re.M)
        for code in found:
            out.setdefault(code, path.relative_to(root))
    for path in sorted((root / "spec/std").rglob("*.zap")):
        for code in re.findall(rf"\bfinding\(\s*\w+,\s*{CODE}", path.read_text(encoding="utf-8")):
            out.setdefault(code, path.relative_to(root))
    spec = root / "spec/spec.md"
    if spec.exists():
        for code in check_spec.code_table(spec.read_text(encoding="utf-8")):
            out.setdefault(code, "section 17 of the spec")
    return out


def check_codes(root):
    vocabulary = root / VOCABULARY
    if not vocabulary.exists():
        return [f"{VOCABULARY} is missing"]
    has = {}
    for module in re.split(r"^translations ", vocabulary.read_text(encoding="utf-8"), flags=re.M)[1:]:
        language = re.match(r"\w+: *(\w+)", module)
        if language:
            has.setdefault(language[1], set()).update(re.findall(r'^  ([a-z0-9_.]+) = "', module, re.M))
    return [
        f"{place}: `{code}` has no headline in `{language}` in {VOCABULARY}"
        for code, place in sorted(codes(root).items())
        for language in LANGUAGES
        if code not in has.get(language, ())
    ]

def characters(root):
    """The characters of the Chinese texts: the chrome and the std vocabulary."""
    text = "".join(ftl(root / I18N / "zh.ftl")[0].values())
    if (root / VOCABULARY).exists():
        text += (root / VOCABULARY).read_text(encoding="utf-8")
    return {c for c in text if ord(c) > 0x2E7F}


def covered(font):
    """The characters of a TrueType font: its cmap table of format 4, which has the basic plane."""
    data = font.read_bytes()
    count = struct.unpack_from(">H", data, 4)[0]
    tables = {data[at : at + 4]: struct.unpack_from(">I", data, at + 8)[0] for at in range(12, 12 + 16 * count, 16)}
    cmap = tables[b"cmap"]
    for i in range(struct.unpack_from(">H", data, cmap + 2)[0]):
        at = cmap + struct.unpack_from(">HHI", data, cmap + 4 + 8 * i)[2]
        if struct.unpack_from(">H", data, at)[0] != 4:
            continue
        segments = struct.unpack_from(">H", data, at + 6)[0] // 2
        ends = struct.unpack_from(f">{segments}H", data, at + 14)
        starts = struct.unpack_from(f">{segments}H", data, at + 16 + 2 * segments)
        return {c for start, end in zip(starts, ends) for c in range(start, end + 1)}
    return set()


def check_font(root):
    fonts = sorted((root / FONTS).glob("NotoSansSC-*.ttf"))
    if len(fonts) != 1:
        return [f"{FONTS} has {len(fonts)} fonts instead of one; run tools/cjk_font.py"]
    [font] = fonts
    problems = []
    has = covered(font)
    missing = sorted(c for c in characters(root) if ord(c) not in has)
    if missing:
        problems.append(f"{FONTS}/{font.name} lacks {''.join(missing)}; run tools/cjk_font.py")
    for place in ("crates/app/zap-web/index.html", "crates/app/zap-web/src/web.rs"):
        if font.name not in (root / place).read_text(encoding="utf-8"):
            problems.append(f"{place} does not name {font.name}")
    return problems

def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parent.parent)
    args = parser.parse_args()
    problems = check(args.root) + check_codes(args.root) + check_font(args.root)
    for problem in problems:
        print(problem)
    print(f"{len(problems)} problems" if problems else "every text of the editor is in both languages")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
