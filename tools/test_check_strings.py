#!/usr/bin/env python3
"""Tests for check_strings.py: python3 tools/test_check_strings.py"""

import tempfile
import textwrap
import unittest
from pathlib import Path

import check_strings
from check_strings import I18N, PHRASES, SOURCES, SPEAKING, VOCABULARY, check, check_codes


class Strings(unittest.TestCase):
    def problems(self, code, english="known = Known\n", chinese="known = 已知\n"):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            for path, text in (
                (f"{SOURCES[0]}/view.rs", code),
                (f"{I18N}/en.ftl", english),
                (f"{I18N}/zh.ftl", chinese),
            ):
                (root / path).parent.mkdir(parents=True, exist_ok=True)
                (root / path).write_text(text, encoding="utf-8")
            return check(root)

    def test_text_through_the_macro_is_fine(self):
        self.assertEqual(self.problems('fn f() { div().child(t!("known")) }'), [])

    def test_literal_text_is_found(self):
        for literal in ('div().child("Open file")', 'x.tooltip("open")', 'let s = format!("{n} rows");',  'div().child("打开")'):
            found = self.problems(f'fn f() {{ t!("known"); {literal} }}')
            self.assertEqual(len(found), 1, (literal, found))
            self.assertIn("is not in t!", found[0])

    def spoken(self, said, table='("ends", "the list of {who} ends at {count} boards"),', chinese="{ $who } 到 { $count }"):
        """The problems of an engine that says `said`, with one phrase in the table."""
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            for path, text in (
                (f"{SOURCES[0]}/view.rs", ""),
                (f"{I18N}/en.ftl", "said-ends = the list of { $who } ends at { $count } boards\n"),
                (f"{I18N}/zh.ftl", f"said-ends = {chinese}\n"),
                (PHRASES, f"pub const PHRASES: &[(&str, &str)] = &[\n    {table}\n];\n"),
                (next(iter(SPEAKING)), f"fn f() {{ missing(format!({said})) }}"),
            ):
                (root / path).parent.mkdir(parents=True, exist_ok=True)
                (root / path).write_text(text, encoding="utf-8")
            return check(root)

    def test_what_the_engine_says_is_a_phrase(self):
        self.assertEqual(self.spoken('"the list of {} ends at {most} boards", list.provider'), [])
        found = self.spoken('"the list of {} starts at {most} boards", list.provider')
        self.assertEqual(len(found), 1, found)
        self.assertIn("is no phrase", found[0])

    def test_a_phrase_has_its_message_in_every_language(self):
        said = '"the list of {} ends at {most} boards", list.provider'
        self.assertIn("other arguments", " ".join(self.spoken(said, chinese="{ $who } 到")))
        table = '("ends", "the list of {who} ends at {count} boards"),\n    ("starts", "it starts late"),'
        self.assertEqual(len(self.spoken(said, table=table)), 2, "both languages lack it")

    def test_every_code_has_its_headline_in_both_languages(self):
        crate = "crates/geom/shapes/src"
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            for path, text in (
                (f"{crate}/lib.rs", 'pub const A: Code = Code("a.one");\n'),
                (f"{crate}/codes.rs", 'codes! {\n    TWO = "a.two",\n}\n'),
                (f"{crate}/tests.rs", 'const T: Code = Code("a.test");\n'),
                (f"{crate}/plain.rs", 'const F: &str = "server.json"; refused("server.gone", why)\n'),
                ("spec/std/rules.zap", 'finding(error, "a.three", at: x)\n'),
                (
                    VOCABULARY,
                    'translations En: en for std {\n  a.one = "One"\n  a.two = "Two"\n  a.three = "Three"\n}\n'
                    'translations Zh: zh for std {\n  a.one = "一"\n}\n',
                ),
            ):
                (root / path).parent.mkdir(parents=True, exist_ok=True)
                (root / path).write_text(text, encoding="utf-8")
            found = check_codes(root)
        self.assertEqual(len(found), 4, found)
        self.assertEqual(sum("`server.gone`" in problem for problem in found), 2, found)
        self.assertEqual(sum("in `zh`" in problem for problem in found), 3, found)
    def test_text_in_a_branch_of_an_argument_is_found(self):
        code = 'fn f() { t!("known"); d.aria_label(format!("{n}, {}", if on { "shown" } else { "hidden" })) }'
        self.assertEqual(len(self.problems(code)), 2)
    def test_what_is_no_text(self):
        code = """
            // "A comment with words"
            #[doc = "Some words"]
            fn f() {
                t!("known");
                div().id("some-panel").key_context("Panel");
                match x { "Two words" => 1, _ => 2 };
                format!("{x}:{y}");
                log("the socket closed for good");
            }
            #[cfg(test)]
            mod tests { fn g() { div().child("Only a test") } }
        """
        self.assertEqual(self.problems(textwrap.dedent(code)), [])

    def test_a_reason_excuses_up_to_the_next_blank_line(self):
        excused = 'fn f() { t!("known");\n// Untranslated: a name.\ndiv().child("Blue Pill")\n'
        self.assertEqual(self.problems(excused + "}"), [])
        self.assertEqual(len(self.problems(excused + '\ndiv().child("Red Pill")}')), 1)

    def test_keys_are_compared(self):
        code = 'fn f() { t!("known"); t!("absent"); }'
        self.assertEqual(len(self.problems(code)), 2)
        code = 'fn f() { t!("known") }'
        self.assertEqual(self.problems(code, chinese=""), [f"{SOURCES[0]}/view.rs:1: `known` is not in zh.ftl"])
        unused = self.problems(code, "known = K\nold = Old\n", "known = 知\nold = 旧\n")
        self.assertEqual(unused, ["en.ftl: no code names `old`"])
        other = self.problems(code, "known = { $a }\n", "known = { $b }\n")
        self.assertEqual(len(other), 1)

    def test_keys_made_at_run_time_count_as_named(self):
        code = 'fn f() { lookup(&format!("known-{x}")); }'
        self.assertEqual(self.problems(code, "known-a = A\n", "known-a = 甲\n"), [])

    def test_the_font_of_the_repository_is_read(self):
        root = Path(check_strings.__file__).resolve().parent.parent
        [font] = (root / check_strings.FONTS).glob("NotoSansSC-*.ttf")
        has = check_strings.covered(font)
        self.assertTrue({ord(c) for c in "电阻器"} <= has)
        self.assertNotIn(ord("A"), has, "Latin letters stay with IBM Plex")


if __name__ == "__main__":
    unittest.main()
