"""Recogniser of the grammar of language 0.4 (spec/spec.md, sections 2 and 3).

It accepts exactly the text the grammar describes and returns plain tuples `(form, line, ..)`. It exists to check the
specification and its corpus before a compiler does (`check_spec.py`); it reports the first problem and stops.
"""

import re
import sys

KEYWORDS = set(
    """use let port net connect assert when match with default override transform moved gen if then else for in where
    and or not true false nc because prefer is can fn struct enum interface connection meaning type""".split()
)
CONTEXTUAL = set(
    """out kind extern dim unit prefixes sketch title sealed ambient resolved key exclusive pairs fact of from extends
    field across through offset disconnect""".split()
)
MAX_DEPTH = 256
sys.setrecursionlimit(20_000)


class SyntaxProblem(Exception):
    pass


class Token:
    """One token: `first` on its line, `glued` to the token before."""

    __slots__ = ("kind", "text", "line", "first", "glued")

    def __init__(self, kind, text, line, first, glued):
        self.kind, self.text, self.line, self.first, self.glued = kind, text, line, first, glued


W = r"[^\W\d][\w°]*|°[\w°]*"
PUNCTUATION = ["<->", "...", "::", "..", "==", "!=", "<=", ">=", "=>", "->", "+-", "±"] + list(
    "()[]{},;:.=<>+-*/^%|&#@"
)


def lex(s):
    i = 0
    line_no = 1
    out = []
    nl = True
    gl = False
    n = len(s)

    def word(j):
        m = re.compile(W).match(s, j)
        return m

    while i < n:
        c = s[i]
        if c == "\n":
            line_no += 1
            nl = True
            gl = False
            i += 1
            continue
        if c.isspace():
            gl = False
            i += 1
            continue
        if s.startswith("//", i):
            j = s.find("\n", i)
            i = n if j < 0 else j
            gl = False
            continue
        m = re.compile(r"\d{4}-\d\d-\d\d(?![\w.])").match(s, i)
        if m:
            out.append(Token("DATE", m[0], line_no, nl, gl))
            i = m.end()
            nl = False
            gl = True
            continue
        m = re.compile(r"\d[\d_]*(\.\d[\d_]*)?([eE][+-]?\d+)?").match(s, i)
        if m:
            i = m.end()
            k = "NUM"
            v = m[0]
            if i < n and s[i] == "%":
                i += 1
                k = "QTY"
                v += "%"
            else:
                w = word(i)
                if w:
                    i = w.end()
                    k = "QTY"
                    v += w[0]
                else:
                    j = i
                    while j < n and s[j] in " \t":
                        j += 1
                    if j > i and j < n:
                        if s[j] == "%":
                            i = j + 1
                            k = "QTY"
                            v += "%"
                        else:
                            w = word(j)
                            if (
                                w
                                and w[0] not in KEYWORDS
                                and w[0] not in CONTEXTUAL
                                and not s.startswith(("(", "::", ":"), w.end())
                            ):
                                i = w.end()
                                k = "QTY"
                                v += w[0]
            out.append(Token(k, v, line_no, nl, gl))
            nl = False
            gl = True
            continue
        w = word(i)
        if w:
            out.append(Token("W", w[0], line_no, nl, gl))
            i = w.end()
            nl = False
            gl = True
            continue
        if c == '"':
            j = i + 1
            d = 0
            while True:
                if j >= n or s[j] == "\n":
                    raise SyntaxProblem(f"line {line_no}: unterminated string")
                if s[j] == "\\":
                    j += 2
                    continue
                if d == 0 and s.startswith("{{", j):
                    j += 2
                    continue
                if s[j] == "{":
                    d += 1
                elif s[j] == "}" and d:
                    d -= 1
                elif s[j] == '"':
                    if d == 0:
                        break
                    j = s.index('"', j + 1)
                j += 1
            out.append(Token("STR", s[i : j + 1], line_no, nl, gl))
            i = j + 1
            nl = False
            gl = True
            continue
        for p in PUNCTUATION:
            if s.startswith(p, i):
                out.append(Token("P", "±" if p == "+-" else p, line_no, nl, gl))
                i += len(p)
                nl = False
                gl = True
                break
        else:
            raise SyntaxProblem(f"line {line_no}: bad char {c!r}")
    out.append(Token("EOF", "", line_no, True, False))
    return out


class Parser:
    def __init__(self, src):
        self.tokens = lex(src)
        self.pos = 0
        self.newline_ok = [False]
        self.bare = False

    @property
    def cur(self):
        return self.tokens[self.pos]

    def peek(self, n=1):
        return self.tokens[min(self.pos + n, len(self.tokens) - 1)]

    def fail(self, m):
        raise SyntaxProblem(f"line {self.cur.line}: {m}, found {self.cur.text!r}")

    def at(self, *v):
        return self.cur.kind in ("P", "W") and self.cur.text in v

    def same_line(self):
        return self.newline_ok[-1] or not self.cur.first

    def advance(self):
        t = self.cur
        self.pos += 1
        return t

    def expect(self, v):
        if not self.at(v):
            self.fail(f"expected {v!r}")
        return self.advance()

    def accept(self, v):
        if self.at(v) and self.same_line():
            return self.advance()

    def name(self):
        if self.cur.kind != "W" or self.cur.text in KEYWORDS:
            self.fail("expected name")
        return self.advance().text

    def label(self):
        if self.cur.kind == "W" and self.peek().text == ":" and self.peek().kind == "P":
            return self.advance().text
        return self.name()

    def isname(self, t):
        return t.kind == "W" and t.text not in KEYWORDS

    def check_depth(self):
        if len(self.newline_ok) > MAX_DEPTH + 1:
            self.fail("too deep")

    def items(self, o, cl, f):
        self.expect(o)
        self.newline_ok.append(o != "{")
        self.check_depth()
        nr = self.bare
        self.bare = False
        r = []
        while not self.at(cl):
            if self.cur.kind == "EOF":
                self.fail(f"unclosed {o}")
            r.append(f())
            if self.at(",") or (o == "{" and self.at(";")):
                self.advance()
            elif self.at(cl):
                break
            elif o == "{" and self.cur.first:
                pass
            else:
                self.fail(f"expected , or {cl}")
        self.expect(cl)
        self.newline_ok.pop()
        self.bare = nr
        return r

    def no_record(self, f, *a):
        o = self.bare
        self.bare = True
        try:
            return f(*a)
        finally:
            self.bare = o

    # file
    def file(self):
        r = []
        while self.cur.kind != "EOF":
            r.append(self.stmt())
            self.end()
        return r

    def end(self):
        if self.at(";"):
            self.advance()
            return
        if self.cur.kind == "EOF" or self.cur.first or self.at("}"):
            return
        self.fail("expected end of statement")

    def block(self):
        self.expect("{")
        self.newline_ok.append(False)
        nr = self.bare
        self.bare = False
        r = []
        while not self.at("}"):
            if self.cur.kind == "EOF":
                self.fail("unclosed {")
            r.append(self.stmt())
            if self.at(";"):
                self.advance()
            elif self.at("}") or self.cur.first:
                pass
            else:
                self.fail("expected end of statement")
        self.expect("}")
        self.newline_ok.pop()
        self.bare = nr
        return r

    def stmt(self):
        line_no = self.cur.line
        r = self.stmt_()
        return (r[0], line_no) + tuple(r[1:])

    def stmt_(self):
        t = self.cur
        v = t.text if t.kind == "W" else None
        n = self.peek()
        if v in (
            "use",
            "port",
            "net",
            "let",
            "connect",
            "assert",
            "when",
            "match",
            "with",
            "default",
            "override",
            "transform",
            "moved",
            "gen",
            "if",
            "for",
            "fn",
            "struct",
            "enum",
            "interface",
            "connection",
            "meaning",
            "type",
        ):
            return getattr(self, "s_" + v)()
        if v and v not in KEYWORDS and not n.first:
            nn = self.isname(n)
            if v == "fact" and n.text == "(":
                self.advance()
                self.expect("(")
                f = self.name()
                self.expect(")")
                r = self.s_struct()
                return ("struct",) + r[1:] + (f,)
            if v == "sealed" and n.text == "let":
                self.advance()
                return self.s_let()
            if v == "out" and nn and self.peek(2).text == ":":
                return self.s_out()
            if v == "exclusive" and n.text == "[":
                self.advance()
                return ("exclusive", self.items("[", "]", self.meaning_ref))
            if v == "pairs" and nn:
                return self.s_pairs()
            if v == "dim" and nn:
                self.advance()
                a = self.name()
                return ("dim", a, self.expr() if self.accept("=") else None)
            if v == "unit" and (nn or n.text == "%"):
                return self.s_unit()
            if v == "prefixes" and nn:
                self.advance()
                a = self.name()
                self.expect("=")
                return ("prefixes", a, self.expr())
            if v == "kind" and nn:
                return self.s_kind()
            if v == "extern" and (nn or n.text == "fn"):
                return self.s_extern()
            if nn:
                return self.module()
        if v and v not in KEYWORDS and n.text == ":" and n.kind == "P" and not n.first:
            a = self.name()
            self.advance()
            return ("entry", a, self.expr())
        e = self.expr()
        if self.at("=") and not self.cur.first:
            self.advance()
            return ("rel", e, self.expr())
        if e[0] == "bin" and e[1] == "in":
            return ("relin", e[2], e[3])
        return ("expr", e)

    def s_use(self):
        self.advance()
        return ("use", self.usetree())

    def usetree(self):
        pre = ""
        if self.at("."):
            self.advance()
            self.expect("/")
            pre = "./"
        elif self.at(".."):
            while self.at(".."):
                self.advance()
                self.expect("/")
                pre += "../"
        p = [self.name()]
        while pre and self.at("/"):
            self.advance()
            p.append(self.name())
        while self.at("::"):
            self.advance()
            if self.at("*"):
                self.advance()
                return (pre, p, "*")
            if self.at("{"):
                return (pre, p, self.items("{", "}", self.name))
            p.append(self.name())
        return (pre, p[:-1], [p[-1]]) if len(p) > 1 else (pre, [], p)

    def module(self):
        k = self.name()
        n = self.name()
        h = {}
        if self.at(":"):
            self.advance()
            h["lang"] = self.name()
        if self.at("("):
            h["params"] = self.params()
        if self.accept("extends"):
            h["extends"] = self.no_record(self.postfix)
        if self.accept("for"):
            h["for"] = self.no_record(self.postfix)
        if self.accept("->"):
            h["facets"] = self.items("[", "]", self.name)
        if self.accept("through"):
            a = self.name()
            self.expect("->")
            h["through"] = (a, self.name())
        if self.accept("title"):
            h["title"] = self.no_record(self.expr)
        if self.accept("is"):
            h["is"] = self.meanings()
        if self.accept("from"):
            h["from"] = self.no_record(self.postfix)
        if self.accept("="):
            return ("derived", k, n, h, self.expr())
        if self.at("{") and self.same_line():
            return ("module", k, n, h, self.table() if "lang" in h else self.block())
        return ("module", k, n, h, None)

    def table(self):
        """The body of a module with a language: `key = "text"`, where any word may stand in a key."""

        def entry():
            j = self.pos
            if self.tokens[j].kind == "W":
                while self.tokens[j + 1].text == "." and self.tokens[j + 2].kind == "W":
                    j += 2
            if self.tokens[j].kind not in ("W", "STR") or self.tokens[j + 1].text != "=":
                return self.stmt()
            key = "".join(t.text for t in self.tokens[self.pos : j + 1])
            self.pos = j + 2
            return ("entry", key, self.expr())

        return self.items("{", "}", entry)

    def params(self):
        return self.items("(", ")", self.param)

    def param(self):
        m = []
        while self.at("ambient", "resolved", "key") and (self.peek().kind == "W" or self.peek().text == ".."):
            m.append(self.advance().text)
        if self.at(".."):
            self.advance()
            m.append("..")
        n = self.label()
        self.expect(":")
        t = self.type_()
        return (n, t, self.expr() if self.accept("=") else None, m)

    def generics(self):
        return self.items("<", ">", self.name) if self.at("<") else []

    def type_(self):
        if self.at("["):
            self.expect("[")
            self.newline_ok.append(True)
            t = self.type_()
            n = None
            if self.at(";"):
                self.advance()
                n = self.expr()
            self.expect("]")
            self.newline_ok.pop()
            return ("arr", t, n)
        if self.at("{"):
            self.expect("{")
            self.newline_ok.append(True)
            if self.at("[") or (self.cur.kind == "W" and self.peek().text == "("):
                k = ("e", self.expr())
            else:
                k = ("t", self.type_())
            self.expect(":")
            v = self.type_()
            self.expect("}")
            self.newline_ok.pop()
            return ("map", k, v)
        if self.at("("):
            a = self.items("(", ")", self.type_)
            if self.at("->") and self.same_line():
                self.advance()
                return ("fnt", a, self.type_())
            return ("tup", a)
        n = [self.name()]
        while self.at("::"):
            self.advance()
            n.append(self.name())
        g = self.items("<", ">", lambda: self.type_()) if self.at("<") and self.cur.glued else []
        a = None
        if self.at("(") and self.cur.glued:
            a = self.items("(", ")", self.module_type_item) if n == ["module"] else self.args()
        return ("path", n, g, a)

    def module_type_item(self):
        k = self.name()
        self.expect(":")
        if k == "kind":
            return (k, self.name())
        return (k, self.items("[", "]", self.signature_item))

    def signature_item(self):
        n = self.name()
        return (n, self.type_()) if self.accept(":") else (n, None)

    def clauses(self):
        c = {}
        while self.same_line() and self.at("is", "can", "title"):
            k = self.advance().text
            c[k] = (
                self.meanings()
                if k == "is"
                else self.items("[", "]", self.meaning_ref)
                if k == "can"
                else self.no_record(self.expr)
            )
        return c

    def s_port(self):
        self.advance()
        if self.at(".."):
            self.advance()
            return ("portall", self.expr())
        n = self.name()
        self.expect(":")
        t = self.type_()
        c = self.clauses()
        nc = False
        if self.accept("="):
            self.expect("nc")
            nc = True
        b = self.record() if self.at("{") and self.same_line() else None
        return ("port", n, t, c, nc, b)

    def s_net(self):
        self.advance()
        n = self.name()
        t = None
        if self.at(":"):
            self.advance()
            t = self.type_()
        c = self.clauses()
        b = self.record() if self.at("{") and self.same_line() else None
        return ("net", n, t, c, b)

    def s_let(self):
        self.expect("let")
        p = self.pattern(True)
        t = None
        if self.at(":"):
            self.advance()
            t = self.type_()
        self.expect("=")
        return ("let", p, t, self.expr())

    def s_connect(self):
        self.advance()
        r = [self.expr()]
        if self.at("->") and self.same_line():
            while self.accept("->"):
                r.append(self.expr())
            if self.at(","):
                self.fail("a chain is no list")
            return ("chain", r)
        self.newline_ok.append(False)
        while self.at(","):
            self.advance()
            r.append(self.expr())
        self.newline_ok.pop()
        if len(r) < 2:
            self.fail("connect needs two operands")
        return ("connect", r)

    def s_assert(self):
        self.advance()
        return ("assert", self.expr())

    def s_out(self):
        self.advance()
        n = self.name()
        self.expect(":")
        t = self.type_()
        ti = self.no_record(self.expr) if self.accept("title") else None
        return ("out", n, t, self.expr() if self.accept("=") else None, ti)

    def s_when(self):
        self.advance()
        c = self.no_record(self.expr)
        return ("when", c, self.block())

    def s_match(self):
        e = self.expr()
        return ("expr", e)

    def s_with(self):
        self.advance()
        n = self.name()
        self.expect(":")
        e = self.no_record(self.expr)
        b = self.block() if self.at("{") and self.same_line() else None
        return ("with", n, e, b)

    def s_default(self):
        self.advance()
        e = self.postfix()
        w = self.expr() if self.accept("where") else None
        if e[0] != "call":
            self.fail("default needs Token(..)")
        return ("default", e, w)

    def s_override(self):
        self.advance()
        if self.at("disconnect") and self.peek().text == "(":
            self.advance()
            return ("disconnect", self.args())
        t = self.no_record(self.where_level)
        if self.accept("="):
            return ("replace", t, self.expr())
        return ("override", t, self.record())

    def s_transform(self):
        self.advance()
        t = self.no_record(self.where_level)
        self.expect(":")
        return ("transform", t, self.expr())

    def s_moved(self):
        self.advance()
        a = self.no_record(self.postfix)
        self.expect("->")
        return ("moved", a, self.postfix())

    def s_gen(self):
        self.advance()
        return ("gen", self.block())

    def s_if(self):
        # block form is a statement, `then` an expression
        i = self.pos
        self.advance()
        c = self.no_record(self.expr)
        if self.at("then"):
            self.pos = i
            return ("expr", self.expr())
        b = self.block()
        e = None
        if self.at("else"):
            self.advance()
            e = [self.stmt()] if self.at("if") else self.block()
        return ("if", c, b, e)

    def binding(self):
        p = self.pattern()
        self.expect("in")
        e = self.no_record(self.or_level)
        w = None
        if self.accept("where"):
            w = self.no_record(self.or_level)
        return (p, e, w)

    def s_for(self):
        self.advance()
        b = [self.binding()]
        while self.at(","):
            self.advance()
            b.append(self.binding())
        return ("for", b, self.block())

    def s_fn(self):
        self.advance()
        n = self.name()
        self.generics()
        p = self.params()
        r = self.type_() if self.accept("->") else None
        return ("fn", n, p, r, self.block() if self.at("{") and self.same_line() else None)

    def fields(self):
        def f():
            n = self.label()
            self.expect(":")
            t = self.type_()
            return (n, t, self.expr() if self.accept("=") else None, [])

        return self.items("{", "}", f)

    def s_struct(self):
        self.expect("struct")
        n = self.name()
        self.generics()
        return ("struct", n, self.fields())

    def s_enum(self):
        self.advance()
        n = self.name()
        self.generics()

        def v():
            a = self.name()
            if self.at("("):

                def q():
                    if self.isname(self.cur) and self.peek().text == ":":
                        return self.param()
                    return (None, self.type_(), None, [])

                return (a, "(", self.items("(", ")", q))
            if self.at("{"):
                return (a, "{", self.fields())
            return (a, "", [])

        return ("enum", n, self.items("{", "}", v))

    def s_type(self):
        self.advance()
        n = self.name()
        self.generics()
        self.expect("=")
        return ("type", n, self.type_())

    def field_decl(self):
        k = self.advance().text
        n = self.name()
        self.expect(":")
        t = self.type_()
        self.no_record(self.expr) if self.accept("title") else None
        return ("field", k, n, t, self.expr() if self.accept("=") else None)

    def s_connection(self):
        self.advance()
        n = self.name()
        m = self.name() if self.accept(":") else None
        return ("connection", n, m, self.items("{", "}", self.field_decl))

    def s_interface(self):
        self.advance()
        n = self.name()
        p = self.params() if self.at("(") else []

        def m():
            if self.at("net"):
                return self.s_net()
            if self.at("field") and self.isname(self.peek()):
                return self.field_decl()
            if self.isname(self.cur) and self.peek().text == ":":
                a = self.name()
                self.advance()
                t = self.type_()
                return ("member", a, t, self.clauses())
            e = self.expr()
            if self.at("="):
                self.advance()
                return ("rel", e, self.expr())
            return ("relin", e[2], e[3])

        return ("interface", n, p, self.items("{", "}", m))

    def meaning_ref(self):
        n = [self.name()]
        while self.at("::"):
            self.advance()
            n.append(self.name())
        a = self.args() if self.at("(") and self.cur.glued else None
        m = []
        while self.at("."):
            self.advance()
            m.append(self.name())
        return (n, a, m)

    def meanings(self):
        r = [self.meaning_ref()]
        while self.at("+"):
            self.advance()
            r.append(self.meaning_ref())
        return r

    def s_pairs(self):
        self.advance()
        r = []
        while True:
            a = self.name()
            self.expect("<->")
            r.append((a, self.name()))
            if self.at(",") and self.isname(self.peek()) and self.peek(2).text == "<->":
                self.advance()
            else:
                return ("pairs", r)

    def meaning_body(self):
        def it():
            if self.isname(self.cur) and self.peek().text == ":" and self.peek().kind == "P":
                a = self.name()
                self.advance()
                q = self.meanings()
                return ("mmember", a, q, self.meaning_body() if self.at("{") and self.same_line() else [])
            return self.stmt()

        return self.items("{", "}", it)

    def s_meaning(self):
        self.advance()
        n = self.name()
        p = self.params() if self.at("(") else []
        u = self.meanings() if self.accept(":") else []
        self.no_record(self.expr) if self.accept("title") else None
        d = self.expr() if self.accept("=") else None
        return ("meaning", n, p, u, d, self.meaning_body() if self.at("{") and self.same_line() else [])

    def s_unit(self):
        self.advance()
        n = self.advance().text
        t = self.type_() if self.accept(":") else None
        self.expect("=")
        e = self.expr()
        o = []
        while self.at("offset", "prefixes") and self.same_line():
            k = self.advance().text
            o.append((k, self.name() if k == "prefixes" else self.expr()))
        return ("unit", n, t, e, o)

    def s_kind(self):
        self.advance()
        n = self.name()
        self.expect(":")
        r = []
        while True:
            k = self.label()
            self.expect(":")
            r.append((k, self.expr()))
            if self.at(","):
                self.advance()
            else:
                return ("kind", n, r)

    def s_extern(self):
        self.advance()
        if self.at("fn"):
            r = self.s_fn()
            self.expect("from")
            return r[:4] + (("extern", self.expr()),)
        return self.module()

    # patterns
    def pattern(self, let=False):
        a = [self.pattern_atom()]
        while self.at("|"):
            self.advance()
            a.append(self.pattern_atom())
        return a[0] if len(a) == 1 else ("or", a)

    def pattern_atom(self):
        if self.at("_"):
            self.advance()
            return ("wild",)
        if self.at(".."):
            self.advance()
            return ("rest",)
        if self.at("-") or self.cur.kind in ("NUM", "QTY", "STR") or self.at("true", "false"):
            if self.at("-"):
                self.advance()
            return ("lit", self.advance().text)
        if self.at("("):
            return ("tup", self.items("(", ")", self.pattern))
        n = [self.name()]
        while self.at("::"):
            self.advance()
            n.append(self.name())
        if self.at("(") and self.cur.glued:

            def q():
                if self.isname(self.cur) and self.peek().text == ":":
                    self.name()
                    self.advance()
                return self.pattern()

            return ("ctor", n, self.items("(", ")", q))
        if self.at("{") and self.same_line() and not self.bare:

            def f():
                if self.at(".."):
                    self.advance()
                    return ("rest",)
                a = self.name()
                return (a, self.pattern() if self.accept(":") else ("id", a, None))

            return ("rec", n, self.items("{", "}", f))
        ix = self.items("[", "]", self.expr) if self.at("[") and self.cur.glued else None
        return ("id", n[-1], ix)

    # expressions
    def expr(self):
        e = self.where_level()
        while self.same_line() and self.at("prefer", "because"):
            k = self.advance().text
            e = (k, e, self.where_level())
        return e

    def where_level(self):
        e = self.or_level()
        if self.same_line() and self.at("where"):
            self.advance()
            return ("where", e, self.or_level())
        return e

    def left_assoc(self, sub, ops):
        e = sub()
        while self.same_line() and self.at(*ops):
            o = self.advance().text
            e = ("bin", o, e, sub())
        return e

    def or_level(self):
        return self.left_assoc(self.and_level, ["or"])

    def and_level(self):
        return self.left_assoc(self.not_level, ["and"])

    def not_level(self):
        if self.at("not"):
            self.advance()
            return ("not", self.not_level())
        return self.comparison()

    def comparison(self):
        if self.at("is"):
            self.advance()
            return ("istest", None, self.meaning_ref())
        e = self.union_level()
        if self.same_line() and self.at("is"):
            # header positions stop before `is`; only where/assert/if use it
            if not self.stopis:
                self.advance()
                return ("istest", e, self.meaning_ref())
        if self.same_line() and self.at("==", "!=", "<", ">", "<=", ">=", "in"):
            o = self.advance().text
            return ("bin", o, e, self.union_level())
        return e

    stopis = False

    def union_level(self):
        return self.left_assoc(self.range_level, ["|"])

    def range_level(self):
        if self.at(">=", "<="):
            o = self.advance().text
            return ("bound", o, self.tolerance_level())
        e = self.tolerance_level()
        if self.same_line() and self.at(".."):
            self.advance()
            e = ("range", e, self.tolerance_level())
        return e

    def tolerance_level(self):
        e = self.sum_level()
        if self.same_line() and self.at("±"):
            self.advance()
            return ("tol", e, self.sum_level())
        return e

    def asymmetric_sign(self):
        # glued sign directly before a quantity, preceded by white space
        return self.at("+", "-") and not self.cur.glued and self.peek().glued and self.peek().kind == "QTY"

    def sum_level(self):
        e = self.product_level()
        while self.same_line() and self.at("+", "-"):
            if self.asymmetric_sign():
                a = self.advance().text, self.advance().text
                if self.same_line() and self.asymmetric_sign():
                    b = self.advance().text, self.advance().text
                    return ("tol2", e, a, b)
                self.fail("one-sided tolerance needs both signs")
            o = self.advance().text
            e = ("bin", o, e, self.product_level())
        return e

    def product_level(self):
        return self.left_assoc(self.negation, ["*", "/", "&"])

    def negation(self):
        if self.at("-"):
            self.advance()
            return ("neg", self.negation())
        return self.power()

    def power(self):
        e = self.postfix()
        if self.same_line() and self.at("^"):
            self.advance()
            return ("bin", "^", e, self.negation())
        return e

    def args(self):
        def a():
            if self.at("*") and self.peek().text in (")", ",", "]"):
                self.advance()
                return (None, ("wild",))
            if self.cur.kind == "W" and self.peek().text == ":" and self.peek().kind == "P":
                n = self.advance().text
                self.advance()
                return (n, self.expr())
            return (None, self.expr())

        return self.items("(", ")", a)

    def record(self):
        def f():
            if self.at(".."):
                self.advance()
                return ("..", self.expr())
            if self.at("_"):
                self.advance()
                self.expect(":")
                self.expect("nc")
                return ("_", ("nc",))
            if self.cur.kind == "W" and self.peek().text == ":" and self.peek().kind == "P":
                n = self.advance().text
                self.advance()
                return (("name", [n]), self.expr())
            if (
                self.cur.kind == "W"
                and self.cur.text in KEYWORDS
                and self.cur.text not in ("true", "false", "nc")
                and self.peek().text in (",", "}")
            ):
                return (None, ("name", [self.advance().text], self.cur.line))
            e = self.expr()
            if self.at(":"):
                self.advance()
                return (e, self.expr())
            if self.at("="):
                self.advance()
                return (("replace", e), self.expr())
            return (None, e)

        return ("rec", self.items("{", "}", f))

    def fact_id(self, b):
        self.advance()
        n = self.name()
        k = a = None
        n = (self.advance(), self.name())[1] if self.at("::") else n
        if self.at("@"):
            self.advance()
            if self.cur.kind == "STR":
                k = ("str", self.advance().text)
            elif self.at("["):
                k = ("list", self.items("[", "]", self.expr))
            else:
                k = self.path()
            if self.at("(") and self.cur.glued:
                a = self.args()
        return ("fact", b, n, k, a)

    def path(self):
        e = ("name", [self.name()])
        while self.cur.glued:
            if self.at("."):
                self.advance()
                e = ("mem", e, self.name())
            elif self.at("["):
                e = ("idx", e, self.items("[", "]", self.expr))
            else:
                break
        return e

    def postfix(self):
        e = self.primary()
        while True:
            if self.at(".") and self.peek().kind == "W":
                self.advance()
                line_no = self.cur.line
                e = ("mem", e, self.advance().text)
            elif not self.same_line():
                break
            elif self.at("(") and self.cur.glued:
                line_no = self.cur.line
                e = ("call", e, self.args(), line_no)
            elif self.at("[") and self.cur.glued:

                def ix():
                    if self.at("*"):
                        self.advance()
                        return ("wild",)
                    return self.expr()

                e = ("idx", e, self.items("[", "]", ix))
            elif self.at("#"):
                e = self.fact_id(e)
            elif self.at("with") and self.peek().text == "{":
                self.advance()
                e = ("withx", e, self.record())
            elif self.at("{") and not self.bare and e[0] in ("name", "call"):
                e = ("inst", e, self.record())
            elif self.at("of") and e[0] == "name" and self.isname(self.peek()):
                self.advance()
                e = ("of", e, self.postfix())
            else:
                break
        return e

    def is_lambda(self):
        j = self.pos
        d = 0
        while True:
            t = self.tokens[j]
            if t.kind == "EOF":
                return False
            if t.kind == "P" and t.text in "([{":
                d += 1
            if t.kind == "P" and t.text in ")]}":
                d -= 1
                if d == 0:
                    return self.tokens[j + 1].text == "=>" and self.tokens[j + 1].kind == "P"
            j += 1

    def arrow(self):
        self.expect("=>")
        if self.at("{"):
            return ("block", self.block())
        return self.expr()

    def primary(self):
        t = self.cur
        if t.kind in ("NUM", "QTY", "DATE"):
            self.advance()
            return (t.kind.lower(), t.text)
        if t.kind == "STR":
            self.advance()
            return ("str", t.text)
        if self.at("true", "false", "nc"):
            self.advance()
            return (t.text,)
        if self.at("#"):
            return self.fact_id(None)
        if self.at("("):
            if self.is_lambda():

                def q():
                    n = self.name()
                    return (n, self.type_() if self.accept(":") else None)

                p = self.items("(", ")", q)
                nr = self.bare
                self.bare = False
                b = self.arrow()
                self.bare = nr
                return ("lam", p, b)
            r = self.items("(", ")", self.expr)
            return r[0] if len(r) == 1 else ("tuple", r)
        if self.at("["):
            return ("list", self.items("[", "]", self.expr))
        if self.at("{"):
            return self.record()
        if self.at("if"):
            self.advance()
            nr = self.bare
            c = self.expr()
            self.expect("then")
            a = self.expr()
            self.expect("else")
            return ("ifx", c, a, self.expr())
        if self.at("match"):
            self.advance()
            e = self.no_record(self.expr)

            def arm():
                p = self.pattern()
                return (p, self.arrow())

            return ("match", e, self.items("{", "}", arm))
        if self.at("sketch") and self.peek().text == "{":
            self.advance()
            return ("sketch", self.block())
        if self.cur.kind == "W" and self.cur.text not in KEYWORDS:
            n = [self.advance().text]
            while self.at("::"):
                self.advance()
                n.append(self.name())
            return ("name", n, t.line)
        self.fail("expected expression")


def parse(src):
    return Parser(src).file()


def cases(text):
    """[(case, [(path, text, first_line)])]"""
    out = []
    for i, raw in enumerate(text.split("\n"), 1):
        if raw.startswith("// --- case:"):
            out.append((raw.split(":", 1)[1].strip(), [["case.zap", "", i]]))
            continue
        if raw.startswith("// --- file:"):
            out[-1][1].append([raw.split(":", 1)[1].strip(), "", i])
            continue
        if out:
            out[-1][1][-1][1] += raw + "\n"
        elif raw.strip() and not raw.startswith("//"):
            raise SyntaxProblem(f"line {i}: text before first case")
    return out
