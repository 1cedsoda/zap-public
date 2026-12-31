# Zap language specification 0.4

This document is the normative definition of language 0.4. The reasons for the decisions are in `docs/19-next.typ`
and `docs/20-core-rebuild.typ`; where a chapter of `docs/` and this document differ, this document wins.

It has three parts that belong together:

- this text: grammar, meaning, diagnostics, reference formats;
- [`std/*.zap`](std): the standard vocabulary as exact signatures. The signatures, their defaults and their doc
  comments are normative; `std::m` is `std/m.zap`;
- [`corpus/*.zap`](corpus): cases with expectations (section 18).

A code in brackets, [`area.reason`], is the diagnostic a violated rule gives. Section 17 lists every code with its
severity and span. "Error" without a code does not occur.

Contents: 1 Overview. 2 Lexis. 3 Grammar. 4 Names, types and values. 5 Units, ranges and exact numbers. 6 Modules.
7 Connecting. 8 Elaboration. 9 Electrical design. 10 Contexts and production. 11 Checks, annotations and tests.
12 Layout. 13 Geometry. 14 Schematic, packages, symbols, bodies and documents. 15 Text. 16 Paths and reference formats.
17 Diagnostics. 18 Corpus format. 19 Index of the std facts. 20 Differences from 0.3.
21 Editing together.

## 1. Overview

A Zap program is a set of source files that declare modules, types, functions and values. A *build* takes one context
(section 10), instantiates its root module and yields a *design*: the instance tree, nets with fields, and *facts*
(values such as a placement, a requirement or a waiver) that belong to instances. Everything a tool shows or writes is
a function of the design.

Three rules hold everywhere:

1. *Declarations and statements are unordered.* The order of files, imports, declarations and statements never changes
   a result. The one exception is a chain of `transform`s in one scope (section 8.11).
2. *Identity is the path.* An object is known by the names that lead to it from the root (section 16), never by its
   position in the source or a counter.
3. *Evaluation is pure.* A module depends on its arguments, its ambient bindings and the files it imports, on nothing
   else. The same inputs give the same design on every platform.

The *kernel* is what the compiler knows: the grammar of section 3 and the rules of sections 4 to 8. Everything else is
declared in std with kernel forms, and a project can declare the same things for itself.

## 2. Lexis

### 2.1 Source, comments, line ends

Source is UTF-8. `//` starts a comment that ends with the line; `///` is a doc comment and documents the declaration,
parameter, member or variant that follows. There are no block comments.

A statement ends at a line end or at `;`. A line end does not end a statement inside `(..)` or `[..]`, nor directly
after a binary operator, a comma, `=` or the `->` of a chain (7.8). A line that *starts* with an operator does not continue the line before, with
one exception: a line may start with `.member`. The opening `(` of a call and `[` of an index must touch what they
follow; the `{` of a block or record stands on the same line as what it follows. Otherwise [`syntax.expected_expression`]
or [`syntax.unexpected_token`].

Inside the braces of a record, a map, a field list, a variant list or a match body, entries are separated by `,`, `;` or
a line end; a trailing separator is allowed. Inside `(..)` and `[..]` the separator is `,`.

### 2.2 Tokens

| Token | Rule |
| --- | --- |
| identifier | a letter, `_` or `°`, then letters, digits, `_`, `°`; letters are Unicode letters |
| number | digits with `_` between them, an optional fraction (`.` directly before a digit), an optional exponent `e±d` |
| quantity | a number and a unit suffix, glued or spaced (2.4) |
| date | `YYYY-MM-DD` glued, not followed by a name character or `.` |
| string | `"..."` on one line (2.5) |
| punctuation | `( ) [ ] { } , ; : :: . .. = == != < <= > >= + - * / ^ & ± +- % \| => -> <-> # @` |

A character that starts no token is [`syntax.invalid_character`], a string without its end
[`syntax.unterminated_string`]. `~` and `!` are no tokens.

*Hard keywords* cannot be names [`syntax.expected_ident`]:

```text
use let port net connect assert when match with default override transform moved gen if then else for in where
and or not true false nc because prefer is can fn struct enum interface connection meaning type
```

*Contextual words* are keywords only where the grammar expects them and may be names elsewhere:

```text
out kind extern dim unit prefixes sketch title sealed ambient resolved key exclusive pairs fact of from extends
field across through offset disconnect
```

A word directly before `:` is always a label, also when it is a keyword (`{ when: 3 }`, `from: x`), and a record's
shorthand entry may be a keyword (`{ at, because }`). Module kinds (`board`, `package`, ..) are ordinary names that
stand before a module name.

### 2.3 Spellings

Every non-ASCII spelling has exactly one ASCII spelling. Both give the same token, tree and value.

| Unicode | ASCII | Where |
| --- | --- | --- |
| `±` | `+-` (one token, no space inside) | tolerance operator |
| `Ω` (U+03A9, canonical), `Ω` (U+2126) | `Ohm` | unit suffix |
| `µ` (U+00B5, canonical), `μ` (U+03BC) | `u` | prefix in a unit suffix |
| `°`, `°C` | `deg`, `degC` | unit suffix |
| Unicode white space | space | between tokens |

Names, comments and strings are free text and have no second spelling. The formatter keeps the spelling unless told
otherwise. A project may require ASCII with `[style] spelling = "ascii"` in `zap.toml`; then each non-ASCII token outside
names, comments and strings is [`style.non_ascii`] with a fix.

### 2.4 Quantity literals

`10kΩ`, `4.7uF`, `25%`, `90deg` are one token: a number and a suffix. Spaces or tabs may separate them (`10 kΩ`), unless
the word after the space is a hard keyword or a contextual word, or is directly followed by `(`, `::` or `:`. Splitting
a suffix into prefix and unit is not lexical (5.2).

### 2.5 Strings and interpolation

`\` escapes: `\"`, `\\`, `\n`, `\t`, `\u{hex}`. `{expr}` inserts the display form of a value: a string as it is, a
quantity in the unit its dimension prefers, an instance as its path. `{{` and `}}` are literal braces. An expression in a
string is in the scope of the string and may contain strings. A string used as a translation key's text keeps its
`{name}` as placeholders (section 15).

## 3. Grammar

### 3.1 Precedence

From low to high; operators of one row associate to the left:

| Level | Operators |
| --- | --- |
| 1 | `prefer`, `because` |
| 2 | `where` |
| 3 | `or` |
| 4 | `and` |
| 5 | `not` |
| 6 | `==` `!=` `<` `<=` `>` `>=` `in` `is` (not associative) |
| 7 | `\|` |
| 8 | `..`, prefix bounds `>= x`, `<= x` |
| 9 | `±` |
| 10 | `+` `-`, and an asymmetric tolerance `+5% -10%` |
| 11 | `*` `/` `&` |
| 12 | unary `-` |
| 13 | `^` (right operand may be negated) |
| 14 | postfix: call, index, `.member`, `{record}`, `with {record}`, `#fact`, `of` |

So `>= 2 * x` is `>= (2 * x)`, `-2 ^ 2` is `-4`, `0.8V / 3.3V ± 1%` is `(0.8V / 3.3V) ± 1%`, and `1V .. 2V | 5V` is a
union. An asymmetric tolerance is written with both signs, each preceded by white space and glued to its quantity; with
any other spacing `+` and `-` are addition and subtraction.

### 3.2 Grammar

`x*` repetition, `x?` option, `|` choice, `'t'` token. `list(x)` is `(x (sep x)* sep?)?` with the separators of 2.1.
`name` is an identifier that is no hard keyword; `label` is any word; `END` is the end of a statement.

```ebnf
file        = (stmt END)*
block       = '{' (stmt END)* '}'

stmt        = use | module | extern | kind | struct | enum | type | interface | connection | meaning | exclusive
            | pairs | dim | unit | prefixes | fn
            | port | net | let | connect | assert | out | when | with | default | override | transform | moved | gen
            | if | for | table_entry | relation | expr

(* names *)
use         = 'use' (('.' '/') | ('..' '/')+)? path_seg ('/' name)* ('::' name)* ('::' ('*' | '{' list(name) '}'))?
path_seg    = name

(* modules and kinds *)
module      = name name (':' name)? params? ('extends' postfix)? ('for' postfix)? ('->' '[' list(name) ']')?
              ('through' name '->' name)? ('title' expr)? ('is' meanings)? ('from' postfix)? ('=' expr | block | table)?
table       = '{' list((label ('.' label)* | STRING) '=' expr | stmt) '}'      (* a module with ': name' *)
params      = '(' list(param) ')'
param       = ('ambient' | 'resolved' | 'key')* '..'? label ':' type ('=' expr)?
extern      = 'extern' (module | fn 'from' expr)
kind        = 'kind' name ':' label ':' expr (',' label ':' expr)*

(* types *)
struct      = ('fact' '(' name ')')? 'struct' name generics? '{' list(field_decl) '}'
field_decl  = label ':' type ('=' expr)?
enum        = 'enum' name generics? '{' list(variant) '}'
variant     = name ('(' list(param | type) ')' | '{' list(field_decl) '}')?
type_decl   = 'type' name generics? '=' type
generics    = '<' list(name) '>'
type        = '[' type (';' expr)? ']' | '{' (type | expr) ':' type '}' | '(' list(type) ')' ('->' type)?
            | name ('::' name)* ('<' list(type) '>')? args? | 'module' '(' list(sig) ')'
sig         = 'kind' ':' name | ('ports' | 'params' | 'outs') ':' '[' list(name (':' type)?) ']'

(* media, interfaces, meanings *)
connection  = 'connection' name (':' name)? '{' list(('across' | 'through' | 'field') name ':' type title? ('=' expr)?) '}'
interface   = 'interface' name params? '{' list(member) '}'
member      = net | 'field' name ':' type title? ('=' expr)? | name ':' type attach* | relation
meaning     = 'meaning' name params? (':' meanings)? title? ('=' expr)? ('{' list(m_entry) '}')?
m_entry     = name ':' meanings ('{' list(m_entry) '}')? | stmt
meanings    = m_ref ('+' m_ref)*
m_ref       = name ('::' name)* args? ('.' name)*
exclusive   = 'exclusive' '[' list(m_ref) ']'
pairs       = 'pairs' name '<->' name (',' name '<->' name)*
dim         = 'dim' name ('=' expr)?
prefixes    = 'prefixes' name '=' record
unit        = 'unit' (name | '%') (':' type)? '=' expr ('offset' expr | 'prefixes' name)*

(* body statements *)
port        = 'port' name ':' type attach* ('=' 'nc')? record? | 'port' '..' expr
net         = 'net' name (':' type)? attach* record?
attach      = 'is' meanings | 'can' '[' list(m_ref) ']' | title
title       = 'title' expr
let         = 'sealed'? 'let' pattern (':' type)? '=' expr
connect     = 'connect' expr ((',' expr)+ | ('->' expr)+)
relation    = expr '=' expr | expr 'in' expr
assert      = 'assert' expr
out         = 'out' name ':' type title? ('=' expr)?
when        = 'when' expr block
with        = 'with' name ':' expr block?
default     = 'default' postfix ('where' expr)?
override    = 'override' 'disconnect' args | 'override' selector (record | '=' expr)
transform   = 'transform' selector ':' expr
selector    = expr ('where' expr)?
moved       = 'moved' postfix '->' postfix
table_entry = name ':' expr

(* code mode *)
fn          = 'fn' name generics? params ('->' type)? block?
gen         = 'gen' block
if          = 'if' expr block ('else' (if | block))?
for         = 'for' binding (',' binding)* block
binding     = pattern 'in' expr ('where' expr)?

(* expressions; binary operators by 3.1 *)
expr        = unary-and-binary over postfix
            | 'if' expr 'then' expr 'else' expr
            | 'match' expr '{' list(pattern '=>' (expr | block)) '}'
            | '(' list(name (':' type)?) ')' '=>' (expr | block)
postfix     = primary (args | '[' list(expr | '*') ']' | '.' label | record | 'with' record | fact_id | 'of' postfix)*
args        = '(' list((label ':')? expr | '*') ')'
record      = '{' list('..' expr | '_' ':' 'nc' | (label | expr) ':' expr | expr '=' expr | expr) '}'
fact_id     = '#' (name '::')? name ('@' (path | '[' list(expr) ']' | STRING) args?)?
primary     = NUMBER | QUANTITY | DATE | STRING | 'true' | 'false' | 'nc' | name ('::' name)* | fact_id
            | '(' list(expr) ')' | '[' list(expr) ']' | record | 'sketch' block
pattern     = pattern1 ('|' pattern1)*
pattern1    = '_' | '..' | literal | '(' list(pattern) ')' | name ('::' name)*
              ('(' list((name ':')? pattern) ')' | '{' list('..' | name (':' pattern)?) '}' | '[' list(expr) ']')?
```

### 3.3 Notes on the grammar

- `(e)` is `e`; `(a, b)` is a tuple. `(x) => ..` is a lambda when `=>` follows the closing parenthesis.
- In the condition of `when`, `if`, `for` and `match`, and in the header of a module, `{` opens the body, never a
  record; a record there is put in parentheses.
- `x = e` and `x in e` as statements are relations (8.3); inside an expression `in` is the test of 5.5 and `=` does not
  occur. Any other expression statement must have a value that emits facts, or it is [`stmt.no_effect`]; so is a bare
  value that is not the last line of a `fn`.
- Which statements a block allows depends on where it stands: a file holds declarations, file-level `let`s, relations of
  no kind; a module body the statements of "body statements" and calls; a code block (8.7) also `if` and `for`. `if` and
  `for` statements outside code mode are [`stmt.code_only`]. A statement in a body that does not take it is
  [`kind.body`].
- Nesting deeper than 256 levels is [`syntax.too_deep`]. The codes of the parser are listed in section 17; it recovers at
  the next statement end or closing brace.

## 4. Names, types and values

### 4.1 Files and imports

A source file `a/b.zap` is the *name space* `b`. `use` brings names into the file:

| Form | Brings in |
| --- | --- |
| `use std::units::*` | every name of `std::units` |
| `use std::iface::{Power, I2C}` | the listed names |
| `use a::b` | the last segment: the declaration `b` of `a`, or the name space `b` (then used as `b::x`) |
| `use ./lib/helper::half`, `use ../base::*` | the same, from a file relative to this one |

The first segment is `std`, `project` (the project's `src/`), a dependency of `zap.toml` (its `src/`), or relative with
`./` and `../`. A relative path does not leave its project. A name that does not exist is [`name.unresolved`]. Two files that import each other are [`name.import_cycle`]. The
order of imports has no meaning. Imports are not passed on to importers. `std::kinds` is imported everywhere (6.2).

*Projects.* The project of a file is the nearest directory at or above it with a `zap.toml`; the search does not leave the
Git repository the file is in. A folder below with a `zap.toml` of its own is no part of the project: its files are not the
project's modules, and it is [`project.nested`] once, unless it is a dependency. A key or a table that `zap.toml` does not
have is [`project.unknown_key`]; an entry with a value that is not understood is [`project.manifest`] and counts as absent.

*Dependencies.* `[dependencies]` names other projects, `shared = { path = "../shared-blocks" }` relative to the
directory of the `zap.toml`; `use shared::psu::Buck` is then the declaration `Buck` of `src/psu.zap` there. A `-` in the name
is `_` in a `use`; an entry called `std` or `project` is ignored with [`project.manifest`]. Each project sees only the dependencies it names itself; in its files
`project` is that project. One directory is one project, whatever names lead to it. std is the same for all of them. A
dependency that is not there or no project is [`project.dependency`], and one that leads back to a project that needs it is
[`project.dependency_cycle`], both at its entry; a `use` of it adds no finding.

`radio = { git = "https://example.org/radio", tag = "v1.4" }` is a package from a Git repository, at the commit of a `tag`
or a `rev` (seven or more digits of a commit); there are no version ranges. `zap.lock/packages.toml` holds the commit and
the hash of the files of every dependency, direct or not. A build reads only what has the locked hash and never fetches:
[`deps.unlocked`] is a dependency the lock does not have as `zap.toml` asks for it, [`deps.missing`] one whose files are
neither in `vendor/` nor in the cache, [`deps.checksum`] one whose files are others, [`deps.conflict`] a repository two
projects need at different commits. A path dependency is read in place; that it is not as it was locked is
[`deps.changed`]. A path in a package from Git does not leave the package. [`deps.lock`] is a lock that cannot be read, and
[`deps.std`] says that std is another than the one locked with the dependencies.

*Packages.* `[package] kind` says what a project brings to those that depend on it: `library`, `wasm`, `translations`,
`parts`, or a list of them. Every declaration of every module of a package can be imported; `use radio::Antenna` is the
declaration `Antenna` of its root file (`[package] main`), or else its module `src/Antenna.zap`. The root file of a
`translations` package the project names is part of the program without a `use`.
### 4.2 Scopes

- A name is looked up in the innermost scope that has it: block, function parameters, module (its header parameters,
  ports, nets, `let`s, `out`s and those of all its facet files), file, listed imports, wildcard imports, the built-in
  names of 4.7. An inner name hides an outer one.
- Two declarations of one name in one scope are [`name.duplicate`] at the later one, except that a later `let` in code
  mode shadows an earlier one (8.7).
- A name that two wildcard imports bring is [`name.ambiguous`] where it is used; listing one of them in a `use` settles
  it.
- Kinds, meanings, dimensions and units have name spaces of their own: a meaning `I2C` and an interface `I2C` coexist. A
  name after `is` and `can` and in a meaning's header is a meaning.
- From outside an instance only its ports, parameters and outs are visible. Any other member is [`type.unknown_member`].
  Selectors of patches (8.10), selections of a context (10.4) and the arguments of facts whose type is a subject type
  (4.3) may also go through the `let`s of a child: `place(ch[3].r_fb, ..)`.
- File-level `let`s that depend on each other in a circle are [`elab.cycle`]. So are the `let`s and `out`s of a module whose
  values need each other; each is evaluated when another one needs it, wherever it stands.

### 4.3 Types

| Type | Values |
| --- | --- |
| `Bool`, `Int`, `String`, `Date` | discrete values; `Int` is a whole number of arbitrary size |
| a dimension: `Voltage`, `Ratio`, `Money` | a quantity: a range in the sense of 5.3 |
| `Range<T>` | the same as `T` for a dimension `T`; names the plain form |
| `Choice<T>` | one or more alternatives of a discrete `T`: `X7R \| C0G`, `10 \| 50` |
| `Option<T>` | `Some(x)` or `None`; an `x` converts to `Some(x)` |
| `[T; n]`, `[T]` | a positional collection; the length may be left out in a parameter or result |
| `{K: T}`, `{keys: T}` | a keyed collection; `K` an enum, `String`, `Int`, or a tuple of `Int`s |
| `(A, B)` | a tuple |
| `(A, B) -> R` | a function value |
| `Set<T>` | an unordered selection, written as a list, a query (9.7), `all`, one element, or set operations |
| a struct, enum, interface, connection kind | a value of it |
| a module name, `module(..)` | an instance; a module value (6.5) |
| `Prefer<T>`, `Pattern`, `Curve`, `Region`, `Solid`, `Sketch`, `Fragment` | opaque values made by functions |

*Subject types* name objects of the design. They accept paths and are what facts are about:

| Type | Accepts |
| --- | --- |
| `Instance` | an instance |
| `Conn` | a net, a port, a pin, a member net of an interface value |
| `Pin` | a pin of a part: a port (or member) of a `component` |
| `Subject` | any of these, an interface value, a collection, an `out` or parameter of an instance, or a fact bound with `let` |
| `Anchor` | a point: a `Point`, a pin (the centre of its pad), an instance (the centre of its courtyard), `x.center`, `x.origin`, the start, end or middle of a curve, an item of a track |
| `Directed` | a curve, a straight edge of a region, a track or a stretch of one |
| `Placeable` | an instance, a pin, a net (its copper), a region, an anchor, a directed entity, a meaning (every net that has it) |
| `FieldRef` | a field of a connection kind, from `n.fields` |
| `Fields<x>` | named arguments that are the fields of `x`'s connection kind, each a range of the field's type |

A value of a wrong type is [`type.mismatch`]; a quantity of a wrong dimension is [`units.mismatch`]. `type A = T` is an
alias. Generic structs, enums and functions take type parameters without bounds; arguments are inferred from the values.

### 4.4 Expected types and literal conversion

An expression is checked against the type its place expects. These conversions happen there and nowhere else:

| Written | Expected | Value |
| --- | --- | --- |
| a variant name or variant call | an enum | that variant; it is looked up in the enum before ordinary names, so `on: near`, `symbol: Resistor` need no import |
| `a \| b` of variants | an enum parameter | a `Choice` left to selection (phase 3) |
| `Int` literal | a `Ratio` | the number |
| `x` | `Option<T>` | `Some(x)` |
| `x` | `Set<T>` | the set of one element |
| `1`, `"A4"`, `[1, 10]` | `PadId` | the pads with these names |
| a string | `Text` | a text in the source language (section 15) |
| a string or variant key | a map's key type | the key |
| a port or member name | the key of a `{Pin: T}` or an element of `[Pin]` in a component's header | the component's own pin |
| `M(args)`, `M` | a module type | the module with these arguments bound (6.5) |
| a value | the `Fact` position of a statement | emission (8.8) |

A decimal without a unit is a `Ratio`, a whole number an `Int`. `Int * quantity` is a quantity; `Int / Int` is a `Ratio`.

### 4.5 Structs, enums, `if`, `match`

- `S { a: 1, b }` makes a struct; `b` alone is `b: b`. A field without a value and without a default is
  [`type.missing_field`], an unknown one [`type.unknown_field`]. `v with { a: 2 }` is a copy with other fields.
- A variant has no data (`Usb`), positional or named data (`Bench(12V)`, `pack(cells: 2)`; named data may have defaults)
  or a record (`Mains { v: 230V }`). Variants with a record may leave out fields with defaults.
- `if c then a else b` is an expression; both arms have one type.
- `match e { P => x, .. }` takes the first arm whose pattern fits. Patterns: `_`, a literal, a variant with sub-patterns,
  a struct with fields, a tuple, `a | b`, and a name that binds. `..` stands for the fields left out. Not covering every
  value is [`match.non_exhaustive`], an arm that cannot match [`match.unreachable`].
- `let S { a, b, .. } = x` and `let (a, b) = x` unpack; without `..` a missing member is [`type.missing_field`].

### 4.6 Collections

- `x[i]` is an element, `x[i..j]` the elements `i` to `j - 1` with the keys `0..j-i`, `x[*]` all elements (in selectors).
  An integer outside is [`collection.index_out_of_range`], a key that is not there [`collection.unknown_key`]; two equal
  keys of a key list are [`collection.duplicate_key`].
- `keys(x)` is the key set of a collection or a pattern, in order. `{["in", "out"]: T}` lists the keys, `{Enum: T}` has
  the variants, `{keys(p): T}` the keys of `p`.
- The key order is: integers by value, tuples element by element, enum variants by declaration, strings by bytes.
- Members: `len`, `map(f)`, `filter(f)`, `sum()`, `min()`, `max()`, `all(f)`, `any(f)`, `contains(x)`, `keys`, `values`.
  A member of the elements, read on the collection, is the collection of the members (`led.anode`). `+` appends lists; on
  sets `+`, `-` and `&` are union, difference and intersection.

### 4.7 Functions and built-in names

A `fn` has a body and is code mode (8.7). Arguments are positional or named; a parameter after a rest parameter is named.
`..xs: [T]` collects the remaining positional arguments, `..xs: {K: T}` and `..xs: Fields<x>` the remaining named ones. An
unknown name is [`elab.unknown_arg`], a missing argument [`elab.missing_arg`]; the data of a variant are arguments too, so
`datasheet` alone is no `datasheet(String)`. `f(x, ..)` may be written `x.f(..)` when `x` has no member `f`.

Built in: `min`, `max`, `abs`, `sqrt`, `exp`, `log10`, `sin`, `cos`, `floor`, `ceil`, `round`, `rem(a, b)` (the remainder
of whole numbers, with the sign of `b`), `same(a, b)` (5.5), `keys`; `Some`, `None`; `lower`, `higher`, `any`,
`toward`, `away_from`, `band`, `steps`, `linear`, `exp`, `asymptotic`, `step` (5.6); `index` (7.6), `self` (9.2, 9.7);
`nets`, `ports`, `instances`, `pins`, `tracks`, `all` (9.7).
`sqrt`, `exp`, `log10`, `sin` and `cos` give approximate bounds (5.4). `x.or(y)` on an `Option` is the value or `y`.

## 5. Units, ranges and exact numbers

### 5.1 Dimensions and units

```zap
dim Length                                   // a base dimension
dim Speed = Length / Time                    // a derived one
prefixes Small = { m: 1e-3, u: 1e-6 }
unit m: Length = 1 prefixes Small            // the coherent unit, with prefixes
unit mil: Length = 0.0000254                 // a scale
unit Ohm = Ω                                 // an alias, with the prefixes of the other
unit °C: Temperature = 1 offset 273.15       // an affine unit
unit dB: Ratio = log(per: 10, reference: 1)  // a logarithmic unit
unit EUR: Money = rate                       // a currency, scaled by the context
```

- A dimension is a vector of whole exponents over the base dimensions. Two names with the same vector are the same type.
  The angle is a base dimension with the degree as coherent unit, so quarter turns are exact.
- `+`, `-`, comparisons, `..`, `|`, `min` and `max` need equal dimensions; `*` and `/` add and subtract exponents; `^`
  needs a whole exponent. Otherwise [`units.mismatch`].
- *Affine units.* `25degC` is 298.15 K. A tolerance side and the difference of two values have no offset:
  `25degC ± 5degC` is `20degC .. 30degC`.
- *Logarithmic units.* `x dB` with `log(per: p, reference: r)` is `r * 10^(x / p)`. The bounds are approximate.
- *Money.* `USD` is the coherent unit. A unit with `= rate` takes its scale from `Context.rates`; without an entry its use
  is [`units.no_rate`].

### 5.2 Suffixes

For a suffix `s` the candidates are the units named `s` and the pairs of a prefix `p` and a unit `u` that accepts `p` with
`s = pu`. Exactly one candidate is the meaning; none is [`units.unknown`], more than one [`units.ambiguous`].

### 5.3 Ranges

Every quantity is a set of values with an optional nominal. The plain form is `Range { min, max, nominal }`; each part may
be left out.

| Sugar | Set | Nominal |
| --- | --- | --- |
| `10kΩ` | one point | `10kΩ` |
| `10kΩ ± 1%`, `5V ± 0.1V` | `n - t .. n + t` | `n` |
| `10kΩ +5% -10%`, `5V +0.2V -0.1V` | `n - minus .. n + plus` | `n` |
| `4.5V .. 5.5V` | the closed interval | none |
| `>= 100nF`, `<= 3A` | one-sided | none |
| `3.3V \| 5V` | a union | none |
| nothing stated, `Range {}` | every value | none |

`Range { nominal: 320mV }` is a value that is only *typical*: a datasheet names it and no limit. Its set is every value, so no
test holds with it ([`assert.undecided`]). It is shown, and a simulation runs with it (11.3).

- A tolerance side that is a `Ratio` is relative to the nominal, a side of the nominal's dimension absolute; around a
  `Ratio` every side is relative.
- `>= x` means at least every value of `x`, so its minimum is `x.max`; `<= x` has the maximum `x.min`.
- [`range.invalid`]: `a .. b` with `a > b`, or with an end that is no single value (`(1V .. 2V) .. 4V`; write
  `(1V .. 2V).min .. 4V`), a tolerance around such a value, a negative tolerance, a relative lower side of 100 % or more,
  a nominal outside the set.
- Arithmetic is interval arithmetic on the hull; a divisor whose set contains 0 gives every value. The nominal of a result
  is computed from the nominals where every operand has one.
- `x.min` and `x.max` are the bounds, `x.nominal` the nominal, `x.tol` the deviation relative to the nominal. The last two
  are [`range.no_nominal`] where there is none.

### 5.4 Exact numbers

A bound is *exact* (a rational with 128-bit numerator and denominator) or *approximate* (an interval of two floats,
rounded outward). Literals, unit scales and prefixes are exact; `+ - * /` and whole powers of exact values stay exact.
Roots, logarithms, exponentials, trigonometry, logarithmic units and `rad` are approximate, and so is an exact operation
that would overflow. Comparisons of exact bounds are exact: `5V ± 5%` lies in `<= 5.25V`, and `1V / 3 * 3` is `1V`.

A length becomes a whole number of nanometres only when geometry is constructed from it: to nearest, ties to even. No
other value is rounded to a grid. An exact length between two nanometres gives the hint [`geom.rounded`] at the argument;
an approximate one is rounded silently. Coordinates that geometry itself computes (a rotation by other than quarter turns,
a point on a curve, a solved sketch) are rounded once, when the result is made: to nearest, ties away from zero, so that
mirror images stay equal. Each point of a pattern is rounded on its own from the exact pitch: errors do not add up.

### 5.5 Three-valued tests

A test over sets `X` and `Y` holds, fails or is undecided:

| Test | Holds iff | Fails iff |
| --- | --- | --- |
| `x <= y` (`<`, `>=`, `>` alike) | `max X <= min Y` | `min X > max Y` |
| `x == y` | both are the same single point | `X ∩ Y` is empty |
| `x != y` | `X ∩ Y` is empty | both are the same single point |
| `x in y` | `X ⊆ Y` | `X ∩ Y` is empty |

`and`, `or`, `not` follow Kleene logic. On discrete values the tests are ordinary. `same(a, b)` is always decided: it
holds when both have the same set and the same nominal. `x is M + N` holds when a net has the meanings (9.2).

### 5.6 `prefer` and `because`

`e prefer p` adds a soft wish to a value, `e because "text"` a reason. Neither changes the set.

| `p`, a `Prefer<T>` | Best |
| --- | --- |
| `lower`, `higher` | the lowest or the highest value |
| a value `v`, or `toward(v)` | `v` |
| a range `r`, or `band(r)` | every value of `r` |
| `away_from(v)` | the farther from `v` the better, up to the nearer end of the must set |
| `steps([(v1, s1), ..])` | the score `s` of the greatest `v` that is not above the value |
| `(x) => score` | a pure function from a value to a `Ratio` |
| `any` | no wish; it overrides an inherited one |

A value that is a range is scored at its worst point. `lower`, `higher`, `toward`, `away_from` and `band`
take a shape as last positional argument and `weight:` (a `Ratio`, 1 without it):
`lower(asymptotic(10nA), weight: 3)`. The *score* of a value is between 0 and 1. Let `d` be its distance from the best
value and `D` the distance of the farther end of the must set (for an open end, ten times the best value's magnitude, or 1
in the coherent unit when that is 0). The shapes:

| Shape | Score |
| --- | --- |
| `linear` (the default) | `max(0, 1 - d / D)` |
| `exp(k)` | `2 ^ (-d / k)`: halved with every `k` |
| `asymptotic(k)` | `1 / (1 + d / k)`: below the knee `k` there is little left to gain |
| `step` | 1 at the best value, else 0 |

A wish outside the must set of its own statement is [`field.prefer_outside`] and is clipped to it. For one field the
innermost statement's wish wins; wishes for different fields add up with their weights (12.3 for relations).

## 6. Modules

### 6.1 The form of a module

```zap
/// Doc comment.
module LedBar(n: Int = 4, i_led: Current = 5mA ± 30%) title "LED bar" {
  port rail: Power                              // interface
  net mid                                       // nets
  let led: [Led; n] = Led(color: Red)           // content
  connect mid, rail.vcc                         // wiring
  assert n * i_led <= rail.current_max          // rules
  out i_total: Current = n * i_led              // results
}
```

The header reads `kind Name[: lang] (parameters) extends P for S -> [facets] through a -> b title t is M from w`, each part
optional and in this order, then `{ body }` or `= M with { .. }` (a derived module, 8.10). `-> [..]` narrows the facets of
the kind; `through a -> b` declares the way of a chain through the module (7.8).
The sections (interface, nets, content, wiring, rules, results) are the formatter's order, not grammar.

### 6.2 Kinds

`module`, `component` and `context` are kernel kinds; every other kind is declared with `kind`:

```zap
kind board: facets: [circuit, schematic, layout, body, doc], net: Net, designator_scope: print
```

| Property | Value | Default |
| --- | --- | --- |
| `facets` | the facets a module of the kind may produce: `circuit`, `schematic`, `layout`, `body`, `doc`, `model` | all |
| `children` | `any` or `none`: child instances other than module-typed arguments | `any` |
| `net` | the connection kind of a plain `net x` | `Net` of `std::electrical` in std's kinds, else none |
| `body` | `design`; `code` (8.7); `record(T)`, the entries are the fields of the struct `T`, or `record(T, N)`, with the fields of `N` as names in them; `table` (section 15) | `design` |
| `designator_scope` | the role whose default scope the kind is: `print`, `assembly` | none |
| `subject` | what `for S` may name: `medium`, `facet`, `module`, `stage`, `package`; without it the clause is not allowed, except on a `component`, where it names the part it can be bought for (10.5) | none |

- An unknown property is [`kind.property`], an unknown kind [`kind.unknown`], a statement or fact of a facet the kind or
  the `->` list excludes [`kind.facet`], an unknown facet name also [`kind.facet`], a statement the body mode does not
  take [`kind.body`], a wrong or missing subject [`kind.subject`].
- The kernel kinds: `module` is a block with every facet. `component` is a physical part: its ports are pins, it has one
  BOM line and one designator per instance, and a `let` of a child instance in it is [`kind.component_children`].
  `context` is section 10. The kernel gives them no `net`; std adds it with `kind module: net: Net`, the one property a
  declaration may add to a kernel kind.
- The kinds of std are in `std/kinds.zap`: `package`, `symbol` (section 14), `board`, `panel` (12.5, 10.3), `device`,
  `cabinet` (9.8), `check`, `test` (section 11), `quote` (10.4), `translations` (section 15). A project declares its own
  the same way.

### 6.3 Parameters

- A parameter is `name: Type = default`. A module's arguments are always named [`elab.positional_arg`], except the
  parameters of enum variants and functions. Unknown: [`elab.unknown_arg`].
- A parameter of a discrete type is a phase-1 value and needs an argument or a default [`elab.missing_arg`]. A quantity
  parameter without either stays open. In both cases the value is phase 1; a quantity parameter is also the initial must
  set of a field of the same name, which relations may narrow (8.2).
- A default is an expression over earlier parameters of the same header, file-level constants and functions. Reading
  anything of the surroundings or of the body is [`purity.outer_read`].
- `resolved p: T` reads the argument after settling, so that it may decide structure (8.1).
- `ambient p: T` is section 6.6. `key p: T` marks a parameter that joins the identity of a fact (8.8); only functions that
  return a fact have it. `..p` is a rest parameter (4.7).

### 6.4 Instances

`let x = M(args) { ports }` creates the child instance `x`; `let x: [M; n] = M(..) { .. }` one instance per key. The
initializer of a collection is evaluated per element with `index` as the key. The port block is section 7.1. An instance
exists only through a `let`: a module call anywhere else is [`elab.anonymous_instance`], except where a module value is
expected (6.5). `sealed let` protects the instance against patches from outside (8.10).

An instance has the members `x.<port>`, `x.<parameter>`, `x.<out>`, and for tools and facts `x.courtyard`, `x.center`,
`x.origin` (12.1).

### 6.5 Module values

A parameter of type `module(ports: [a: Net], params: [..], outs: [..], kind: k)` takes a module that has at least these
ports, parameters and outs, of this kind; otherwise [`kind.signature`]. `module` alone accepts any. The argument is a
module name or a call that binds some of its parameters (`Resistor(value: 1kΩ)`). In the body the parameter is called like
a module. `port ..inner` declares every port of the argument's module on this one. Signatures are checked per use.

### 6.6 Ambient parameters

An `ambient` parameter takes, in this order: the caller's argument; the innermost `with name: value` whose block (or, for
`with` without a block, whose body) contains the `let`, first in the instantiating module, then outward along the instance
tree; its default; else [`ambient.unbound`]. `with` creates no name in scope. A value of a wrong type is
[`type.mismatch`] at the `with`, and no further finding follows from it. The resolved value counts as an argument of the
instance. A `with` that no instance reads is allowed.

### 6.7 `extern`: WebAssembly modules

```zap
extern module Meander(f0: Frequency, path: Curve) -> [layout, body] from wasm("lib/antenna.wasm", sha256: "9f2c..") {
  port feed: Net
  out f_est: Frequency
}
extern fn e_series(value: Resistance, n: Int) -> Resistance from wasm("lib/series.wasm", sha256: "77aa..")
```

- The body of an `extern module` holds `port` and `out` declarations only [`kind.body`]. The path is relative to the
  file. The checksum is required [`elab.missing_arg`]; a file that is missing or has another checksum is
  [`wasm.missing`], reported at the first instance or call. `from kernel` is reserved for std [`extern.kernel`].
- *ABI, version 1.* The WebAssembly module is a core module for `wasm32-unknown-unknown`. It exports its memory as
  `memory`, `zap_abi_version: () -> i32` with the result 1, and one function `(len: i32) -> i32` per declaration, under
  the declared name. It may import exactly `zap_abi.read_input: (ptr: i32) -> ()`, which copies the `len` input bytes to
  `ptr`, and `zap_abi.write_output: (ptr: i32, len: i32) -> ()`, which the function calls once. Any other import, version
  or signature is [`wasm.import`]. The result 0 means that the output is the encoded value, 1 that it is a UTF-8 message:
  [`wasm.error`] at the instance or call. A trap, an exceeded limit or an output that does not decode is
  [`wasm.error`] too.
- *Encoding.* CBOR in the core deterministic encoding of RFC 8949. The input is the map of the parameters by name.
  `Bool`, `Int`, `String`: the CBOR types (`Int` beyond 64 bits as a bignum). An exact number: tag 30 `[num, den]`; an
  approximate one: `[lo, hi]` of two floats. A quantity, in coherent units: the list of its intervals, each `[min, max]`
  with `null` for an open end, and with a nominal the map `{"set": .., "nominal": ..}`. `Date`: the text. `None`: `null`.
  A list, tuple: an array. A keyed collection: an array of `[key, value]` in key order. A struct: a map by field name. A
  variant: its name as text, or `{name: data}` with data as a map (named) or array (positional). A `Point`: `[x, y]` in
  whole nanometres. A `Curve`: `{"start": P, "segments": [..], "closed": b}` with a segment `["l", end]` or `["a", end,
  center, ccw]`; the last segment of a closed one ends at `start`. A `Region`: the array of its closed outlines, each a
  `Curve`, outer ones counter-clockwise and holes clockwise. A `Solid`: `{"cuboid": [from, to]}`, `{"extrude": [region,
  z0, z1]}`, `{"prism": ["x" or "y", region, from, to]}` or a list of solids. Bytes in another encoding of the same value
  do not decode.
- *Result.* A function returns the encoded value of its result type. A module returns `{"outs": {name: value}, "facts":
  [{"fact": type, "name": let name or null, "fields": {..}}]}`. The facts must belong to the declared facets
  [`kind.facet`]; a `Conn` in a fact is the name of a port.
- *Limits.* Fuel and memory per call come from `[limits]` in `zap.toml`, are clamped by toolchain constants and are part
  of the inputs, so a design builds everywhere or nowhere. A call has no other access to its surroundings; its result is
  a function of the checksum, the input bytes and the limits.
  One unit of fuel is one WebAssembly instruction (those that only structure the code are free) or one byte copied, by
  the module or by the two imports. The module, the input and the output have fixed largest sizes. Threads,
  relaxed SIMD and 64-bit memories do not exist, and NaNs are canonical. How deep calls nest is counted in slots, not in
  bytes of a machine's stack: a call of a function of the module takes its parameters, its locals, the most operands it
  holds at once, and 8 more; 65536 slots are the most. What a module costs to compile is bounded by its code: per
  function `10 * instructions + blocks * (locals + blocks / 10)` is at most 20 million, for the module 100 million.
  A call that a machine cancels, or cannot run, has no result: [`wasm.host`] says so, nothing keeps it, and the next
  build tries again.
- *Trust.* A module runs only if a person accepted its checksum. `[trust]` in `zap.toml` maps the path of each accepted
  file to its SHA-256; it is part of the inputs, so everybody builds with the same modules. Any other module is
  [`wasm.untrusted`] at the instance or call. Then no output is made from the design. A tool may let one person accept
  a module on their machine for a preview: such a design has the finding [`wasm.personal`], and nothing is exported from
  it. No tool lets a program or an agent accept a module. `zap.lock` records the checksums of the modules in
  `[modules]`.

## 7. Connecting

### 7.1 Ports, nets, port blocks

- `port p: T` declares a connection point of the module's interface, `net n` one inside it. `T` is a connection kind, an
  interface, or a collection of either. A `net` without a type has the default connection kind of the module's kind
  (6.2); a kind without one needs the type. Ports have no direction.
- `is M` states meanings, `can [..]` offers for pin assignment (9.5), `title` a label (section 15). On a collection they
  hold for every element.
- The record after a type or net narrows fields and lists members: `net v3 is Supply { voltage: 3.3V ± 3%, r.a }`. An
  entry with a colon names a field of the connection kind [`type.unknown_member`], an entry without one is a connection
  point that joins the net. A port's record holds fields only.
- A *port block* `{ a: x, io[0]: y, i2c: { sda: s, _: nc }, _: nc }` after a module call connects the instance's ports:
  each entry is `connect x.a, x`. A key is a port, an element of a port collection, or a port with a nested block for the
  members of its interface.

### 7.2 `connect`

`connect a, b, ..` states that all operands are the same net. It is symmetric, and two or more operands are required
[`syntax.unexpected_token`]. `connect a -> r -> b` is a chain (7.8). Port blocks, net bodies and `connect` say the same
thing; a design may use any of them.

- Two nets of one connection kind become one net with one set of fields; `across` fields are thereby equal.
- Two values of one interface connect member by member and field by field; an optional member that one side lacks stays
  unconnected on the other.
- Collections follow 7.6. Anything else is [`connect.kind_mismatch`].

There is no implicit connection. A net named `gnd` connects to nothing by its name.

### 7.3 Nets and their names

A net is a class of connected points, identified by the pins it joins. Its *name* is the path of the point declared in the
scope nearest to the root (nets, ports of the root or of an instance, members of interface values); of several, the first
in path order (16.1). Names are derived and never identify a net.

In each module that has children, the module's own nets, ports and members of its own interface values that end up in one
net must be linked by `connect` statements, net bodies or interface values that name them directly. If not, the group that
comes later in path order gets [`net.merged`] at its first declaration. A direct `connect a, b` declares the merge.

### 7.4 Exhaustive matching

Every port of every child instance is accounted for by the module that contains it.

- A port, or a member of an interface port, is matched by a statement of the module that connects it, by a pin assignment
  (9.5), or by `nc`. `_: nc` in a port block marks every port of the instance that nothing else in the module connects.
  An unmatched port is [`connect.unmatched`] at the `let`, one finding per instance that lists the ports.
- A port marked `nc` that is connected elsewhere is [`connect.nc_connected`].
- `_: nc` that covers a pin with the meaning `Supply` or `Return` of its medium (7.7) is [`connect.rest_hides`].
- A module that has an instance of itself, directly or over other modules, is [`elab.cycle`], also under a condition that
  would end it. Something that repeats is a collection.
- A port of the module itself must reach a pin or a conductor (9.8) inside or be declared `port x: Net = nc`, else [`connect.port_unused`]. The
  root is not exempt; a `component` is, since its ports are the pins.
- `nc` occurs in port blocks and after a port's `=` only. An instance without ports needs no block, and `M() {}` is `M()`.
- The check runs on the module's own statements, before its transforms (8.11), and does not depend on where a matching
  statement stands.

### 7.5 Interfaces

```zap
interface Swd {
  net swdio is Swd.swdio
  net swclk is Swd.swclk
  net nreset: Option<Net> is Reset
}
```

- An interface bundles nets, nested interfaces, collections and fields. One that contains itself is [`elab.cycle`]. Relations in its body relate its fields to the
  fields of its members and hold for every value.
- `let bus = I2C { sda: a, speed: 100kHz }` makes a value: the entries connect members and narrow fields; members left out
  are new nets. A pack is the initializer of a `let`; its path is the name, and without one it is [`elab.anonymous_instance`].
  One that is written where it is connected, in a port block or in a `connect`, only joins: its members have no name of their
  own, and the nets have those of what it is given.
- Parameters are given in the type or the pack: `port spi: SPI(n_cs: 2)`, `SPI(n_cs: 2) {}`. An unknown one is
  [`elab.unknown_arg`]. Two values connect only if their parameters are equal, else [`connect.kind_mismatch`].
- An optional member (`Option<Net>`) is absent unless the pack connects it or the type's record says `{ nreset: Some }`.
  An absent member needs no matching.
- `let I2C { sda, scl, .. } = bus` binds names to the members and creates nothing.

### 7.6 Broadcasting

One rule holds for port blocks, `connect`, chains (7.8), fact calls and calls of functions that return facts: *where one
element is expected and a collection stands, the statement applies once per key.*

- A collection has a key set (4.6): `0..n` for `[T; n]`, a list literal, `axis`, `along` and `polar`; tuples for `grid`
  and `product`; the declared keys otherwise.
- An operand *broadcasts* when it is a collection of `T` and its place expects one `T`. A place that expects a collection,
  a `Set` or a `Subject` takes it whole. In a port block the ports of a collection `let` broadcast over the collection's
  keys.
- The places of a fact call are its arguments and, where an argument is itself the call of a meaning or of a variant, the
  arguments of that call, to any depth: `purpose(r, PullDown(r.a))` with a collection `r` is one purpose per key, each
  with the element of `r` and the net of the same element. Every other expression gives a collection only as 4.6 says;
  `.map(..)` makes one.
- All broadcasting operands of one fact call, and collections that a connection joins with each other, have equal key
  sets, else [`type.broadcast_keys`]. The statement then applies once per key, with each collection replaced by its
  element and every scalar unchanged. So a scalar connected to a collection joins every element.
- A map literal takes the key type of the collection it stands beside: in the port block of a keyed collection that
  collection, in `connect` the first operand that is a keyed collection, in a fact call the first argument before it that
  broadcasts. `{ b: { Left: x, Right: y } }` gives the port `b` of each element its entry, which may be anything that
  stands after a port, `nc` and a nested block too. Its keys are exactly those of the collection, else
  [`type.broadcast_keys`]. For a port of an interface, `{ .. }` with the name of a member in it, or with `_: nc`, is the
  block of its members (7.1) and no map.
- An operator does not broadcast. A comparison with a collection is [`type.mismatch`]; `r.all((x) => x.value >= v)` and
  `r.any(..)` compare the elements.
- A `Set` given where one element is expected broadcasts over its elements; it matches no other collection.
- Positional and keyed collections never match each other, even when their keys look alike.
- In the initializer and port block of a collection `let`, `index` is the key. Elsewhere `index` is
  [`name.unresolved`].

### 7.7 Connection kinds

```zap
connection Net: electrical {
  across voltage: Voltage
  through current: Current
  field impedance: Impedance
}
```

The word after the colon names the *medium* (what `check X for electrical` refers to). Each net of the kind carries the
fields: an `across` quantity is one value for all points of a net; the stated `through` amounts of the points add up; a
`field` is a property of the net as a whole. The kernel uses the difference only to combine what `provide` and `require`
state (9.3). A field with `= f()`, `f` an `extern fn` of the kernel, is a result of phase 4: it may be required and
asserted, but not stated by relations [`phase.too_late`].

A file that declares a connection kind may declare the meanings `Supply` and `Return` beside it: they say which pins feed
a part in this medium (7.4).

### 7.8 Chains

```zap
connect vin -> r_led -> led -> gnd                      // r_led.a on vin, r_led.b on led.anode, led.cathode on gnd
connect sense -> r_in -> adc -> c_in -> gnd             // `adc` is a net in the middle
connect vout -> r_z -> (z.cathode, z.anode) -> gnd      // against the declared way
```

`connect e0 -> e1 -> .. -> en` is a series connection. It means the `connect` statements one would write: for every `->`,
what leaves the link on its left is connected with what enters the link on its right. It says nothing else, so the netlist
is that of the statements. The operands are:

- *A connection point*: a net, a port, a pin or an interface value. In the middle it is entered and left at itself, so
  both neighbours are on it. The first and the last operand are points; a part there is [`connect.chain_end`].
- *A part*, an instance of any module, in the middle. The chain enters it by one port and leaves it by another, its *way
  through*: the one that the header declares, `through anode -> cathode`; or, without a declaration, from `a` to `b` where
  the module has exactly these two ports and neither is a collection. These are the names of the ends of a part that has no
  direction. Any other module has no way, and the chain is [`connect.no_way`] at the operand, which names the ports. Which end of a polarized
  part comes first is thus declared by the part or written in the chain; it does not follow from the order of the `port`
  statements. A derived module has the way of its base unless it declares one.
- *A pair* `(x, y)` of points, in the middle: entered at `x`, left at `y`. It takes a part against its way, or gives a way
  through one that declares none, `(q.drain, q.source)`.

The names of `through` are two different ports of the module [`name.unresolved`] [`type.mismatch`]. They may be ports of
an interface: `connect usb -> ldo -> rail` goes through a regulator with `through input -> output` and joins whole `Power`
values. A replaced part (8.10) keeps its connections at the ports of the same names, whatever the way of the new module.

Each `->` follows 7.6 by itself: with `r` and `led` of four elements, `connect vcc -> r -> led -> gnd` is four strands
between two nets, and a single resistor before four LEDs joins all their anodes. Ports a chain does not go through are
matched elsewhere (7.4).

`->` is no operator and binds weaker than all of them. A statement is a list with `,` or a chain with `->`, not both
[`syntax.unexpected_token`]. The arrow has this one spelling. The order in a chain is the reading order of a person; it
has no meaning for the direction of a current or a signal.

*Tools.* A chain is a way to write text. The operations that connect two points write `connect a, b` and never a chain, and
no tool rewrites one form into the other. An operation that takes a connection or a part out of a chain leaves the rest
of it: the pieces on both sides stay statements, each with the port that is still joined at its open end. The formatter
keeps the line ends of a chain and puts it with the other `connect` statements. An imported netlist has no order, so the
KiCad import writes port blocks.

## 8. Elaboration

### 8.1 Phases

| Phase | Known | May decide |
| --- | --- | --- |
| 1 Parameters | literals, arguments, imported files, `index` | structure: instances, keys, lengths, connections, guards with structure |
| 2 Fields | must sets after settling | findings, values of fields, guards without structure |
| 3 Selection | chosen parts, choices left open (`X7R \| C0G`) | footprints |
| 4 Geometry | solved sketches, poses, routes | constructed copper, findings |
| 5 Analysis | extracted and simulated values | findings |

An expression has the latest phase of what it reads. A value of a later phase where an earlier one is needed is
[`phase.too_late`] at the expression. Structure needs phase 1: lengths, keys, indices, discrete arguments, `match` with
structure in its arms, the condition of a `when` with structure, the arms of an `if` that decide one of these.

A `resolved` parameter is the way back: its argument may be phase 2. The compiler elaborates with the open value, settles,
elaborates again with the value found, and repeats until no `resolved` value changes. After 8 rounds without that it is
[`phase.unsettled`] at the `let` of the instance whose value changed last (the first in path order).

### 8.2 Fields

A *field* is a quantity of a net, an interface value or an instance: the fields of a connection kind, `field` of an
interface, quantity parameters and `out`s. Each has a *must* set, a wish (5.6) and an origin (which statement, with what
reason). These narrow the must set, each by intersection:

- a relation, a record entry, an argument (also of an open parameter) and an `out`'s initializer;
- connecting two nets or interface values, which makes their fields one;
- the implications of a meaning (9.2).

An `out x: T = e` is a field of the instance that users read; `e` is a must bound, and relations outside may narrow it
further. A field that becomes empty is [`field.empty`]. Its span is the statement of the conflicting pair that is written
in the scope nearest to the root, on a tie the later one; labels show the other statement and the derivation. An empty
field takes no further part.

`require` and `provide` (9.3) never narrow. An argument that contradicts a must bound of the module is [`field.empty`] at
the argument.

### 8.3 Relations

`x = e` and `x in e` narrow. `=` narrows both sides, `in` the left side only. The left side is a field path; `e` consists
of fields, constants, `+ - * /`, whole powers, unary `-`, `min`, `max`, `abs`, `.min`, `.max` and `.nominal`. Another
operation is allowed when `e` reads no field, else [`type.mismatch`].

Every operation narrows forward (the result from the operands) and backward (each operand from the result and the others)
and may only remove values that occur in no solution. `x.min`, `x.max` and `x.nominal` are read as constants once the rest
has settled and narrow nothing backward; settling repeats until these constants stop changing, at most 16 times, and the
last bounds are kept with [`settle.unconverged`].

### 8.4 Settling

1. The graph of fields and relations is split into strongly connected components, processed in dependency order. A field
   outside a cycle is narrowed once per relation.
2. In a component, passes over its relations in path order repeat until nothing changes, at most 64 passes. The number is
   a constant of the language version.
3. After every 8 passes over a component that still changes, the cycle solver takes over: it computes the exact fixpoint of
   its linear relations with rational numbers, and the passes go on from there. A cycle that narrows without end has no
   solution and is [`field.empty`].
4. Relations that are not linear enter the cycle solver as linear bounds that enclose them for the values their fields have
   at that moment (the envelopes of McCormick for products, chord and tangent for reciprocals), drawn anew at every call.
   So no solution is lost, but the end may be reached only in the limit.
5. A component that still changes after 64 passes keeps the bounds reached, which are sound, and is
   [`settle.unconverged`] at the relation of the cycle that comes first in the source. This happens to linear relations
   only where a number on the way does not fit 128 bits.

No bound is ever rounded to make settling stop.

### 8.5 `assert`

`assert c` checks after settling and never narrows. False is [`assert.failed`], neither true nor false
[`assert.undecided`]. That names the fields that nothing bounds, each with its part and why it is open: it is only typical
(5.3), nothing states it, or a part only provides it (9.3). Where all are bounded it names their ranges. `assert c because
"text"` gives the finding its reason. A condition that reads a later phase is checked when that phase has run; until then it is
silent. An undecided assert is a condition for selection: a part under which it fails is not chosen, and parts that decide it
only together are chosen together (10.5).
A finding of an assert that std states is at the `let` of the project's own text that placed the part, with a label at the
statement.

### 8.6 `when` and `match`

- `when c { .. }` applies its statements while `c` holds. If the block has structure (a `let` of an instance, a `net`, a
  connection), `c` must be phase 1. Otherwise it is evaluated on the settled sets of the statements outside phase-2
  guards; one that is neither true nor false is [`guard.undecided`], and its block does not apply. Queries in `c` read the
  same design: no fact and no bound of a phase-2 guard counts, not even of one that holds. So the order of guards does not
  matter, and none can switch another. A condition that asks for a value of phase 3 or later (a width the router finds, a
  chosen part) is [`guard.undecided`] too: its block could change what that phase starts from.
- Names declared in a guard are visible outside under the same guard's condition only; elsewhere they are
  [`name.unresolved`].
- `match e { P => { .. } }` as a statement applies the block of the first matching arm; `e` is phase 1. Arms may declare
  the same name.

### 8.7 Code mode

The bodies of `fn` and `gen` and of kinds with `body: code` are code mode: statements that run in order at elaboration.

- Statements: `let` (a later one of the same name shadows), `let x[i, ..] = M(..) { .. }`, which creates the instance
  `x[i, ..]`, `for p in xs, q in ys where c { .. }` over ranges `a..b` and collections, `if c { .. } else { .. }`,
  `match`, and every statement of a module body except `port`, `out`, `net` and patches.
- The last line of a `fn` is its result, of the declared type [`type.mismatch`]; another expression without effect is
  [`stmt.no_effect`]. A `fn` with the result `Fragment` returns what its statements build: instances, connections, facts.
  A lambda is `(x) => e` or `(x) => { .. }` and may read the names around it.
- A fragment `f` has `f + g`, `f.replace(T, (x) => ..)` and `f.insert_series(ports where .., M(..))` (8.11). A call that
  returns one as a module statement adds it to the module; its instances get paths there.
- Not in the language: recursion, also through function values [`eval.recursion`], assignment, exceptions, input and
  output, parsing of strings.
- Every evaluation counts steps (a call, a loop turn, an instance) against a budget: the design as a whole has 1 000 000,
  and each check over it (11.1) as many again. Beyond it is [`eval.budget`] at the loop or call that was running.
  `steps` in `[limits]` of `zap.toml` lowers or raises the budget, to 100 000 000 at most.
- Two objects at one path are [`gen.duplicate_path`].

### 8.8 Facts

A *fact* is a value of a struct declared with `fact(facet) struct`. The facet is `circuit`, `schematic`, `layout`, `body`,
`doc`, `model`, or `any`. Tools and checks query facts by type.

*Emission.* A fact becomes part of the design in two places: a call statement in a module body emits every fact in its
value, and a module-body `let` emits every fact in the bound value. Nothing else emits; naming a bound fact again does not
emit it twice. A `fn` returns facts, the statement that calls it emits them. A guard or arm that does not apply emits
nothing.

*Identity.* A fact is named by the instance whose body emits it and its *site*:

| Emitted by | Site | In text |
| --- | --- | --- |
| `let gnd_top = zone(..)` | the name | `#gnd_top` |
| `place(r_fb, ..)` | function and first argument, if that is written as a path | `#place@r_fb` |
| `align([a, b], ..)` | function and the paths of the list | `#align@[a, b]` |
| `waive("code", ..)` | function and the string | `#waive@"code"` |
| `near(c, u1.vdd)` | also the arguments of `key` parameters | `#near@c(b: u1.vdd)` |
| `keepout(rect(..))` | the function alone | `#keepout` |

`ch[3]#place@r_fb` names a fact of the instance `ch[3]`. For a rest parameter marked `key` the names of the given arguments
count, not their values. The key arguments may be left out where one fact matches without them. Sites are separate per
facet: `place(r, ..)` in the layout file and in the schematic file are two facts. Where a selector could mean both, the
facet stands before the name: `ch[3]#schematic::place@r_fb`. A statement that broadcasts has one site per element. Two
unbound facts with one site in one instance are [`fact.duplicate`] at the later; a `let` gives one of them a name.

*Conjunction.* All facts about one subject hold together, whoever states them:

| Facts | Together | Conflict |
| --- | --- | --- |
| requirements, provisions | 9.3 | 9.6 |
| relations | all bounds hold, wishes add up | hard bounds of one kind and pair with an empty intersection |
| poses, outline, body mounts | each stated component must agree | two values for one component |
| designations | one text per part and role | two texts |
| others | all apply | none |

A conflict is [`fact.conflict`] at the fact of the deeper instance, on equal depth at the later identity, with a label at
the other. An outer fact never replaces an inner one silently; `override c#place@t { at: .. }` does (8.10).

A project declares its own fact types in the same way.

### 8.9 Facets and their files

A module is written in up to one file per facet: `x.zap` and `x.sch.zap`, `x.pcb.zap`, `x.mech.zap`, `x.doc.zap`.

| File | Facet | Implied `use .. ::*` |
| --- | --- | --- |
| `x.zap` | `circuit`, facts of facet `any`, declarations | `std::kinds` |
| `x.sch.zap` | `schematic` | `std::schematic`, and the common ones |
| `x.mech.zap` | `body` | `std::mech`, and the common ones |
| `x.doc.zap` | `doc` | `std::doc`, and the common ones |

The common ones are `std::relations`, `std::geometry`, `std::layers` and `std::units`.

- A facet file belongs to one module of `x.zap`: the one named like the file (`led_bar` and `LedBar`), else `Main`, else
  the only one; otherwise [`facet.no_module`] at its first statement. Its statements stand in that module's body. It sees
  the module's names and `x.zap`'s imports, and its `let`s live in the module's scope [`name.duplicate`].
- It holds `use`, values, facts of its facet or of `any`, `when`, `match` and `gen` over them. An instance, net,
  connection or patch in it, and a fact of another facet in any file, is [`facet.file`].
- A module whose kind has no `circuit` facet is written in one file, and the implied imports of its facets hold there.
- What a module does not state is supplied by tools: a generated block symbol, unplaced parts, an ideal model.

### 8.10 Patches

A *patch* is a selector and an operation, stated in a scope (a module body, a derived module, a context) and applying to
that scope's instance and everything below.

| Operation | Form |
| --- | --- |
| default | `default Resistor(tolerance: <= 1%) where value >= 1kΩ` |
| set | `override ch[1].r_fb { value: 12kΩ }`, `override c#place@t { at: (2mm, 0mm) }` |
| replace | `override ch[0].led = Diode(v_rrm: 50V)` |
| fit | `override ch[*].led { fitted: false }` |
| disconnect | `override disconnect(t1.p, t2.p)` |
| transform | `transform Capacitor: (c) => ..` (8.11) |

*Selectors* are queries (9.7): `T where c` (instances of `T` and of modules derived from it), `instances where c`,
`nets where c`, `ports where c`, a path with `[*]` or `[i..j]`, a fact's identity, `all`. A path or identity that names
nothing is [`patch.no_target`]; a query may match nothing.

*Order.* The value of one parameter of one instance is the first of these that exists:

1. an `override`; of several, that of the outermost scope (a context is outermost);
2. the argument in the `let`, or the preset of a derived module;
3. a matching `default`; of several, that of the outermost scope;
4. the default in the module's header.

The value replaces what stands below it. It does not replace must bounds of the design: relations and `out`s still hold,
and an empty result is [`field.empty`] at the patch.

- *Defaults* have selectors over phase-1 values of the instance without the parameter being set. Two in one scope that set
  one parameter of one instance are [`default.ambiguous`]. A default does not reach through a `sealed let` and says nothing.
    `default Symbol(style: ..)` names no module but the standard symbols (14.3); it takes no `where`.
- *Set.* An unknown parameter is [`elab.unknown_arg`]. Two overrides of one parameter in one scope are
  [`override.duplicate`]. An `out` cannot be set [`override.out`]. On a fact, the named fields are replaced and the others
  stay. `fitted` is a parameter every instance has (10.2).
- *Replace.* The new module needs every port of the old one [`override.ports`]; the connections stay, the arguments of the
  `let` go. The other patches then apply to the new module.
- *Disconnect* takes the connection that joins the two points directly, or [`patch.no_target`]. It is always reported,
  [`override.disconnect`], and what it leaves open is not [`connect.unmatched`].
- *Sealed.* A patch of a `sealed let` or anything below it from outside its module is [`sealed.patch`], unless a waiver
  names it (11.2).
- *Guards.* A patch in a `when` is structure: its condition is phase 1. If the condition needed an instance that the patch
  reaches, that is [`elab.cycle`] at the patch.
- *Derived modules.* `module B = A with { p: v, r.q: w, s = M(..) }` is `A` with presets for its parameters and patches of
  its inside. `B` has the kind of `A`; the declaration names that kind or `module`, else [`kind.signature`].
  A caller's argument for a preset parameter is [`param.preset`].

### 8.11 `transform`

`transform S: f` replaces each match of `S` in the elaborated content of the scope by `f(match)`. For instances, `f` gets
the instance and returns an instance (`c with { v_rated: .. }`), a module call, or a fragment; the statement `ic` alone
keeps the original in a fragment. `transform all: f` passes the scope's whole fragment through `f`.

- Transforms run after the scope is elaborated and patched: inner scopes first, in one scope *in source order*. This is
  the only order in the language. Two transforms of one scope with common matches are [`transform.overlap`] at the later.
- `f` must be a function from the match to one of these [`type.mismatch`].
- Connections of a replaced instance go to the ports of the same name. A connected port without a successor, or a new port
  that nothing matches, is [`transform.unmatched`] at the transform.
- `f.replace(T, g)` applies `g` to every instance of `T` in a fragment. `f.insert_series(ps, M(..))` cuts the net at each
  port in `ps` and joins the two sides by an instance of `M` with exactly two ports.
- A created object has the path of the match, `#`, the function's name and its own name: `u#decouple.c["vdd"]`. A lambda
  has the name `lambda`.
- Sealed instances are not changed [`sealed.patch`].

### 8.12 `moved`

`moved old -> new` in a module body says that an object changed its path. Statements, facet files, waivers, patches and
the lock that still use the old path, or a path below it, are read with the new one; of several moves the longest old path
wins. `new` must exist and `old` must not [`moved.invalid`]. A move that nothing uses is [`moved.stale`].

## 9. Electrical design

Everything in this section is declared in `std::electrical` and `std::design` except the forms `meaning`, `is`, `can`,
`exclusive` and `pairs` and the query syntax, which are kernel.

### 9.1 Nets

`connection Net: electrical` has the fields `voltage` (`across`), `current` (`through`), `current_peak`, `protection` (what the fuse, breaker or limited supply before the net lets through for long), `frequency`,
`rise_time` and `impedance`, and the quantities of the routed copper `width`, `length`, `vias` and `skew`, which are known
in phase 4 and may be required but not stated by relations [`phase.too_late`].

### 9.2 Meanings

```zap
meaning Audio: Analog { self.frequency in 20Hz .. 20kHz }
meaning UART { tx: Digital, rx: Digital, pairs tx <-> rx }
meaning PullUp(of: Net) { near(self, of, prefer: lower) }
meaning HighSpeed = nets where rise_time <= 1ns
exclusive [Signal, Supply, Return, Shield, Earth]
```

- `is A + B` states meanings on a net, port, interface member or module. A net has every meaning stated on one of its
  points or on an interface value or collection that contains it, and every meaning these imply (after the colon). A
  meaning on a module header holds for each instance.
- The body holds relations and facts over `self`, the subject, and the parameters. They apply to every subject that has
  the meaning, with the meaning as origin. A field that the subject's connection kind lacks is [`type.unknown_member`]
  at the statement.
- `m: A { .. }` declares a member, used as `M.m`. `M(1).m` is the member of a numbered instance; the number is an `Int`
  literal, and only a meaning without parameters takes one.
- `exclusive` families: two meanings of one family on one net are [`meaning.exclusive`] at the later statement. The same
  holds for the nets that conductors join (9.8): the finding is at the `let` of the conductor that joins them.
- `pairs a <-> b`: a net with two or more pins that are `M.a` and none that is `M.b` is [`meaning.pairing`] at the `let`
  of the second pin's part. The nets that conductors join count as one.
- *Derived* meanings: `= nets where c` holds for a net when `c` holds on its settled fields. The condition reads fields and
  stated meanings, not other derived meanings [`elab.cycle`]. A derived meaning implies nothing and has no body.
- A name that is no meaning is [`meaning.unknown`]. A meaning with parameters is a purpose (9.4) and not used after `is`,
  except as the name alone (`is PullUp`: the net is pulled up inside this part).

### 9.3 `require`, `provide`, `unavailable`

- `require(p, voltage: 3V .. 3.6V, level: operating, because: "ds 6.3")` states what the consumer at `p` needs of its
  net, `level: abs_max` what damages it. `provide(p, voltage: 5V ± 5%, current: <= 1A)` states what a source holds or can
  deliver. Neither narrows a field. The named arguments are the fields of the net [`elab.unknown_arg`].
- `unavailable(p, because: ..)` says that the pin must not be connected.
- A value may read other fields; it is evaluated on the settled sets.
- For one net and field: the *required* sets intersect; the *provided* set is the union over its sources. `through`
  quantities add up instead. Without a provider, the must set of the net counts as provided when it is bounded on both
  sides. `provided` and `requirements` (11.1) read them.
- A parameter `at: Conn` of `require` and `provide` that receives a query or list gives one fact per net.

### 9.4 Purposes and obligations

`purpose(part, PullUp(bus))` says what a part is for. The arguments are matched to the meaning's parameters by position or
name. The purpose holds when the part touches the net of every argument and, for `PullUp`, has another pin on a `Supply`
net, for `PullDown`, `Decoupling` and `Bulk` on a `Return` net; otherwise [`erc.purpose`]. Its body's relations apply with
`self` as the part.

`needs(self, PullUp)` in a meaning is an *obligation* of every net with the meaning that joins two or more pins. It is met
by a purpose of that meaning that holds and has an argument on the net, or by the meaning on a pin of the net. A net that
reaches a port of the root is not checked. A part that only looks right (a resistor to `Supply` for `PullUp` or to `Return`
for `PullDown`, a capacitor to `Return` for `Decoupling`) gives [`erc.obligation_implicit`] with the `purpose` call as
fix, added after the `let` of the part where its module has a name for the net; nothing gives [`erc.obligation`]. For a
meaning of a project only a stated purpose or meaning counts.

### 9.5 Pin assignment

- `port p0: Net can [I2C(0).sda, Gpio]` lists what a pin may become. It states no meaning by itself.
- `let bus = assign(mcu, I2C)` gives a value of the interface whose members are joined to pins of `mcu` that offer the
  member's meaning, all from one numbered instance. Each pin serves one member. The assignment is a solver result, pinned
  in the lock, and counts as a connection (7.4); the pin takes the meaning.
- `pin(bus.sda, mcu.p2)` fixes one member. A pin that does not offer it is [`assign.not_offered`]; no possible assignment is
  [`assign.unsatisfiable`] at the `let`.
- Without a pinned result the solver takes the assignment that is first in this order: fewest offers lost for the other
  requests of the module, then lowest instance number, then path order of the pins.
- `assign` stands only as the whole initializer of a `let` [`elab.anonymous_instance`].

*Swap groups.* `swappable(group)` says that each member of `group` does the job of any other: the amplifiers of a package
(`swappable(ch)` in its component), pins of a connector (`swappable(j.pin)` in the design that chose their order). The members
are pins or ports of one part with the same pins, else [`type.mismatch`]; a collection stands for its elements. Nothing swaps by
itself and nothing is pinned. From the places of the parts the query `swaps` proposes which members should trade their nets,
where that makes the connections shorter; a net with a pour does not count, and the copies of a module count together. The
operation `swap_pins` accepts one: the port block of the instance trades the two values, and a statement of the module that
names one member names the other. A swap that the source does not state member by member is refused.
### 9.6 Electrical rules

The rules are `check` modules of `std::electrical` and run on every context. A finding about a pin is at the `let` of the
outermost instance that contains its part. The nets that conductors join (9.8) are judged together, with one finding for
all of them: what a cable brings from another board counts. Parts that are not fitted (10.2) require, provide and meet
nothing.

| Code | Finding |
| --- | --- |
| `erc.range` | the provided set of a net's field is not within an `operating` requirement |
| `erc.abs_max` | it is not within an `abs_max` requirement |
| `erc.overload` | the currents drawn (`require(current:)`) exceed what the sources deliver |
| `erc.unavailable` | an unavailable pin is on a net with another pin or a root port |
| `erc.driver_conflict` | two pins with `Output`, or one with `Output` and one with `OpenDrain`, on one net |
| `erc.no_driver` | a net with `Input` pins and no `Output`, `OpenDrain` or `Gpio` pin, source, root port, `Supply` or `Return` |
| `erc.multiple_sources` | two sources state different voltages for one net |
| `erc.purpose`, `erc.obligation`, `erc.obligation_implicit` | 9.4 |
| `erc.no_return` | a part has a `Supply` pin and no pin on a `Return` net |
| `erc.ground_island` | `Return` nets with two or more parts each that no part joins; at every group but the one with most pins |
| `erc.domain_crossing` | a net other than a supply, return or earth joins parts whose supplies carry disjoint voltages, and no part on it has both supplies |

### 9.7 Queries

A query is a value of type `Set<T>` and may be named with `let`:

| Query | Elements |
| --- | --- |
| `nets`, `ports`, `instances`, `pins` | those of the scope and below |
| `tracks` | the `track` facts of the scope and below whose guards hold; their solved shape is phase 4 |
| `all` | every element of the expected type in the scope and below: instances, nets, pins, facts of one type; for `Subject` the instances and nets. Where no type is expected, an `assert` over it is [`assert.undecided`] |
| `Resistor`, any module name | its instances, also of modules derived from it |
| `pins of x`, `ports of x`, `nets of x` | those of an instance |
| `q where c` | the elements for which `c` holds |

*Naming a set.* Wherever a set of instances, nets, ports or subjects is asked for (a parameter `Set<T>`, `parts:` of a stage,
the target of an `override`, a side of `+`, `-` or `&` beside one that names such objects), it is named in the same ways:

- a query, a module name (its instances) or one object;
- a list or map of such, at any depth: a set has no order and no keys;
- a collection or a member of it without a key, which is that of every element: `ch.c_amp` is `ch[0].c_amp`, `ch[1].c_amp`, ..;
- `a + b`, `a - b` and `a & b`, also of different modules: `PinHeader + PinHeader2`. A set of parts and a set of nets have
  nothing in common: `-` and `&` of the two are [`type.mismatch`].

A `let` keeps such a set under a name. In the body of a context the names are those of the root (10.1); a `let` of the file
stands outside of every context and knows none of them [`name.unresolved`].
In `c`, the members of the element are names (`where value >= 5kΩ`), `self` is the element, and `is M` without a left side
tests it. An unknown member is [`name.unresolved`]. `where` on anything that is no set is [`type.mismatch`]. An undecided
condition does not select. A query over fields, nets, meanings or facts is phase 2, one over instances, their ports and
pins, their parameters and module types phase 1.

A phase-1 query may decide structure: a length, a key, a whole-number argument, the condition of a `when`, `if` or `match`,
what a `for` goes over. It is answered with the instances that the other statements of the module make; a `when` with
structure whose condition asks a query is opened after all others, in source order. The answer has to stand in the finished
module, and the instances count as patched. If the statement that asked, one that waits for it, or a transform makes or
removes an element, the query is on a circle: [`elab.cycle`] at the expression that asked.

### 9.8 Conductors: devices and cabinets

A net ends at the pins of its parts. What goes on from there over a contact, a terminal, a wire or a core of a cable is
another net, so a board has the same nets alone and in a device. `std::conductor` says which nets hang together:

- `conducts(a, b, kind:, section:, length:, color:)` states a conductor between two nets of any medium; `kind` is `contact`,
  `terminal`, `wire` or `core`. It joins no nets and equates no fields; the part that states it relates the fields that go
  over (`a.voltage = b.voltage`).
- `system_net(n)` is a query (9.7): the net of `n` and every net that conductors in force join to it, over any number of
  them. It is known after settling.

*Devices.* A `device` holds boards; a board's ports of the type `SocketFace(family:, n:)` or `PlugFace(family:, n:)` are its
connectors, with a `SocketConnector` or `PlugConnector` as the part. `Mate(family:, n:)` puts a plug into a socket, pin `i`
to pin `i`. Another family, another size or two halves of one side do not connect [`connect.kind_mismatch`]. A
`Cable(cores:, section:, length:)` has the ends `a` and `b`, core `i` between `a[i]` and `b[i]`; a list of another length is
[`type.broadcast_keys`], a core without a connection [`connect.unmatched`] unless it is `nc`. `PlugCable` is a cable with a
plug at each end. `gauge(Awg24)` is the cross-section of a wire gauge. A `Mate` also says where the two halves stand (14.4).

*Cabinets.* A `cabinet` holds `Breaker`, `Terminal`, `EarthTerminal`, `TerminalStrip` and `DinRail` of `std::cabinet` and
`Wire`s of `std::wiring`. A breaker joins nothing: a system net ends at it, and the net at its `load` has its rated current
as `protection`.

*What a conductor carries.* `ampacity(section, laid:)` is the current of IEC 60204-1:2016 table 6 (copper, PVC, 40 °C) for the
listed section at or below the given one, 0 A below 0.2 mm². It is the default of `carries` of `Wire` and `Cable`; grouping,
many loaded cores and hotter air are the designer's to state there. The parts assert, with [`assert.failed`] at their `let`:

| Rule | Of |
| --- | --- |
| no net of the system net has a `protection` that is above what the part carries | wires, cores, terminals, contacts |
| a system net with a `Supply` has a `protection` that is within it | wires, cores |
| the widths of the gear fit the rail | `DinRail` |

A neutral or protective conductor is not checked against a breaker in another conductor, and no rule compares the load
current, the voltage drop or the short-circuit current; `resistance` of a wire or cable is there for an `assert`.

### 9.9 The operating point

`std::model` states what a part does to direct current, as facts between its pins:

| Fact | Model |
| --- | --- |
| `resists(a, b, resistance)` | a resistance; `Resistor`, and `dcr` of `Inductor` and `Ferrite` |
| `holds(pos, neg, voltage)` | an ideal source |
| `draws(from, to, current)` | a load that takes this current at any voltage |
| `regulates(input, output, ground, voltage:, quiescent:, dropout:, limit:)` | a linear regulator: `output` is `voltage` above `ground`, `input` takes the output current and `quiescent` |
| `blocks(a, b)` | no direct current; crystals |
| `stores(a, b, capacitance:, series:)` | a capacitor with its series resistance; no direct current |
| `induces(a, b, inductance:, series:)` | an inductor; direct current sees the resistance `series` |
| `rectifies(anode, cathode, forward:, at:, breakdown:)` | a diode that drops `forward` at the current `at`; only a simulation (11.3) uses it |
| `contacts(a)` | the pin leads out of the design: what is plugged in takes no current unless the design states it; connectors |
| `simulates(file, name:, pins:, origin:, licence:)` | the maker's SPICE model of the part; only a simulation (11.3) uses it |

What a part draws from its supply is a load too: `draws(pwr.vcc, pwr.gnd, i)` with the typical current as nominal and the
largest as bound, `Range { min: 0A, max: 25mA, nominal: 8mA }`. The parts of `std::parts` state it with the section of the
datasheet, or have no model of what the datasheet does not say. The direct currents of a net (12.8) come from the same facts.

A value of which only a typical number is known is `Range { nominal: x }`: every value is possible, `x` is usual. Nothing is
proven with it. In the operating point a model with such a value is left out like one without bounds. Only a regulator with
such a `quiescent`, or without any, stays, as its output does not depend on it; the current into its input is then not known.
A simulation calculates with `x` and says so (11.3).

A part that `provide`s a voltage (9.3) and states no model of that pin is an ideal source against its own `Return` net,
else against the first of the design. Several provisions of one net are one source with the voltages they have in common.
Conductors (9.8) have no resistance here. The reference of a voltage is the first `Return` net that is connected.

The equations are linear and are solved in the core, in exact numbers as long as 128 bits hold them. Voltages, currents
and the heat of a resistor are ranges over all tolerances whose ends are reached; each says at which end of which value.
The heat of a load, a regulator or a part with several models is *enclosed*: no value lies outside, but the ends need
not be reached. A nominal result has every value at its nominal, or in the middle of a range without one.

A result says what it does not contain. A pin of a component that no model names, on a net where its current would change
the result, is listed with it; a part with all its pins on one net takes no current. A net that no resistance or source
leads to from a `Return` has no voltage. A model with a value without bounds is left out and its pins count as pins without
a model; so is a source in a loop of sources. The model of a regulator holds only while `input` is `dropout` above `output`
and the output current is between 0 A and `limit`; each of the two is stated as proven, refuted or neither, and a result is
true only where they hold.
## 10. Contexts and production

### 10.1 Contexts

```zap
context Series extends Default {
  root: Main(edition: Pro)
  quantity: 1000 | 5000
  override r_sda { value: 2.2kΩ ± 1% }
}
```

- A context is a value of the struct `Context` (`std/build.zap`) and a list of patches. Its body holds the struct's
  fields [`type.unknown_field`], `let`s, patches and facts of facet `any`, which count as facts of the root. `root` is
  required [`type.missing_field`].
- `extends P` starts from `P`'s fields; a field of the child replaces the parent's as a whole. `P`'s facts count too. Its
  patches apply first and the child's win. A circle is [`elab.cycle`].
- The names of the root module (and of what is below it, by path) are in scope. The root has the empty path: `r_sda`, not
  `main.r_sda`. A `let` that only names something else (`let I2C { sda, .. } = bus`, `let part = ch[0].r`) is one more name
  for it. One whose value a choice or a function works out has none before the design is built: [`phase.too_late`]. A patch
  needs the name of the `let` that makes the object [`patch.no_target`].
- The contexts of a project are those of its main file, of `contexts.zap` beside it, which belongs to the program without
  an import, and of every other file of the project the program reads.
- A tool builds the context named on its command line, else `default_context` of `zap.toml` (a key of its own, above the
  first table), else the context `Default`, else an unnamed one with `root: Main`. Another file than the main one is built
  without `default_context`. A name that no context has is [`project.unknown_context`].
- A context is known before the design is. It can name the objects of the root, but a value that depends on what one
  settles to is [`phase.too_late`]. What a design has follows from the arguments of `root`: a `when` in a context is
  [`kind.body`].

| Field | Meaning |
| --- | --- |
| `target` | the fab profile whose limits hold (12.6) and whose values are the defaults of tracks and vias; where it is left out, that of the `fab` stage (10.4) |
| `stages` | 10.4 |
| `quantity`, `plan_quantity` | boards to quote; the quantity parts are selected for, by default the largest |
| `libraries`, `supply`, `selection` | 10.5 |
| `designators` | 10.3 |
| `language` | the language of generated outputs |
| `base`, `allow` | 10.6 |
| `release` | what the context makes is a release (10.8) |
| `copper_rise` | how much warmer than its surroundings current may make copper (12.8), 10 K by default |
| `date` | the date waivers and offers are compared with, by default the day of the build |
| `environment` | where the board has to work (12.10) |
| `rates` | the value of one unit of a currency in USD, by the unit's name |

`campaign([A, B])` is a value that orders several contexts together: one part selection over the summed demand.

### 10.2 Not fitted

`override x { fitted: false }` marks the components of `x`. A component that is not fitted stays in the netlist, the layout
and the design rules, keeps its designator and is drawn as not fitted. It provides and requires nothing, meets no purpose
or obligation, has no model for a simulation, and is absent from the BOM, placement files, stages, selection and quotes. The
asserts of an instance without a fitted component are not judged; one of the design around it is, also where it reads a field
of the part. If `x` contains no
component, [`patch.no_target`].

### 10.3 Designators

A designator is a rendering of an instance in a scope for a role: `print` (schematic, silkscreen, documents) and
`assembly` (BOM, placement files). `Designators` gives each role a `Numbering`:

- `scope(of: root | board | panel | each(M), policy: ..)`: designators are unique in the build, per board instance, in the
  panel, or per instance of `M`.
- `same_as(print)`: the numbers of the other role.

A part outside of every such instance is numbered in the build. The prefix is the letter of the part's class: the parameter
`designator: String` of its module if it has one, else by the symbol (`R`, `C`, `L`, `FB`, `D`, `Q`, `Y`, `J`), else by its
package or the name of its module (`H`, `TP`, ..), else `U`. The policies:

- `path_order` numbers per prefix in path order. A part directly in the scope whose name is a designator (`r1`) keeps it
  (`R1`), and other parts get higher numbers.
- `position` numbers top side first, by rows from the top left as one looks at the side; parts whose centres lie within
  1 mm of the first of a row are in it.
- `locked` takes only pinned numbers, whichever context pinned them; a part without one is [`designator.unlocked`].
- `prefix_board("{board}{copy}-{print}")` puts the print designator into the template, with a letter for the module of the
  board, in the order of first appearance, and the number of its copy. A part on no board keeps its print designator.
- `hundreds(M)` numbers the parts inside each instance of `M` alike and adds the number of the instance times 100.
- `by((part, n) => ..)` is a function that makes the text from the part and the number `path_order` gives it.

A pinned number stays with its path (and follows `moved`), new parts get numbers above the highest ever given, and
removed numbers are not used again; letters and copies of boards are pinned in the same way. The numbers belong to the
module that is numbered: a board has the same ones alone and in every copy on a panel, and where contexts build it
differently, a part they have in common gets the same number in each. `position` orders only parts that have no number yet.

`designate(part, "R7", role: print)` fixes one text while its module is the scope, and is ignored in a larger scope. In a
context it counts in every scope, and the statement of the nearest context wins. The same text twice in a scope is
[`designator.duplicate`]. A `panel` with several boards keys them by array position: `board[(0, 1)].r1`. An export of
assembly files in which two fitted parts have one designator is refused with the same code, as for such a panel with
`same_as(print)`. Where the roles differ, an export writes the cross-reference `designators.csv` (path, board, copy, print,
assembly).

### 10.4 Stages and quotes

`stages` is a list of `Stage` values in order: `fab`, `smt`, `tht`, `hand`, `test`, `ship`. The `parts` of an assembly
stage select from the root's fitted components; a module stands for those inside it, also in `all - [m]` and
`all - [m.x]`. If a context has an assembly stage, each fitted component belongs to exactly one: none is
[`stage.unassigned`], two [`stage.double`], both at the part's `let`. A component that names no
`part` and whose land pattern is bare (non-plated holes, a fiducial, one land without paste like a test pad) is made with
the board: it needs no stage and is in no list. `stock` says where a stage's parts come from: `provider`, `consigned`, or
`layers([..])` of the context's supply. An export writes a directory per assembly stage (`smt`, `tht`, `hand`; `smt-2` for
the second of a kind) with the parts list of its components and their placement file, for `hand` a sheet instead that shows
where each one goes. The sheet names the components as the board does, the lists as the assembler does.

A `test` stage touches the nets of the board as it is then, bare or with the parts of the assembly stages before it. A needle
can touch a `TestPoint`, a pad without a part, the joint of a pin in a hole from the side its part is not on, and a via
without solder mask, unless the courtyard of a part covers the place; the pad of a part that stands on it only where `probes`
names the pin or its net. `side` leaves needles on one side, `min_pad` is the least width of a place and `pitch` the least
distance between two needles. The export writes `test/coverage.csv`, every net with two pads or a test point, what can be
touched on it from the top and from the bottom, the needle that is chosen, and why there is none; and `test/fixture.csv`, one
place for each net with its position in the frame of the Gerbers, its side, the size of the pad and its hole. Both take their
places from the IPC-D-356A netlist. `zap export --fixture` writes them of a board with open findings too, and for the finished
board where the context has no test stage.
The limits of a board follow from who makes it. Without a `target` in the context or in a `fab` stage, the standard service of
the stage's provider with the fewest layers is the target; `InHouse` and `Custom` ones have none. A profile says in `maker` whose
limits it holds, and a copy of one with changes keeps that. If the maker is another than the provider of a `fab` stage, or stage
and context state two profiles, that is [`stage.target`]. A profile without a `maker` is taken for the one of the stage.
What an assembler takes follows from its stage in the same way (12.9). A `service` in `smt` or `tht` states it:
`JlcpcbEconomicAssembly`, `JlcpcbStandardAssembly`, `PcbwayAssembly` of `std::fab`, or a copy with changes. Without one it is
the first of the provider in this order that does the work: at `Jlcpcb` the economic one for parts on one side and up to 50
boards, else the standard one; other providers have none. The price of a quote is that of the same service. A service of
another provider, or two services in the stages of one, is [`stage.service`]. `sources` of a service names the page and the day
each limit was read; the limits that are not in it are estimates.
A `quote X for stage { .. }` is the price list of a provider: its entries are the fields of `QuoteRules`, expressions over
the fields of `QuoteRequest` (`quantity`, `sides`, `layers`, `parts`, `unique_parts`, `joints`, `width`, `height`), which
are names in the body. A provider `Custom(name: "X")` in a stage uses it. The price of a stage for `n` boards is
`max(minimum, setup + stencil + n * (per_board + parts * per_part + joints * per_joint) + unique_parts * per_unique_part)`,
a range when the rules are ranges. A quote needs a `quantity` of at least 1 [`quote.no_quantity`]. Amounts in other
currencies are converted with the `rates` of the context. Prices are asked for only on request and pinned in the lock with
what they were made from: a build reads them and says when they are for another design ([`pin.stale`]).

### 10.5 Libraries, supply, selection

`libraries` orders where definitions are looked up: `project`, `package("name")` (a name under `[dependencies]`), `generic`
(std's parts and open families). Where the program has several components with one part number (the manufacturer and `mpn`
of the default of `part`), the one of the earliest layer stands for the others at every instance, inside blocks too. It
keeps the arguments of the `let` it has parameters for. A package the list leaves out gives way to `project` only. Two
components with the number in the earliest layer replace nothing, and a `sealed` block keeps its own. If the two have pins on
different pads, that is [`library.pins`]; if the earlier one lacks a port, the later one stays and it is [`library.pins`] too.

`supply` orders offers: `shelf("name")`, `jlcpcb_private("account")`, `jlcpcb`, `distributors([..])`. The data of a layer is
the last file by name in `supply/<layer>/` (`supply/shelf/<name>/<date>.json`, `supply/jlcpcb/<date>.json`); a layer without
one is [`supply.missing`]. A shelf gives what it has, and the rest is looked for in the later layers. Of the others the
first one that can deliver all that is still needed hides the later ones. If none can, it is the first that has the part.
What a stage may use follows from its `stock`: `provider` the layers of its provider (for `Jlcpcb` its two; for `InHouse`
all but `jlcpcb_private`; for another one `distributors`), `consigned` every layer, but `jlcpcb_private` only at `Jlcpcb`,
and `layers([..])` those it names. Parts of two providers are bought apart, but share what a layer has: an instance keeps the
pieces the lock gave it, and the rest is divided so that the whole build costs least. `Selection` weighs cost against
wishes: `rate` is the price of one full point of score, `fees` adds a price per distinct part by offer attribute.

*Second sources.* `component B(..) for A { .. }` declares a part that can be bought where a design names `A`: a component of
its own, with its own number, limits (`require`, `provide`) and results. `component B for A = A with { part: .. }` is one that
differs from `A` in its number only. A subject that is no other component is [`kind.subject`].

- `B` takes the place of `A` on the board: every port and `out` of `A` with the same type, the same pins on the same pads, and
  the same `package`, `land` and `density`. Otherwise it is [`substitute.fit`], and `B` is never chosen.
- Every loaded `B` is a candidate for each instance that names `A` (after `libraries`). `B` stands for `A` only, not for what `A`
  stands for.
- A `B` that leaves out something `A` states (a limit or a provision of a port, by level and field, a model such as `regulates`,
  the least or the greatest value of an `out`) is *unrated*; a typical value (5.3) states neither. It is not chosen unless the
  context allows it by name:
  `selection: Selection { unrated: [B] }`. A design built with one is told what is missing, [`lock.unrated`].
- The instance is then built *as* `B`: relations, asserts, checks, tests, parts lists and documents read `B`, with the
  arguments of the `let` that `B` has parameters for. A query for `A` finds it too. In a `sealed` block the part it names stays.
- Selection takes no `B` with which the design has an error, or an assert it cannot decide, that it does not have with `A`. An
  assert that is open only for values an allowed `B` does not state does not count; it stays [`assert.undecided`] in the design.
- The parts of families around `B` have to meet what their instances need in the design built with `B`, which can be less than
  with `A`: others are not taken, `B` is not where none is left, and a pinned one that does not is [`lock.violated`].
- A `test` of the root of the context runs with the chosen `B` too; one of another module with the parts its source names.
- The choice is made for the design as written, with every instance as its source names it, and is pinned. A build reads the
  pin and never chooses, so no check that runs on the chosen part changes the choice; it can only say that it no longer holds.

*Parts chosen together.* An `assert` that reads fields of two to four instances whose parts are still to be chosen, directly
or through the relations between, chooses those parts together: `Divider` and `RcFilter` of `std::passive` are written so.
Instances that such asserts connect are one group.

- A choice fits if every assert of the group is true for all values the parts have within their tolerances. One that stays
  undecided does not fit. An assert that reads a field nothing bounds, or only a typical value (5.3), chooses nothing, and
  neither does one that holds whatever is chosen.
- Of the choices that fit, the one that changes the fewest pinned parts is taken, then the one that costs least by the weights
  of the `Selection`, to a thousandth of the currency. At one cost it is the one whose result is nearest to the middle of the
  narrowest range asked for.
- The search is exact. It ends after 200 000 steps for each way to share parts, and the reason in the lock says so if it did.
- If nothing fits, the choice that misses least is pinned, and each of its parts is [`lock.violated`] with the parts, what
  they come to and by how much that misses.
- An assert over more than four such instances is checked with the parts chosen, and chooses none.Parts are chosen only when somebody asks (`zap lock`, `zap solve select`), and a build uses the choice that is pinned. The
contexts of a campaign are chosen for together, with the boards of all of them; the first one says how offers are weighed. A
chosen part that no longer meets its instance, or with which a check of the design fails, is [`lock.violated`]. An `assert`
that the pinned parts decide is not [`assert.undecided`]. A choice
made for something else is [`lock.stale`] or [`pin.stale`].

### 10.6 Change against a release

`base: release("v2.3")` compares the build with a tagged release, and `allow` limits the difference: `Frozen` nothing;
`Sourcing` the supplier of an identical part; `Value` also another part with the same land pattern; `Geometry` also
positions, footprints and copper; `Structural` everything. `allow(x, class)` as a fact limits a part of the design; the
strictest class wins. A larger difference is [`change.class`] at the instance.

- A release is a tag of the repository; it is built as it was committed, in its context of the same name, and with the
  std of the compiler. Without the tag, the context or a design that builds there is [`change.no_release`].
- Instances are the same by path, through `moved`. An instance, a fitted part or a connection more or less, and other
  layers of the board, are `Structural`; so is a pin on another net, whatever the nets are called. A part of another
  component on the same land pattern is compared pad by pad.
- The value of a part is its component, its parameters and settled fields, and the manufacturer's part in the lock; its
  supplier is the offer in the lock. A part that only one of the two locks knows is not compared.
- The geometry is the land pattern, the designator, the place on the board, the outline and the copper. It is compared
  when one of the two designs says something about its board. The copper of a net belongs to the innermost instance with
  all of its pins.
- What is gone is told at the instance it was in. When all parts of a module changed alike, the module is told.
- Schematics, notes and names of nets are not compared.

### 10.7 Ready to order

`zap ready` gives one verdict about a context, from the findings of the check, the lock and the export. It lays out and routes
nothing. The query `ready` gives the same answer to the editor and to agents. A context is not ready while there is

- an error, or a net whose pads are not joined (`drc.unrouted`),
- a connection without pinned copper ([`pin.missing`]), or a result or choice made for something else ([`pin.stale`],
  [`lock.stale`]); one about the price alone does not count,
- a part whose package is not decided ([`footprint.unspecified`]),
- a part without an order number in a stage that orders it ([`fab.not_assembled`]): at JLCPCB an LCSC number, elsewhere an
  offer or a shelf. A stage `hand` needs none,
- a chosen substitute whose ratings nobody stated ([`lock.unrated`]),
- a part of which nobody says what its supply pins bear ([`limits.unknown`]),
- a part that was drafted from a datasheet and has facts that nobody confirmed ([`datasheet.unconfirmed`], 10.8),
- a resistor or capacitor that nobody makes as it is asked for ([`fab.no_part`]); it says what alone to give up so that there
  are parts, and is information where no assembler orders the part,
- a limit of the target that nobody compared with a source ([`fab.unverified`]). A waiver says who did and where,
- no target, so that no design rule was checked ([`fab.no_target`]), or no design ([`fab.no_design`]),
- code that the project does not trust ([`wasm.untrusted`], [`wasm.personal`]),
- a waiver past its date ([`waive.expired`]).

Every other warning is listed as something to look at and blocks nothing, but those about how the source reads (`lint`,
`style`, `allow`) are left out. A context with parts that states no `stages` is listed there too ([`fab.no_stage`]): it may be
for bare boards. So is each footprint JLCPCB places whose rotation in the placement file nobody has compared with JLCPCB's
([`fab.rotation`]); a component that states `cpl_rotation` is not.
So are the parts of which nobody says whether they are still made ([`market.unknown`]), and in a release the components of
which nobody says how far they are ([`release.unstated`]).
The limits of an assembly service without a source are listed there as well ([`assembly.unverified`]): they are about what may
fail, never about what the service refuses. So are the nets whose voltage nobody states ([`spacing.unjudged`]) and the tables
that the spacing was checked by ([`spacing.source`]).
Each reason names the part, net or place, says why it blocks and what to do.

### 10.8 Life of parts and designs

Four ladders say how far a part is and what is known of it, each stated by who knows it.

- *Maturity* is ours: `maturity(draft | released | obsolete)` in a component or module is about that component or design,
  `maturity(state, at: x)` about the instance `x`. A statement is about its subject alone, not about what is in it.
- *Verification* says how far the data of a part was checked: `source: Datasheet` in its `PartId`, or `Unverified`. What is
  taken from a library says so with `provenance(source:, id:, url:, licence:, fetched:, hash:, status:, at:)`: the library and
  the name in it, the address, the licence, the day and the SHA-256 of the file. In a component it is about the part, in a
  `package` or `symbol` module about that. `status` is `imported` (the default: taken over as it was), `checked` (a program
  compared pins, symbol and pads with each other) or `verified { by: "..", on: 2027-01-31 }` (a person compared it with the
  datasheet). It is raised by an edit of the statement, never by a tool on its own.
- *Market* is the manufacturer's. The supply data of the lock says it for the part that is bought. What a datasheet or a notice
  says stands in the component: `market(nrnd, because: "ds page 1")`, with `active`, `nrnd` (not recommended for new
  designs), `last_buy(2027-03-01)` or `obsolete`. The worst that anybody says counts; a day of `last_buy` that is past means
  obsolete. The parts list has a column for it and says `unknown` where nobody knows.
- *Limits* say where what a part bears and needs was read: `limits(unknown)`, `limits(catalogue("page of the offer"))` or
  `limits(datasheet("ds page 4"))` in the component, `limits(.., at: x)` about the instance `x`. The limits themselves are its
  `require` and `provide` (9.2). Of several statements about a part the best counts, so a design can add what the library it
  took the part from does not know. Without a statement, `source: Datasheet` in the `PartId` counts as the datasheet.

A fitted part is [`limits.unknown`], once for each component, when it has a supply pin and its limits are unknown, or when nothing
says which voltage a supply pin bears, needs or holds, wherever its limits are said to come from. A supply pin is one whose own
meaning is a `Supply`; of a part that states `limits(unknown)` also one on a net that is a `Supply`, because a library may not
know what its pins are. No rule can find a wrong voltage on such a part, so it is told and is not ready to order (10.7).

*Drafted from a datasheet.* A component that states `provenance(source: "datasheet", id:, url:, hash: "sha256:..")` was read
from the PDF with this checksum by a program. Every fact of it names its page, as the PDF counts them, and words that stand on the
line it was read from: `because: "ds page 3: Supply Voltage"`, several joined with `; `, or in a `///` line above a parameter,
a port or a model. A line `/// pwr.vcc is V+, pwr.gnd is GND` above `pads` names pins that the datasheet calls otherwise. A person
confirms each fact (`zap datasheet confirm`), which is kept in `datasheets/<module>/<Component>.toml` with the text of the statement,
the checksum of the PDF, the name and the day. An entry holds for exactly this text and this PDF.
While a fitted part has facts that nobody confirmed, it is [`datasheet.unconfirmed`], once for each component, in a release as an
error, and its limits are unknown, whatever `limits(..)` or its `PartId` says. This finding stands in place of
[`limits.unknown`] and, for the component itself, of [`release.unverified`].
A bought part that is obsolete is [`market.obsolete`]; one with `nrnd` or `last_buy` is [`market.nrnd`]. Each is told once for a
part number. A context with `release: true` makes a release. In it

- a fitted part, a module or the design that is a draft or obsolete is [`release.maturity`],
- a fitted part whose `PartId` is `Unverified` is [`release.unverified`], and so is one that is `imported` itself or whose
  land pattern is,
- an obsolete part on the market is an error.
- [`limits.unknown`] is an error.

What nobody states is told and blocks nothing: [`release.unstated`] names the components of the project and its dependencies,
and the root, without a word about their maturity. What std ships is not asked. A finding let through is a `waive` with its reason.

The query `where_used` lists the designs that have a component or a manufacturer's part number: those of the project and of
every project it depends on, in each of their contexts.

### 10.9 Releases

`zap release v2.3 --context Series` makes the files of a context from the last commit and records what they were made of, so that
anybody can make them again. The context is the one a build takes (10.1). Nothing is made while the project has changes that are
not committed, while the context is not ready (10.7; with `release: true` the rules of 10.8 are part of that), or when the tag
exists: a release is never made anew.

- The build is of the commit and its day, with the std of the compiler, and only reads the lock: nothing is solved or fetched.
- The files go to `out/release/<tag>/`: the fab folder and its archives, a directory for each stage, and the netlist.
- The manifest is `releases/<tag>.toml`: the context, the commit and its day, the version of `zap` and the checksum of its std,
  and a SHA-256 of every source, every file of the lock, every dependency and every file that came out. It is committed alone,
  and the annotated tag names that commit. `zap` pushes nothing; it prints the command that does.
- `[approvers]` in `zap.toml` maps a role to the public SSH key, or a list of them, that may sign for it:
  `layout = "ssh-ed25519 AAAA.. anna"`. The tag is made when every role has approved. A role without a valid key is
  [`project.manifest`] and is still waited for.
- `zap release v2.3 --approve layout` signs for a role and asks to type the tag at a terminal. The signature (`ssh-keygen -Y sign`,
  namespace `zap-release`) is over the tag, the checksum of the manifest, the role, the name and the day. It is the trailer
  `Release-approval:` of an empty commit, and of the tag's message. An agent cannot approve.
- When a source, the lock, a dependency or the compiler is no longer what the manifest says, there is neither approval nor tag.

`zap release v2.3 --verify` builds the tagged commit again and compares every checksum. Exit code 0 means that all are the same and
every role of the tagged `zap.toml` has approved; otherwise it is 1, with what differs and who is missing.

## 11. Checks, annotations and tests

### 11.1 Check modules

`check Name(parameters) for subject { .. }` is a rule: its body is code mode over the finished design and states findings
with `finding(severity, code, at: .., message: .., labels: .., hint: .., place: .., fix: ..)`. The subject is a medium or a facet. A check of the
project, of std and of an imported package runs in every context. `finding` outside a check is [`kind.body`].

- Queries: `nets`, `instances`, .. (9.7), `n.fields`, `provided(n, f)` (the set and who states it), `drawn(n, f)` (what the
  consumers take together), `requirements(n, f)`, `has_port(x, T)` and `pairs_of(q1, q2)` (each unordered pair of distinct
  elements once). Over conductors reach `pins_on(n)`, `same_system(a, b)` and `leads(n)`, which holds for one net of those
  that conductors join. `std::check` declares them all.
- In a finished design nothing is decided later: a condition that is still open does not hold, and `a in b` holds only if
  all of `a` lies in `b`.
- `at` is a subject or a list of them; the primary span is that of the first (9.6 for a part). An empty list means the whole
  design, and the finding is at the root. `message` defaults to
  `tr(code)`. The code of a project's rule is any `area.reason` that std does not use. `place` is a `Place { layer, area,
  gap }` on the board, which a waiver goes by (13.1). `fix` is a statement that tools offer to add after the one at fault,
  with `std::design` imported for it.
- A check with parameters needs defaults for them; `target: FabProfile` is given the context's target, and without a target
  the check does not run. Such a check sees the constructed board, with its copper: `copper_pairs(within: d)`,
  `clearance_of(target, a, b)` and the measuring functions of `std::check` (`copper_gaps(below: d)`, `edge_gaps(below: d)`,
  ..), which give a `Spot` for each place where a limit is not kept: the items involved, the one at fault first (12.6), what
  there is, the limit, and the `Place`.
- A project sets the level of a warning or error in `zap.toml`: `[lints] "net.merged" = "deny" | "warn" | { level =
  "allow", reason = ".." }`. Codes that prevent a design (`syntax`, `name`, `type`, `elab`, `phase`, `eval`, `wasm`
  areas, `field.empty`) cannot be lowered.

### 11.2 Annotations

These facts of `std::design` have the facet `any`:

- `note(at, text)` and `todo(at, text, who:, due:)` are shown and listed; they check only that `at` exists.
- `waive(code, at:, within:, min:, because:, by:, until:)` suppresses the findings of `code` at or below `at`, without it in
  the whole instance. An [`assert.undecided`] is also `at` the part that has all of its unbounded fields (8.5). `within`
  limits a layout finding to a region, in which its whole place has to lie, `min` to what measures at least this (a gap, a
  width, a ring). A finding that no part has belongs to the root, or to a waiver with
  `within`. `because` is required. A waiver that suppresses nothing is [`waive.unused`], which only a command that ran everything that finds the code says
  (`zap view` runs no rule of the board, and without a target none of the fab's); past `until` it suppresses nothing and is
  [`waive.expired`]. Findings of the codes listed at the end of 11.1 cannot be waived, `sealed.patch` can.
- `designate` (10.3), `allow(x, class)` (10.6), `maturity(state, at:)`, `market(state, at:, because:)`, `provenance(..)` and `limits(known, at:)` (10.8), `purpose`,
  `needs` (9.4).

A suppressed finding stays in the result with the waiver.

### 11.3 Tests

`test Name(parameters) for Module { .. }` instantiates `Module` and checks results. The names of the module are in scope;
the body is code mode. A parameter whose argument or default is a list runs the test once per element, several lists in
every combination.

- A run is asked for by what is held from outside: `ramp(net, from:, to:, in:, after:)` holds a net at `from`, and from
  `after` on brings it to `to` within `in`. It takes the place of what provides the net.
- `operating_point(supply: [..])` is the rest at the end of every ramp, solved in the core over all tolerances (9.9).
  `transient(stop:, step:, supply: [..])` is the course from 0 s on and `ac(input, from:, to:, supply: [..])` the response
  to a small signal, both from a simulator behind a port, with every value at its nominal.
- `r.v(net)` is the voltage of a net against the first `Return`: `min`, `max`, `level(at:)`, `reaches(to, by:)` (inside
  the range from then on), `settled(within:, by:)` (near its own end from then on). Of a frequency response there are
  `r.gain(net, frequency:)` and `r.phase(net, frequency:)`.
- `worst_case(x)` is the range of `x` over the corners of all tolerances: each value is moved alone to both of its ends,
  then those that move `x` most stand at their ends in every combination, 2^k corners with k at most 5. Of more than five
  values the first four are combined, and the others move as one, to where each makes `x` larger, or smaller. The result
  says k. An extreme inside of the ranges is not found, so it is no proof. A value that is only typical (5.3) has no corner and stands at its nominal, so an `assert` that would
  hold is [`assert.undecided`] and names it.
- `plan(samples:, seed:)` repeats what is not in a `worst_case` with every value drawn evenly from its range. The same
  seed gives the same samples, whatever else the design has. `plan(alternates: true)` runs the test with the
  parts that `zap.lock` has chosen, and once more for each verified alternate in the place of its part, the others as
  chosen; a run is named after it (`Startup(c_out: GRM21BR71H105KA12L)`). Without alternates, and for a module that is
  not the root of the context, it is [`test.invalid`].
- A test runs in the context in force (10.1) where that has its module as the root, with its arguments, patches and
  rates; any other module is built on its own, with the defaults of its parameters.
- The body states facts and relations of the design as well: `draws(v3, gnd, 0A .. 100mA)` is a load that this test
  assumes, `ldo.v_dropout in <= 640mV because ".."` a limit where the datasheet has only a typical value.
- The simulation takes its models from `std::model` (9.9), of the parts as they are built: a chosen second source (10.5) is
  simulated as what is bought, a part that is not fitted (10.2) is open. The result says of which parts the values were
  checked against a datasheet (`source` of `PartId`) and of which not. A part that only `provide`s a voltage holds it from the
  start; the result says so, and which pins of a part with a model have none.
- An answer about a net that depends on a part without a model, or on a model with a value without bounds, is
  [`test.no_model`], never a pass. A net depends on what hangs together with it other than over a net that a ramp or an
  ideal source holds. A contact (`contacts`) is no part without a model.
- A value that is only typical (9.9) stands at that in every run, and the result names it.
- `simulates(file, name:, pins:, origin:, licence:)` in a component names the maker's model of it: the subcircuit `name` in a
  SPICE file, relative to the file of the statement. `pins` gives the port for each pin of the subcircuit by the pin's name
  there, whatever the case. It takes the place of all other models of the part, and the result says its origin and licence.
  A pin that only one side has, or a subcircuit that is not in the file, is [`model.pins`]. From the file only definitions are
  taken; one that runs commands or reads files is refused.
- A test of a module with errors other than a failed `assert`, one that asserts nothing, and one that asks for what a
  run does not have is [`test.invalid`].
- `assert` is the check. A failing one is [`assert.failed`], with what was measured and which part is the cause. `zap
  check` type-checks tests, `zap test`, the query `tests` and the command `design.test` run them; without a
  simulator the run is [`test.no_simulator`], never a pass.
- The result has the voltage over time, at the nominal values, of every net that an assertion reads and of those that
  are probed (`zap test --probe v3`, `probes` of the query), and for each assertion where on it the limit holds.

## 12. Layout

### 12.1 Poses

`place(x, at:, rot:, side:, mirror:, locked:)` states the pose of an instance in the frame of the instance that contains
it, x to the right and y up, rotation counter-clockwise. What is not stated stays open and is solved from relations,
starting from the pinned result; `locked: true` keeps the solver away. An instance of a module is placed as a whole. `side:
bottom` mirrors the instance about its own y axis before it is turned; `mirror: x | y` mirrors the layout of a module and
stays on the side of the board (12.7). For a collection, `at` may be a pattern or a list (7.6).

`import_placement(path, name)` is the place of the part `name` in an IDX file, a board from mechanical design (13.1):
`place(j1, at: p.at, rot: p.rot, side: p.side)`. Its names are those of the file; one it does not have is
[`import.missing`].

`x.origin` is the origin of `x`, `x.courtyard` its courtyard (for a module the union of its parts'), `x.center` that
region's centre. `rel(anchor, (dx, dy))` is a point in the frame of the anchor's part and moves with it. `pad_of(pin, id)` is one pad of a pin
that its part gives several (`pads: {vcc: [1, 10, 22]}`), and `pads_of(pin, [1, 10, 22])` the list of them, which broadcasts
like any other: `near(c, pads_of(u.vcc, [1, 10, 22]), max: 2mm)` puts each of three capacitors at its own pad. `near` measures
from the edge of the pad, `dist` from its middle; an `id` the pin does not have is [`layout.relation`]. A part without a
land pattern has an empty courtyard at its origin.

### 12.2 Layers and stackups

- Design facts name *board roles*: `top`, `bottom`, `inner(n)` counted from the top, per side `mask`, `paste`, `silk`,
  `courtyard`, `fab`, `assembly`, `glue`, for the board `outline`, `drill`, `vscore`, `notes`, and `custom("name")`.
- `package` modules name *part roles*: `near` (the side the part is on), `far`, `near_inner(n)`, `silk(near)`. A part role in
  a design, or a board role `top` or `bottom` in a package, is [`layer.role`].
- *Physical* layers `L1 .. Ln` occur only in stackup values and region maps. A role without a layer in the stackup in
  force is [`layer.region`]; for a fact that lies on several regions one of them has to have the layer.
- A stackup is a value of `Stackup`: its layers from the top (`copper`, `core`, `prepreg`, `build_up`, `flex_core`,
  `bondply`, `coverlay`), and how many copper layers of each side are pressed on one by one (`build_up`). `Hdi6()`,
  `RigidFlex6()` and `Flex2()` make common ones. The board owns its stackups: a parameter of its header, an `enum`, names
  them, its body maps the names to values, and a context selects one through the root (`root: Main(stack: Rigid)`).
  With `with stackup: main_stack` the board binds it for the modules below that have an `ambient stackup: Stackup` (6.6).
- `stackup_region(stack, area:, layers:, stiffeners:)` puts a stackup into force on an area. The first region is the root;
  `layers` maps the layers of another region to those of the root where copper continues (`{"L1": "L3", "L2": "L4"}`).
  Without a region the board has the target's standard stackup, without a target `Jlc2L`. A role is one of the region
  where the fact lies: `top` on a tail is the tail's top.
- What cannot be laminated is [`stack.lamination`], a map that names layers that are not there, twice or out of order
  [`stack.layer_map`], a flexible region that continues layers without a flexible core between them the warning
  [`stack.flex_core`]. Overlapping regions are [`layout.region_overlap`]. A target that does not make the stackup, by its
  number of copper layers or by a thickness that is more than a tenth off, is [`fab.stackup`]; one with a `process` compares
  each region with the limits of that process, and its stiffeners [`fab.stiffener`].
- `bend(from:, to:, radius:, angle:, usage:)` bends the board along a line across one flexible region, else [`bend.region`];
  `radius` is that of the inner face, a positive angle turns towards the top, away from the root. Bends form a tree
  from the root; one that closes a loop is [`bend.cycle`]. A radius below what the process allows for the
  thickness and the `usage` is [`bend.radius`]; a via, a pad or a stiffener in or too close to a bend [`bend.keepout`].
- `fold_state(name, angles:)` names a position of the board: the angles of some bends, by the name of their `let`; a name
  without a bend is [`bend.unknown`]. `flat` and `bent` always exist. Fold states are for views and checks in three
  dimensions; fab outputs are always flat.

### 12.3 Relations

`std::relations` is one vocabulary; the kind of the subjects decides who solves it: the geometry solver for entities of a
sketch, the placer for placeables, the router for tracks, the schematic arranger in `x.sch.zap`, the 3D placement in
`x.mech.zap`. A relation belongs to the facet of the file it is written in; one in `x.zap` or in the body of a meaning
belongs to the layout. `eq`, `min` and `max` are hard, `prefer` is a wish. Every relation is also a check: a hard part that the final
poses, or the finished copper, violate is [`layout.relation`] at the relation. Hard parts that cannot hold together are
[`solve.conflict`] at the last of the smallest conflicting set, with labels at the others. Redundant relations that agree are allowed. A dimension
may be a range in a relation (`eq: 20mm ± 0.2mm`).

An area in a relation, a room or a zone is a region, or it follows from where parts lie: `x.courtyard`,
`fits(parts, margin:)`. One made from these (`x.courtyard.offset(1mm)`) is [`layout.relation`], in a room [`layout.room`], in
a zone [`layout.area`]. So is any area that follows from parts in a `keepout`, `keepin`, `stackup_region`, `copper`,
`marking`, `line`, the `cut` of a track or the `within` of a waiver: they are needed before the parts have places. The placer
holds the subject against it and does not move the parts the area follows.
Axes and coordinates are those of the instance that states the relation, so a relation of a module means the same in a
turned or mirrored copy. In a list a collection stands for its elements. What a purpose (9.4) implies is
checked like a stated relation, and its finding is at the purpose. A relation between shapes that nothing moves is checked
where it is stated; one that contradicts another ([`fact.conflict`]) is left out. A subject that does not fit, such as a
net with several pins where a point is asked for, is [`type.mismatch`].

| Relation | Holds when |
| --- | --- |
| `dist(a, b, ..)`, `dist_x`, `dist_y` | the distance, or the signed offset `b - a` along an axis, is within the bounds |
| `near(a, b, max:, prefer:)` | the edges of the nearest pads of `a` and `b` (for a module those of its parts, for a net those of its pins, for a region its edge) are at most `max` apart |
| `apart(a, b, min:, prefer:)` | the same distance is at least `min`; for two meanings, for every pair of their nets. Two pads of one part count only where there are no others |
| `clearance(a, b, min:)` | the copper and courtyards keep `min` |
| `parallel`, `perpendicular`, `collinear`, `tangent` | of two directed entities; for tracks per segment, limited by `between` or `within` |
| `angle(a, b, eq:)`, `dir(a, eq:)`, `horizontal(a)`, `vertical(a)` | the angle from `a` to `b`, or against the x axis; for entities modulo 180° |
| `coincident(a, b)`, `on(a, curve)`, `midpoint(a, of)`, `concentric(a, b)`, `fixed(a)` | the points are equal; `a` lies on the curve; at its middle; both centres are equal; `a` stays where it is written |
| `inside(x, area, margin:)`, `outside(..)` | the courtyard (or point, or track) lies inside, or outside, by at least `margin` |
| `same_side(a, b)` | both are on one side of the board |
| `align(xs, axis:)`, `align(xs, shape:, pitch:)` | the origins lie on a line parallel to the axis; or in a row (+x), a column (-y), on a circle, on a square grid, in the order of the list, `pitch` apart (on a circle from neighbour to neighbour, counter-clockwise from the first on its right; on a grid row by row downwards). With an `axis` and a `pitch` it is a row or a column |
| `symmetric(a, b, about:)` | the mirror image of `a` about the line is `b`; of parts and pins their points, a layout is mirrored by its pose (12.7) |
| `distribute(xs, axis:)`, `order(xs, axis:)` | equal gaps along the axis between the courtyards, in the order they lie in; positions along it that never descend |
| `equal(a, b)`, `ratio(a, b, eq:)` | equal lengths; length of `a` over length of `b` |
| `compact(m, max:, prefer:)` | the area of the convex hull of the module's courtyards |
| `loop(p1, p2, p3, .., max:, prefer:)` | the area of the polygon through the pads, of at least three pins after expansion [`type.mismatch`]; a two-pin part stands for its pins; `loop(part, pin)` goes from the part over the pin and the return pin of the pin's part back |
| `bundle(tracks, spacing:, order:)`, `profile(tracks, to:)` | the tracks run side by side; they have the width that the impedance profile needs on each layer, a bundle also its gap (12.8) |
| `follow(t, other, offset:, between:)` | `t` runs beside `other` at the offset, measured between centre lines |
| `same_length(ts, tol:)`, `skew(a, b, max:)`, `path_length(a, b, ..)` | the lengths differ by at most `tol`, or `max`; the copper between two items of one track has the length |
| `straight(t, ..)`, `bend_radius(t, min:)`, `max_vias(t, n)`, `no_cross(a, b)` | of a track or stretch |

`between: (a, b)` limits a relation to the stretch between two items of the first track, `within: area` to a region.

Relations of tracks and their items are checked on the finished copper, whoever laid it. They hold for the centre lines, which are
straight segments, and an item is where the copper of its span starts. Automatic spans are led so that `no_cross`, `apart`,
`clearance`, `inside`, `outside` and `follow` hold; the router does not look for a path that keeps any other. Of two tracks the
one that `follow` names second goes first; else either may go around the other. What no path can keep, because an end already
breaks it or other copper leaves no way, is [`layout.relation`]. Relations of which each could be kept, but not all of them
together, leave the span open, and [`route.unrouted`] names two that exclude each other.
`near`, `apart` and the `dist` family of a track need a bound. Two relations change the copper: an automatic span between two
known points that is `straight` is laid as one segment, and the corners of a track with a `bend_radius` become arcs of
that radius after routing, also at a node with a place, which the copper then passes on the inside. A corner stays, and is
[`layout.relation`], where its legs are too short, where something joins the track, or where the arc would come too near to
other copper. The lengths of 12.8 count the arcs.

### 12.4 Copper

- *Pads* come from packages (14.2).
- Tracks, routes and pours keep to copper of other nets what the voltage between them asks (12.10), where that is more than
  their `clearance`. Nothing switches it off; a waiver of the finding does not change what the router keeps.
- `zone(net, on:, area:, clearance:, connect:, priority:, islands:)` is a pour: its area (without one the board) inside the
  outline by `clearance`, minus the copper of other nets grown by `clearance`, minus thermal gaps, plus spokes. A higher
  `priority` pours first, equal ones in path order. Each piece counts for itself: one that no pad of its net hangs on is
  removed unless `islands: keep`. A zone without copper left is [`board.zone_empty`], also where nothing places the parts its
  area is around; on a layer without copper it is [`layout.layer`].
- `marking(on:, shape:)` in a design draws a shape on `silk`, `mask` (an opening), `paste`, `courtyard`, `fab`, `assembly` or
  `glue` of a side, or on a copper layer as copper without a net. Any other layer, and `copper` on none of copper, is
  [`layout.layer`]. Designators keep clear of shapes on the silkscreen.
- The lines a footprint draws on the silkscreen end at the outline of the board, at cutouts, and before the mask openings of
  other parts and of stated shapes, by the distance `min_silk_to_pad` asks for. Where that leaves less than half of the line
  that marks pin 1, it is [`board.pin_mark_cut`].
  - `line(on:, shape:, width:)` draws the curves of `shape` with a round pen on the same layers. Without a `width` it is
    0.12 mm.
- `copper(net, on:, shape:)` is copper of any shape. `t.shape` of a track, zone or `copper` bound with `let` is the region
  of its copper, known in phase 4: checks read it, and a statement whose area is made from it is [`layout.area`].
- `track(ends, width:, clearance:, on:, path:, cut:)` joins two or more points in order; the region `cut` is taken out of
  its copper. Without a `path` every span is automatic.
  With one it has at most two ends [`layout.track_path`]: with one end it stops at the last item of the path, with none it
  also starts at the first; these items state `at`, and the net comes from what the track joins. Beside a `path`, an end that
  is a net says so instead and is no place: `track([gnd], path: [via(id: "v", at: p)])` is a via in a pour of `gnd`, the
  only path of one item. The items: `node`, `via`, `junction`, with an `id` that is a
  member of the track (`main.tap`), `at` where it is stated; `auto(..)` and `guided([..])` stand for the span between
  their neighbours. A span without either is manual: straight between two known points, and `path: [manual]` is one such span
  between the ends; a free item (without `at`) at a
  manual span is [`layout.track_path`]. `width` on a node holds from there on; a `via` has the `drill` and `diameter` it states, both or neither, and changes the layer to the other end
  of its `span`. Equal ids are [`collection.duplicate_key`], a reference to an id that is not there is [`node.missing`].
  Ends on different nets are [`layout.track_net`].
- `tune(tracks.., to:, tol:, skew:, style:, side:, between:)` lengthens the copper of each track with meanders: to `to`, a
  length or a range, or without it to the longest of them within `tol`. `style` is `accordion`, `trombone` or `sawtooth`,
  each with `amplitude` (how far a lobe reaches at most) and `spacing` (the gap between its legs); `side` is the side of the
  track lobes stand on; `between: (a, b)` keeps them to the stretch between two items of the first track. The two tracks of a
  `bundle` of two are a pair: they get their lobes together, then the shorter one lobes of its own until the two differ by at
  most `skew`. The length counts the copper of the track and the barrels of its vias. The nodes and the pinned wires stay as
  they are: the lobes are made anew on every build, clear of everything but pours, and change nothing where a length is within
  its tolerance already. A length that is not reached is [`route.tune`]; a call that names no track with a name, one twice, or
  a stretch of another track is [`layout.tune`].
- The tracks of a `bundle` that are manual throughout lie as they are stated; the bundle routes nothing then.
- `via(id:, at:, span:, kind:, diameter:, drill:, fill:, tent:, backdrill:)`: a `through` via is drilled through all copper
  at its place, whatever its `span` joins; `blind`, `buried` and `micro` (by laser, through one dielectric) join the layers
  of their span. Without sizes they are the process's for that kind. `fill: capped` is what a via in a pad needs;
  `tent: open` opens the solder mask over it. `Backdrill { to:, stub:, from: }` drills the end of a through via away
  beyond `to`, its pads there with it.
- `route(nets, width:, clearance:, on:, vias:, profile:)` lets the router join what tracks and zones do not. Every pad is an
  end of its net, also where a pin has several, whatever the part joins inside. A pad that a pour does not reach gets a via
  to a piece of it that others hang on, else a wire. An exposed pad (wider than 1 mm, between other pads) on a net with a
  pour on another layer gets a grid of vias, 1.2 mm apart, as far as nothing is in the way; they are derived like the pour. Vias
  keep the target's `min_hole_to_hole` from the holes of pads, tracks and vias its `min_hole_to_copper` from the walls of
  holes without copper. For a net the
  most specific call counts: one that names it, then a query, then `all`; two equally specific ones conjoin. `on` names the
  layers it runs on; a pad on another layer is left within a millimetre of it. `vias` names the kinds the router may use
  (`[through]` without it); of those the stackup of the region
  at that place allows and the process makes it takes the one with the smallest span. `vias: []` forbids vias. To the edge
  of the board and to cutouts it keeps the target's `min_edge_clearance` (0.2 mm without a target), whatever its clearance: an
  edge carries no voltage. A layer
  the stackup does not have, or a profile that gives no width there, is `route.invalid`.
- Without a stated width: the profile's, else the width the net's `current` needs for 10 K rise by the equation of IPC-2221
  in outer copper of 35 µm, in steps of 0.05 mm (1 A: 0.35 mm, 2.5 A: 1.1 mm; above 10 A it wants a pour), but at
  least the target's `track` (0.25 mm without a target). Clearance and vias: the target's, else 0.2 mm, 0.3 mm drill and
  0.6 mm pad. Where one via does not carry the net's `current`, the router changes the layer with as many side by side as
  do. What the router cannot join is [`route.unrouted`].
- `zap check` reads the board with the stated and the pinned copper and routes nothing. Where connections are left to the
  router and nothing is pinned for the context, it says so once, [`pin.missing`], in place of a finding per open net,
  per loose end of its copper and per length of a track that waits for a wire. A front end that shows the board shows what the router finds now, and
  has [`pin.missing`] as information; so has `zap drc`, which checks that board. Where nothing states a place or copper,
  [`drc.unrouted`] is one finding at the root in place of one per net; a net with a waiver keeps its own. A context that allows no change has
  [`pin.stale`], an error.
- `teardrops(nets, style:, length:, width:)`, `via_fence(tracks.., net:, pitch:, offset:, clearance:, drill:, diameter:)` and
  `stitching(net, at:, clearance:, drill:, diameter:)` make copper by rule. A teardrop widens a track towards the pad or via
  it ends on: half as long as the pad is wide and as wide as the pad, but no longer than `length` and no wider than `width`;
  where there is no room for that length, a half or a quarter of it. For a net a call that names it counts before `all`. A
  fence stands around its tracks, `offset` from their centre lines, the vias evenly spaced and at most `pitch` apart; tracks
  closer than twice the offset share one. A stitching has a via at each point of the pattern `at`, so along a closed curve it
  is the shield of what lies inside. The vias go through the board. Without sizes they are the process's, and they keep what
  12.10 and the nets ask for, at least `clearance`, and the target's `min_hole_to_hole`.
- This copper is laid last, and gives way to all other copper but pours, which are made around it. Each teardrop and each via
  counts for itself: one without room is left out, and so is a via that joins copper of its net on fewer than two layers. A
  further track therefore takes away what is in its way and leaves the rest as it is. A fence or stitching without any via is
  [`route.generated`]; a call that names no track with a name, a length that is not above zero, a clearance below it, and a
  via with one of its two sizes or a drill as wide as its pad are [`layout.generated`].
- Copper, pours, teardrops, via fences and stitching are derived on every build. Automatic spans, solved poses and sketches are
  solver results: pinned in the lock and changed only as `docs/20-core-rebuild.typ` ("Pinned results") says. Results that no
  longer fit their inputs are [`pin.stale`], results of two related contexts that differ for one board [`pin.diverged`].

### 12.5 The board

The *board in force* for an instance is the nearest enclosing instance of kind `board`, else the root. `board_outline`,
`stackup_region`, `bend` and `keepin` belong to its module; elsewhere they are [`layout.no_board`].

- `board_outline(area, radius:)` is the edge, `fits(parts, margin:)` the rectangle around courtyards. Without an outline the
  board has `fits(all, margin: 1mm)`. Two different outlines are [`fact.conflict`].
- `keepout(area, on:, of:)` forbids copper, vias, parts or all of them; where copper is forbidden vias are, too;
  `keepin(area, height:)` limits how high parts stand over the face of the board they sit on, on either side. Both give
  [`layout.keepout`] where violated.
- `room(x, area:)` is a rule about places, not copper: the parts of `x`, a part or a submodule, lie in `area`, and on the
  sides of the board where `x` has parts no other part does. Without an `area` it is the rectangle around the courtyards of
  `x` in the frame of the module that states it, and only keeps others out. The placer obeys it, and what is violated all the
  same is [`layout.room`]. The rules of a submodule are those of its own layout; a room adds none.
- *Dimensions* are drawn in the board view and in the fabrication drawing, and nothing is laid out by them:
  `dimension(a, b, along:, offset:)` between two points or along one axis, `angle_dimension(at, a, b, radius:)`
  counterclockwise from `a` to `b`, `radius_dimension(of, toward:)` and `diameter_dimension(of, toward:)` of a circle, an arc or
  a round hole, `ordinate_dimension(point, along:, from:, offset:)` from a datum. Lengths are written in millimetres without a
  unit. The points are anchors (4.3), so a dimension follows what it measures. One of something without a radius is
  [`type.mismatch`], one that depends on where parts end up (`fits(..)`) [`layout.dimension`]. A dimension of a part
  that is not on the board is not drawn.
- `style(q, color:)` sets the display colour of nets: `#rgb`, `#rrggbb`, `#rrggbbaa` or a basic colour name of CSS; anything
  else is [`sch.invalid`]. A net has one colour in every view; where layout and schematic both state one, the schematic's
  counts.

### 12.6 Design rules

The design rules are `check` modules over the constructed board with the context's `target`. A finding carries the
location, and its span is the statement of one of the objects involved (for a pad the part's `let`): the one stated nearer
to the root, of equals the later in path order and site. Pins of a net that nothing joins are reported at the declaration
of the net's name.

| Code | Limit of `FabProfile` |
| --- | --- |
| `drc.clearance`, `drc.short` | `min_clearance`; overlapping copper of different nets |
| `drc.track_width` | `min_track`, for tracks and necks of areas |
| `drc.drill`, `drc.annular_ring`, `drc.via` | `min_drill`, `min_via_drill`; the rings; a via that joins fewer than two layers or has no ring |
| `drc.hole_to_hole` | `min_hole_to_hole`, `min_via_hole_to_hole` |
| `drc.hole_clearance` | `min_hole_to_copper`, from the wall of a hole without copper to copper of any net: an error for tracks, vias, areas and the pads of other parts, information for the pads of the part that has the hole, whose maker draws them so. A warning for a zone that keeps this limit and is nearer than the `clearance` it states, as at the holes of a tab in a panel (12.11) |
| `drc.outside` | none; a part with a pad or hole, or copper of a statement, beyond the outline or over it: one finding for each |
| `drc.edge_clearance` | `min_edge_clearance`, for what `drc.outside` does not name |
| `drc.copper_gap` | `min_clearance`, for gaps within one net |
| `drc.mask_sliver`, `drc.silk_width`, `drc.silk_over_pad` | `min_mask_sliver`, `min_silk_width`, `min_silk_to_pad` |
| `drc.silk_gap` | `min_silk_gap`: an estimate of 0.1 mm, as no fab of `std::fab` publishes one |
| `drc.courtyard_overlap` | overlapping courtyards on one side |
| `drc.unrouted`, `drc.dangling` | pads of a net that no copper joins, those of one pin included; a track end or via that reaches nothing |
| `drc.island` | none; copper of an area that hangs together with no pad, of a net that has pads, unless its zone states `islands: keep` |
| `drc.below_target` | a stated width, clearance, spacing or drill below the limits, at the statement |
| `board.zone_empty` | none; a zone of which no copper is left, at its statement |
| `via.kind`, `via.span` | a stated kind that is not that of the span; a span that no press of the lamination, or no step of the `process`, makes |
| `via.drill`, `via.ring`, `via.aspect` | drill, ring and depth per kind of via |
| `via.in_pad` | an open via in a pad up to 1 mm wide, or one the fab cannot fill |
| `via.backdrill` | a stub longer than stated, or drills that leave nothing joined |
| `via.stacking`, `via.spacing` | a via on an open one, or on one the fab does not stack on; holes too close, also to a flexible part |
| `layer.region`, `fab.stackup`, `fab.stiffener`, `bend.radius`, `bend.keepout` | 12.2; copper on a layer its region does not have |
| `mech.collision` | none; bodies in each other's way (14.4) |

A gap *within one shape*, or between shapes of one net or one drawing, that is narrower than its limit closes: the fab does
not etch it, removes the solder mask in it, or the ink fills it. `drc.copper_gap`, `drc.mask_sliver` and `drc.silk_gap` are
warnings and say how wide the gap is at its widest.

- A gap has both ends open, or none (a hole). A concave corner and the wedge between a track and a pad are none. A slot that
  ends in the shape counts from a length of 1 mm. What is shorter than the limit does not count, nor does a gap within
  1 µm of it.
- In copper the sides have to face each other along five times the limit, and nothing within 0.5 mm may join them; from
  1 mm on a gap counts though its sides are joined. Closing any other gap in one net changes no connection.
- In silkscreen there is one finding for each part or marking on a side.
### 12.7 Mirrored modules

`place(x, mirror: y)` mirrors the layout of the module instance `x` about its own y axis, `mirror: x` about its x axis, as
`mirror` (13.1) does with a shape. Everything stays on its side of the board and on its layer; `side: bottom` is another
operation, and the pose applies `mirror`, `side`, `rot` and `at` in this order. Nothing is mirrored that does not say so. A
component, a board and a module that contains a board have no mirror image [`layout.mirror`].

| In the module | In the mirrored copy |
| --- | --- |
| a point: the origin of a part, a node, a via, a junction | the mirror image of the point |
| a region: of a zone, `copper`, `cut`, `marking`, `keepout`, `keepin`, `room` | the mirror image; pours are constructed anew from it |
| the frame of a submodule | the mirror image, so its layout is mirrored too; two mirrors cancel |
| a component | the same package, *not* mirrored: its x axis points in the mirror image of its direction. `rot: a` becomes `180° - a` for `y` and `-a` for `x`, on both sides of the board |
| `rel(p, (dx, dy))` with a pin or part `p` | `(dx, -dy)` in the frame of the part, from where `p` lies in the copy |
| layers, sides, widths, clearances, via spans | the same |

So a pad on its package's x axis lies exactly at the mirror image, as both pads of the chip and SOD families do.
Other pads may lie elsewhere: of a SOT-23, pads 1 and 2 change places.

- *Copper at pads.* The end of a track belongs to its pin and goes to the pad of that pin in the copy; the items of the path
  keep their mirrored points. A pad is *met* when the mirror image of its centre lies on a pad of the same pin in the copy. A
  manual span whose end pad is not met, and a `copper` shape that touches a pad in the module and not in the copy, is
  [`layout.mirror_pad`] at the `track` or `copper`, once per copy, with a label at the part's `let`. The span is drawn to the
  pad where it is, the shape stays at its mirror image, and the design rules (12.6) report what that shorts or leaves open.
  An automatic span is routed to the pad and gives no finding; a zone pours around the pads that are there.
- *Relations* stated in the module hold in its own frame: `dist_x`, `dist_y`, `angle`, `dir`, `order` and the direction of a
  row or column mean the same as without `mirror`. Distances count from the pads where they lie in the copy, so a bound
  that holds in the module can be violated in a copy: [`layout.relation`] with the path of the copy. A relation stated outside
  sees the poses in its own frame.
- *Open poses and automatic spans* are solved for each copy. Without a pinned result the solver starts from the mirror image
  of the result of the first instance of the module, in path order, with equal parameters and without `mirror`.
- *A copy that deviates* is patched at its path (8.10), in coordinates of the module's frame:
  `override right#w { path: [auto()] }`. An outer `place(right.u, ..)` states a pose in that frame as well.

### 12.8 Signals and supplies

`std::si` states what signals and supplies need of the finished board, and checks in Zap judge it with the design rules.
What a design does not ask for costs nothing, but one thing holds unasked: a net that is `HighSpeed` (9.2) runs over a
reference plane. *Reference* are the nets that are `Return` or `Supply` and those named by a profile.

- `impedance_profile(single:, diff:, on:, reference:, gap:)` is a value: the impedance of a trace, of a pair with `gap`
  between its halves, or of both, over the planes of `reference`. `route(.., profile:)` and `profile(tracks, to:)` (12.3)
  give copper the width that the stackup in force needs for it on each layer, in the middle of the range. The finished
  lines are held to the range [`si.impedance`]; so are nets with a required `impedance` (9.3). Up to 3 mm in all, or a
  tenth of the net, may differ: its ends and the bends that match a pair.
- `xsignal(name, from:, to:)` is a signal from pin to pin over any number of nets: through resistors, capacitors and
  inductors (by their models, 9.9), over conductors with a stated length (9.8), and from `a` to `b` of
  `passes(a, b)`. Of several ways the one through the fewest parts counts. Without a way it is [`si.no_path`].
- `match_length(group, within:, to:)`, `match_delay(..)`: the nets and xSignals of the group differ by at most `within`
  from `to`, else from the longest [`si.skew`]; also `skew` and `same_length` of tracks.
- `max_length(of, max)` [`si.length`], `max_delay(of, max)` [`si.delay`], `max_vias(of, n)` [`si.vias`]: limits of a net, of
  each net of an interface, or of an xSignal. So is a required `length`; `path_length` is [`si.length`] too.
- `return_path(of, margin:, within:)` asks for planes that reach `margin` beyond the track [`si.return_gap`], and for a via of
  the reference, or a capacitor between two references, `within` the distance of a via that changes the plane
  [`si.return_via`]. A `HighSpeed` net has 0.2 mm and 2 mm unasked.
- `max_parallel(aggressor, victim:, length:, gap:, widths:, across:)`: nets run beside the aggressor for at most `length` in all while
  closer than `gap`, or than `widths` times its width; with `across` on the neighbouring layer [`si.parallel`]. The halves
  of a pair do not count.
- `supply_vias(pins, count:, drill:, within:)` [`pdn.vias`], `plane_cover(part, of:, on:, min:)` [`pdn.cover`] and
  `plane_neck(of:, on:, min:)` [`pdn.neck`] hold the vias near supply pins, the share of the area under a part that
  a net covers, and the narrowest place of its areas. A via counts for the pads that copper joins it to; pads of one pin
  that neither copper nor the part (`joined`) joins each need theirs.

- `max_drop(of, max:)` holds what the copper of a net loses between its source and each pin that draws from it
  [`pdn.drop`]. So does an operating `require(pin, voltage:)`, unasked, where what the net has at least is too low for the
  pin after the drop.

The *current* through a net is asked for unasked, wherever something states it; what gets warmer than `copper_rise` of the
context (10.1) is [`pdn.current`], once per net and kind of conductor (track, neck of an area, via) with the number of them.
A `Supply` whose current follows from nothing is [`pdn.unstated`], information; a `max_drop` of such a net cannot be checked,
which is [`pdn.drop`].

- A pin draws the most that a `LoadModel` (`draws`) or an operating `require(.., current:)` admits. What is drawn behind an
  inductor, a diode, a resistance or a linear regulator (with its quiescent current) is drawn in front of it, too; a
  resistance from 100 Ω on passes nothing on, as no supply is meant to run through it.
- The `current` of a net is all that it carries. Without one, the limit of its source (`provide(.., current:)`, a
  regulator's) bounds what the pins take that say nothing. Such a rest goes to one part at a time, and of all these cases the
  worst counts for each place.
- Current starts at the pins that provide or regulate the net or feed it from another one, else at a connector. A `Return`
  net carries back what its parts draw, to where the supplies come from.
- Copper is a sheet of the thickness the stackup gives its layer (1.724 · 10⁻⁸ Ωm, 20 °C), the barrel of a via 20 µm
  thick; what fills a via counts for nothing. The rise is that of a long conductor by the equation of IPC-2221,
  I = k · ΔT^0.44 · A^0.725 with k = 0.048 outside and 0.024 inside and A in square mils. Planes beside it make copper
  cooler and neighbours that carry current make it warmer than that; neither is counted.

*Length* runs along the centre lines from pin to pin, with the barrels of vias from the middle of one copper layer to that
of the other; of a net with more than two pins it is that between the two farthest apart. *Impedance* and *delay* are
ranges as wide as their model is uncertain, and a limit is violated when the whole range misses it; `match_delay` compares
the nominal values. Copper whose ends the board does not join yet is not matched. Pads of one pin are places of their own:
no length leads through the part from one to another, unless it joins them inside (`joined`); of a pin that a limit names
the nearest pad counts.

### 12.9 Assembly

What an assembler takes and what makes a joint fail are `check` modules like the design rules. One with a parameter
`assembly: Assembly` beside its `target` runs once for everybody who puts parts on the board: the `smt` and `tht` stages of
one provider are one order, the stages `hand` of one are another. The limits are those of its *service*
(`std::fab::AssemblyService`, 10.4). Without one, as in house or by hand, only the rules that need no limit of a service run.
Parts that are not fitted count for nothing.

| Code | What is found | Limit of `AssemblyService` |
| --- | --- | --- |
| `assembly.pitch` | leads of one row, or balls of an array, too close from centre to centre | `min_pitch`, `min_ball_pitch` |
| `assembly.chip` | a part with two lands whose body is more than a tenth shorter | `min_chip` |
| `assembly.sides` | parts on both sides for a service that assembles one; a part on the other side than its `smt` stage says | `double_sided` |
| `assembly.board` | a board that is too small or too large, too thin or too thick, with other layers, a panel with V-scores the service does not take, or an order of too few or too many | `v_scores`, `min_side`, `max_short`, `max_long`, `min_thickness`, `max_thickness`, `copper_layers`, `min_boards`, `max_boards` |
| `assembly.fiducials` | a side with parts of `smt` stages and too few fiducials | `fiducials`, `fiducial_to_edge` |
| `assembly.spacing` | two parts on one side too close, by body and lands | `part_gaps`, by the classes of the packages |
| `assembly.edge` | a part of an `smt` stage near the outer edge, by body and lands | `part_to_edge` |
| `assembly.break_line` | in a panel instead: any part, or copper, near the edge | `part_to_break`, `copper_to_break` |
| `assembly.stencil` | an opening whose area by that of its walls is too small in the thinnest usual stencil | `stencil`, `min_area_ratio` |
| `assembly.tombstone` | none; a part up to 1.7 mm long, one land left by copper around three quarters of its edge, the other around less than half of that | |
| `assembly.thermal` | none; a plated hole of a part that an area of at least 1 cm² joins around three quarters of its edge | |
| `assembly.via_in_pad` | none; an open via that cuts into the edge of a land, or of more than 0.3 mm in one wider than 1 mm | |

- The first five are what the service refuses, and errors. The others are what it recommends, or what may fail: warnings.
- With `panel: provider` in a `fab` stage the provider makes the panel: the board may be smaller than `min_side`, the rails
  have the fiducials, and the outer edge is where the board is broken out. A cutout is no edge here.
- A part that reaches over the edge, or ends within 0.1 mm of it, is meant to, like a plug or a socket, and is not near it.
- The class of a package is the length of the nearest chip for parts with two lands, else the family in the name of the
  footprint (`TSSOP-16_..`, `LQFP-48_..`). Connectors and modules have none, and no `part_gaps`.
- A *fiducial* is a part with one round pad without paste, bare of solder mask around it for a quarter of its diameter or
  more: `Fiducial` of `std::mech`, or an imported footprint. Like a mounting hole it needs no stage and is in no list.
- `via.in_pad` (12.6) has the open via in the middle of a narrow land.

### 12.10 Spacing by voltage

How far copper has to be from other copper follows from the voltage between them. `std::insulation` says what a net cannot
say of itself, `std::layout::spacing` has the tables of the standards and the rules. The routers and the pours keep the same
distances (12.4).

- `mains(nets, nominal:, category:, between:)`: these nets are fed from the mains; `nominal` is the r.m.s. voltage from line to
  neutral, `category` the overvoltage category. Among each other they keep functional insulation. A pin that is `nc` but has the
  voltage, such as the free contact of a relay, is listed too.
- `insulation(of, class:, others:, working:, impulse:, edge:, holes:)`: the nets of `of` are insulated from those of `others`, else
  from all other copper of the board. `class` is `basic`, `supplementary`, `reinforced` or `functional`, which says that nobody
  has to be protected. `working` is the r.m.s. or DC voltage across it, `impulse` the highest surge; nets of `mains` on a side
  have both. `edge` and `holes` keep the distance to the outer edge and to holes without copper, too.
- `environment` of the context (10.1): `pollution`, `altitude`, `material` of the laminate and `coating` of the copper. Without a
  material or a coating the worst one counts. `ipc_2221` names the revision of IPC-2221: `revision_b`, `revision_c`, or
  `strictest`, the default, which takes the larger distance of the two for each voltage and each kind of copper.

*Function.* Two nets of one ground keep the distance of IPC-2221, table 6-1, for the highest voltage there can be between
them [`spacing.function`]. The voltage of a net is the range that its sources state, else the one it settled to, against its
ground. Grounds that a resistor or a ferrite bead joins are one. The column goes by the pieces: copper inside, pads, copper
under the solder mask where `coating` is `solder_mask`, other copper; of two pieces the larger distance counts. A `functional`
insulation without an `impulse` takes its `working` voltage instead of those of the nets. Above 500 V the rate of the table is
added for each volt beyond, or taken for the whole voltage if that is more. The finding names the revision.

*Insulation* keeps two distances of IEC 60664-1:

- the *clearance* through air [`spacing.clearance`], for the impulse and for the peak of the working voltage, at the altitude.
  Reinforced insulation takes the next higher preferred impulse and 1.6 times the peak. On one inner layer it is kept as well.
- the *creepage distance* along the surface [`spacing.creepage`], for the working voltage, the pollution and the material; twice
  that for reinforced insulation, and never less than the clearance. The path goes around cutouts, notches and holes without
  copper, and over the edge to the other side. A slot narrower than 0.25, 1 or 1.5 mm at pollution degree 1, 2 or 3 does not
  count.

Tables are not interpolated: the next higher row counts. A coating gives nothing here, as IEC 60664-3 asks for tests of it. Of
nets of `mains` among each other both are [`spacing.function`]. Where copper of the two sides lies over each other with only
laminate between, the finding [`spacing.solid`] says so: for that the standard has tests and no distance.

What is missing is said, not guessed. [`spacing.unstated`]: insulation without an impulse or a working voltage, without the
pollution or the altitude, or beyond the tables. [`spacing.assumed`]: nets of 60 V or more that no `mains` or `insulation`
names, for which only the distance for function is checked, and a missing altitude where it would matter.
[`spacing.voltage`]: grounds that nothing joins or insulates, and nets without a known voltage on a board with insulation, or
with more than 60 V, or more than 30 V r.m.s. on a net whose voltage changes its sign. On any other board only those that leave
it at a connector or a port of the root are told, [`spacing.unknown`]; `zap ready` lists them all [`spacing.unjudged`], and
says which tables were used and that they were read from public copies [`spacing.source`].

The rules prove distances between copper of the board, with the values stated. They do not look at the insulation inside of
parts, at metal beside the board, or at copper of a third net that shortens a path, and they replace no test and no
certification.

### 12.11 Panels

A `panel` module lays several boards out in one piece. `Panel` of `std::panel` is the usual one, and a project can write its
own: rails, fiducials, tooling holes and the holes of a tab are ordinary parts and geometry.

```
context Series { root: Panel(of: [Main]), quantity: 20 }
context Kit { root: Panel(of: [Main, Probe], array: (2, 3)) }
context Scored { root: Panel(of: [Main], by: score) }
```

- *Boards.* Each design in `of` is laid out as it is alone, in the context of the panel and from the pins of its own module,
  and then put on the panel. Nothing is placed or routed there, and an edit of a board reaches all its copies. Boards on one
  panel are cut apart: their open ports are open on purpose, and their grounds need no tie.
- *Array.* `array` states columns and rows. The designs take the columns by turns, or the rows where there are fewer
  columns than designs. Without `array` the panel solver chooses the columns, the rows and a quarter turn for each design
  that waste least within `side` of the rules and the limits of the services in the context, with as many boards of each
  design and at most `most`. Its result is pinned in `zap.lock/panel`; `zap solve panel` asks for it anew.
- *Breaking apart.* `by: tabs` routes a gap around the boards and leaves tabs with a row of holes at the edge of each board.
  The solver moves them along the edge, away from parts and tracks. `by: score` puts the boards edge to edge with V-scores
  straight across the panel, which needs straight edges that nothing reaches over, and boards of one height in a row and of
  one width in a column. `break_line(from, to:, by:)` states such a line in any layout of a board or a panel.
- *Limits.* `std::fab::PanelRules` says how a fab takes a panel: `JlcpcbPanel` and `PcbwayPanel`, by the maker of the target
  unless `rules` states them. A panel shorter than the assembler takes gets wider rails. An array that cannot be made is
  [`panel.unsolved`].
- *Rules.* The size, the fiducials and the layers of 12.9 are asked of the panel, `assembly.break_line` of the break lines
  instead of its edge. A row of three or more bare holes in one part is meant to break, and no [`drc.hole_to_hole`]. The
  boards are poured before they have these holes: a zone that comes nearer to them than its `clearance` is
  [`drc.hole_clearance`], and ends farther from the edge with an `area` or a `keepout`.
- *Files.* Gerbers, drills, placement and BOM are of the whole panel. V-scores are lines marked `V-CUT` in the file of the
  outline, or in a file of their own (`Vcut`) where `score_layer` of the rules is `own`.
- *Quantities.* `quantity` counts panels, and a quote has the price for a panel and for a board. With `panel: provider` in a `fab` stage the
  provider makes the panel, and the root is the board itself.

### 12.12 Test fixtures

A test fixture is a design like any other: a board with a needle under each place where a net of another board can be
touched. It has a layout, pins, a context, `zap ready` and the files of every board. `Fixture` of `std::fixture` is the usual
one, with its parameters; a project writes its own as it writes any board.

```
context Tester { root: Fixture(plan: needles(of: Main())), target: JlcpcbStandard2L }
```

- *The plan.* `needles(of:, side:, min_width:, pitch:)` asks for a `NeedlePlan` of the board `of`: which nets have a needle and
  where, the bare round holes from 2 mm for guide pins, and the outline. A parameter of the root of a context that has such a
  question gets the answer: the board under test is laid out as it is alone, from its own pins, and the places are those of a
  `test` stage (10.4), one for each net: a test point first, then the joint of a pin in a hole, a pad without a part, an open
  via. Until then the plan has no needles, with `solved: false`.
- *Coordinates.* The plan is seen from above the needles. From `bottom` its coordinates are those of the board under test,
  from `top` that board lies on its face and x is mirrored. `fixture.seat` and `fixture.turn` say where it stands in a device
  with both (14.4).
- *What it says.* The nets without a needle are [`fixture.unreached`], with what helps. A board under test whose routing is
  not pinned, or was pinned for something else, is said as for itself ([`pin.missing`], [`pin.stale`]).
- An edit of the board under test moves the needles, and the pinned routing of the fixture is then [`pin.stale`] until
  `zap solve`.
- A device with a fixture in it takes the plan as its own parameter and hands it on: `device Bench(plan: NeedlePlan =
  needles(of: Main())) { let fixture = Fixture(plan: plan) .. }`. A `Fixture` further in that asks for itself gets no answer.
- `scope(of: panel, ..)` numbers the parts of a panel for the assembler (10.3).

## 13. Geometry

### 13.1 Values

Points, curves, regions and solids are values with exact coordinates in nanometres. Constructors take single values
[`type.not_exact`]; write `.nominal`, `.min` or `.max` of a range. `std/geometry.zap` lists the functions. Arguments of
which there is no shape (a circle of diameter 0, a radius above half the shorter side, `at(c, 120%)`, a pattern without
pitch and number) are [`geom.invalid`].

A shape is known as soon as what it reads is: from literals and parameters in phase 1, over fields in phase 2, over the
place of a part or a solved sketch in phase 4. Structure may read only the first (8.1).

- Curves: `segment`, `arc` (counter-clockwise around `center`; an end that is not on the circle is moved onto it along
  its radius), `polyline`, `spline` (through the points, natural ends). `at(c, t)` is the point at the fraction `t` of the length. `x.start`,
  `x.end`, `x.center` (arcs), `x.normal`.
- `cut(c, away:, least:)` is the list of the parts of a curve outside of regions, each at least `least` long; a part may
  run along the edge of a region.
- Regions: `rect(w, h, at:, radius:)` and `circle(d, center:)` around their centre, `polygon`, `slot(from:, to:, width:)`
  with round ends, `closed(curve)` (an open curve is closed by a segment), `boundary`, `union`, `+`, `-`, `&`, `offset`
  (round corners outward; a negative amount shrinks), `outline(a, width:)` (the band inside the edge), `fillet` (rounds
  convex corners), `bounds([a, b], margin:)` (the rectangle around all of them). Members: `left`, `right`, `top`, `bottom` (edges of the bounding box), `centroid`. Outlines run
  counter-clockwise from their leftmost corner (of several the lowest), holes clockwise.
- Set operations, `offset` and `outline` work on chords: an arc is replaced by chords at most 1 µm away from it (of a
  radius above 100 mm: a 100,000th of the radius). Everything else keeps arcs. Measures of such an area are approximate
  and their interval holds the true value.
- Transforms of any shape: `translate`, `rotate(s, by:, about:)`, `mirror(s, axis:)` about the axis. They are exact for
  translations, mirrors and multiples of 90°; other results are rounded once per coordinate. Arcs stay arcs.
- Measures: `distance` (of points, or the gap between shapes), `length`, `area`. They are exact where the result is rational by construction (areas of polygons)
  and else approximate.
- Solids: `cuboid(from:, to:)`, `extrude(region, height:)`, `cylinder(d:, height:)`, on z = 0 where not stated, and `prism(region,
  along:, from:, to:)`, swept along `x` (the region is in the plane (y, z)) or `y` (in (x, z)). A prism turns by multiples
  of 90° only.
- `construction(x)` marks a shape that is never manufactured. `step(path)` is the solid of a
  STEP file.
- `import_shape(path, layer:, unit:, fit:, block:)` is what a DXF, SVG or IDX file draws. `layer` is a layer of a DXF file,
  or the id or label of a group or an object of an SVG file; without it every layer that is shown counts. In an IDX file,
  a board from mechanical design, the layers are `BOARD` (the outline with its cutouts, the one that is shown), `HOLES`,
  `HOLES_PLATED`, and for areas `KEEPOUT_ROUTE`, `KEEPOUT_VIA`, `KEEPOUT_COMPONENT` and the same with `KEEPIN`, with `_TOP`
  or `_BOTTOM` where the area is about one side; every hole and area also has a layer of its own name. `block` is a block of a
  DXF file, in its own coordinates. A path is relative to the file that writes it; one that begins with `/` starts at the
  root of the project. A file, layer or block that does not exist is [`import.missing`], a file that is none of these formats
  [`import.unreadable`]. Where the file does not state its unit, or holds lines that are not imported, the call has the
  warning [`import.incomplete`].
- A drawing has the size its file states. `unit: 1mm` is the length of one of its units instead; `fit: (12mm, 6mm)` scales
  it evenly into that box, with the lower left corner of its lines at the origin. Y points up. Lines, arcs and circles stay
  what they are, other curves become chords at most 1 µm away; coordinates are rounded once. Ends within 1 µm of each other
  are joined, and a line that is drawn twice counts once.
- `import_raster(path, width:, trace:, threshold:, invert:, tolerance:, min_area:)` is what a PNG or JPEG file shows, as a
  drawing. The picture becomes `width` wide, its height follows, and its lower left corner is the origin. Ink is what is
  darker than `threshold`, from 0% (black) to 100% (white), with `invert: true` what is brighter; what is transparent is
  ground either way. The picture of a camera stands upright as its EXIF data say.
  - `trace: outline` gives the edges between ink and ground. An edge lies between two pixels where the brightness, linear
    between their centres, passes the threshold. No line is farther from it than `tolerance`, by default half a pixel: a
    pixel whose centre is farther than that from the lines is on its side of them. Ink that touches at a corner hangs
    together, ground does not. Spots of ink and holes in it smaller than `min_area` are left out.
  - `trace: centerline` gives a line along the middle of each stroke, from fork to fork, for `line` and `stroke`;
    `painted(..)` draws each as wide as its ink is, to a pixel. A line is at most `tolerance`, by default a pixel, and one
    pixel more from the middle; where strokes meet or bend sharply it cuts the corner by up to half their width.
  - `trace: halftone(pitch:, smallest:, angle:)` gives round dots on a grid through the middle of the picture. The area of a
    dot is proportional to the darkness of the square of side `pitch` around it, and in a black one its diameter is `pitch -
    smallest`; one with a diameter below `smallest` is left out. So no dot and no gap is smaller than `smallest`.
    `threshold`, `tolerance` and `min_area` do not matter.
  The same file and arguments give the same curves on every machine. A picture without ink, one of more than 40 million
  pixels and a halftone of more than 50,000 dots are errors ([`geom.invalid`], [`import.unreadable`]). Lines and spots that
  are too thin for the fab, and gaps that are too narrow, are said by the rules of 12.6, as of any other shape
  (`drc.silk_width`, `drc.track_width`, `drc.silk_gap`, `drc.copper_gap`).
- A drawing is a `Curve` that may have several parts. `closed(d)` is the area inside its outlines: one inside another is a
  hole, inside that an area again; an open outline is [`geom.invalid`] and the message says where the gap is. `painted(d)`
  is the area that is painted: what the file fills, and its lines as wide as they are drawn. Transforms, `construction` and
  `stroke` take all parts; every other function needs a drawing with one curve [`geom.invalid`].

### 13.2 Sketches

`sketch { .. }` is a value of type `Sketch`: a block of `let`s (entities) and relations [`kind.body`]. The solver moves the
entities as little as possible from where they are written until all relations hold; `fixed` points and constants stay.
Without a solution: [`solve.conflict`]. The solved entities are members (`s.edge`) [`type.unknown_member`], known in phase 4.

The start is always the written position, never an earlier solution: equal text gives an equal sketch. An entity that no
relation reaches keeps its coordinates to the nanometre. A dimension may be a range; the entity moves only as far as its
nearest end. A subject is an entity, one of its members (`edge.start`, `hole.center`, `plate.left`) or a constant; dimensions
may read parameters and fields, not entities. The relations are those of 12.3 between shapes. A relation the solver has no
equation for (on a spline, on a computed point like `edge.at(50%)`, `align` in a circle, `between`) is
[`solve.unsupported`]; a sketch that comes to no rest is [`solve.no_convergence`], one whose solution is no shape
[`solve.invalid_result`]. A sketch with a finding has no members with values.

### 13.3 Patterns

A pattern is a collection of points with lattice keys. `axis(n:, pitch:, dir:, origin:)`, `along(curve, pitch: | n:)` (with
both ends) and `polar(center:, d:, n:, start:)` have the keys `0..n`. `grid(pitch:, n: | extent:, origin:)` has `(i, j)` for the
point `origin + (i * px, j * py)`: from `(0, 0)` with `n`, every point inside the extent or on its edge with `extent`.
`product(p, q)` adds the points of two patterns, with the keys joined: replication along two construction lines is
`product(along(a, pitch: x), along(b, pitch: y))`. On a closed curve `along(c, n:)` divides the whole curve and its start is not
repeated. `clip(p, inside:)` keeps the points inside or on the
edge *with their keys*. `alternate(p, [a, b])` is a collection with `p`'s keys: element `(i + j) mod len`.

A pattern *only in one region* is `p.clip(region)`: the region is any region value (`board_area & window - hole`), and
instances, vias and shapes made from the clipped pattern exist only there. `grid(extent:)` fills a region. A relation is
limited to a region by `within` (12.3), a pour by `area` (12.4), a waiver by `within` (11.2).

`let t: {keys(p): Via} = ..` makes an instance per point; the keys are structure and so need phase 1 [`phase.too_late`].

## 14. Schematic, packages, symbols, bodies and documents

### 14.1 The schematic

The facts of `std::schematic` say how the module's own canvas is drawn, never what is connected. Coordinates have y up; what
is not stated is arranged automatically.

- `place(x, at:, rot:, mirror:)` places a symbol; `rot` is a multiple of 90°, counterclockwise from the drawing of the
  symbol, where a part with two pins lies with its anode, else its first pin, on the left. A stated `rot` holds alone, `0deg`
  too. Only without one the sheet turns such a part to fit its nets: upright on a supply or a ground, supply up and ground
  down. A submodule has all ports on one side, the right; `mirror` moves them to the left. The module's own ports stand on
  one port tab at the edge of its canvas, which is not placed.
- `label(p, style:)` sets how a net's label looks, at every pin of a net or at one pin: `name`, `input`, `output`, `bidir`,
  `power`, `ground`. A net drawn in several pieces has a label at each; text alone never connects. Where labels are written
  in capitals, two that would read alike stay as written [`sch.label_ambiguous`].
- `wire(a, to: b, via: [..])` gives the way of a drawn wire. Its legs are horizontal or vertical, and `a` and `b` are on one
  net [`sch.wire_net`]. Between two interface values it is one bus; each member of `a` is on one net with that of `b`.
- Interface ports that share two signals or more are joined by a bus: one thick line, into which pins on the nets of its
  members enter with the member's name. Pins far from the bus, and on a crowded bus all but those of the nearest symbols,
  have a label instead of a wire, and so has the member at the bus. A port with supplies and returns only has a rail symbol
  at each member, unless a `wire` between two of them is stated.
- `expand(x)` draws a submodule inline: its own canvas in a box, with its port tab outside of the box on the edge, where the
  wires of the parent end. Its own nets are labelled with their names there; one that reads like another net of
  the canvas is [`sch.label_ambiguous`]. The canvas is arranged as without the `expand`; what the box would cover is drawn
  further away, a stated position too, and the stated position stays as it is.
- `style(q, color:, width:)` styles nets and instances; `width` is that of the lines, above 0 and at most 1.27 mm.
- The relations `near`, `apart`, `clearance`, `dist`, `dist_x`, `dist_y`, `align` (not on a circle), `order`,
  `distribute` and `symmetric` (about a horizontal or vertical line) arrange symbols of one canvas; any other is
  [`sch.invalid`]. Gaps are measured between the drawn symbols, distances between their
  origins, both to one step of the raster of 1.27 mm. `near` moves its first symbol, a pin stands for its symbol. A symbol
  with a stated position stays. No relation puts a symbol on another one: it goes to the nearest free place that meets its
  relations. A relation that the finished sheet does not meet, or only with symbols on each other, is [`sch.invalid`].
- A rotation, leg or expansion that is not possible (also `expand` of a component) is [`sch.invalid`], and so is a `wire`
  of several nets that is not between interface ports, or where a symbol does not have the members side by side, as on a connector.

### 14.2 Packages

A `package` module makes a land pattern in the frame of the part, seen from its side of the board: `pad(id, shape:, at:,
rot:, layers:, drill:, slot:, plated:, mask:, paste:, pasted:, pin:)`, `line(on:, shape:, width:)` for a stroke of silkscreen
or drawing, `marking(on:, shape:)` for an area of them and for the courtyard, and `body` (14.4). `footprint(name, rows:)`
gives the name of the pattern in fabrication files, by default that of the module.

- A pad is on the side of the part (`near`), on the other one (`far`, as the lower contacts of an edge connector), or
  `through`, which needs a `drill`, or a `slot` with width and height; the others take none [`package.pad`]. A hole that is
  not `plated` has no copper.
- `mask` and `paste` are how far the openings reach beyond the copper, by default the target's values. A negative reach that
  leaves nothing leaves no opening. A through pad and one with `pasted: false` have no paste.
- `marking` and `line` on `mask` and `paste` are openings of their own: a stencil in windows over a thermal pad, a hole without
  copper that the mask keeps clear of. On `silk` a `marking` is filled; `fab` and `assembly` show its edges.
- Two pads of one id are [`fact.duplicate`]. Without a courtyard the box around the pads is one.
- A pattern holds pads, bodies and shapes on `silk`, `mask`, `paste`, `fab`, `assembly` and `courtyard`. Any other statement of the
  layout, such as a `keepout`, or a shape on another layer has no effect there and is [`package.statement`].
- An assertion that fails refuses the arguments: the part has no land pattern, and [`assert.failed`] stands at its `let`.

A component names its land pattern with the parameter `package: Package`: a generated family of std, `Fixed("name")`, or
`Custom(M(..))` for a `package` module. The families are `package` modules too: `std::package::pattern` gives the one behind a
`Package`, for the density, land and height that the part states and the drawing rules of the target. A module in
`Custom` gets the density and the rules too, where it has the parameters `density: Density` and `style: Style` and
`M(..)` leaves them out. `pads: {Pin: PadId}` maps pins to pads; without it a pin gets the pad whose `pin` is its name,
else pins get the pads in path order, with
`footprint(rows: n)` from `n` equal runs of pins in turns. A pad the pattern lacks, a pin without a pad, or an entry for what
is no pin, is [`package.pad`] at the parameter; with `package: Unspecified` the map waits until one is chosen. A copper pad that `pads` leaves out is
[`package.pad_unnamed`], unless `unconnected: PadId` names it. Several pads of one pin are apart until copper
joins them; `joined: {Pin: Bool}` names the pins that the part joins inside, such as the shell of a connector. `[]` states that
the pattern has no pad for a pin.

`Fixed("name")` is the file `footprints/name.kicad_mod` of the project; one that is missing or cannot be read is
[`footprint.unknown_package`]. A part without a land pattern is drawn with a stand-in in the views only. Nothing is ever
manufactured from one: `zap export` ends with [`footprint.unspecified`] for a part whose package is not decided, also where a
finding is waived.

A board is manufactured only without findings against it. `zap export` makes no fab folder, and ends with those findings, while
there is an error among them or a net is not connected (`drc.unrouted`, a warning elsewhere), or a part that an assembler orders has no order number ([`fab.not_assembled`], which
nothing waives; `--assembly jlcpcb` asks for the numbers too where no stage says who assembles). A waived finding is none. With
`--with-errors` the folder is made all the same, and its job file lists them under `Findings`. The files for other people alone
(`--step`, `--idx`, `--idf`, `--kicad`, `--typst` without `--fab`) are written of any board. An editor session makes the same
folder by the same rule (`design.export`); an agent cannot take the findings there. Made or refused, an export also counts the
warnings about what is manufactured (`drc.island`, `package.pad_unnamed`, `pin.stale` and the others about parts, copper, layers
and holes); they do not keep the folder from being made.

### 14.3 Symbols

A component names its drawing with `symbol: Symbol`: a standard one, `Box { left: [[..]], .. }` with groups of pins by side,
or `Custom(M(..))` for a `symbol` module. Such a module draws with `stroke(curve, width:, filled:, pin:)`, where `pin` names
the anchor without whose pin the stroke is left out, and says with `pin_anchor(name, at:, edge:, lead:, also:)` where each
pin leaves: a line of the length `lead` leads from `at` into the drawing, and `also` are other names of the pin. The standard
drawings are `symbol` modules too: `std::symbol::drawing` gives the one behind a `Symbol`. Boxes and connectors have none,
their form follows from the pins and texts.

A pin has the anchor of its path, else of its last name (`a.inp` is `inp`), else of that name without a unit of one character
(`inp_a`), in any case of letters. `OpAmp { units: n }` is drawn `n` times, the pins split by what stands before or after that
name; a pin that only one unit has belongs to all. A pin without an anchor, two pins at one, or more units than the symbol has
are [`symbol.pin`] at the parameter.

`default Symbol(style: iec)` draws the standard symbols of its scope and below with the signs of IEC 60617, `ansi` with those
of ANSI Y32.2, as without a statement. It reaches every component with a parameter `symbol: Symbol`, those of the project too,
in the order of every `default` (8.10): that of a context is over all. The styles differ for resistors, polarized
capacitors, diodes and amplifiers; the other parts have one sign in both. The pins stand at the same places, so a change of
the style moves nothing. A `Custom` symbol, a `Box` and a connector have no style.
On a sheet the connection points lie on the grid of 2.54 mm, and the last half square before one belongs to the trace. An
anchor beside the grid, or with a shorter lead, has its connection point on the next grid point outward. The standard
drawings of two pins turn with what they connect and are drawn narrow where something passes close beside them; other
drawings turn only where the sheet says so.

### 14.4 Bodies

`body(solid, material:, at:, rot:, tilt:)` adds a solid to the module. `place(x, at: (x, y, z), rot:, tilt:)` in
`x.mech.zap` puts a child into the module's 3D frame. `tilt: (a, b)` turns by `a` about x and then by `b` about y, `rot`
then about z, and `at` moves; the axes do not turn along, so the three angles reach every orientation. A child without a
`place` stands in the frame of its module. Of several bodies of one module at most one goes without a name (`let post =
body(..)`): a second one is [`fact.duplicate`]. `Gold` is the material of plated contacts.

- The frame of a board has z = 0 at its lower face, that of a part z = 0 at the face of the board it sits on.
- The bodies of a `package` module and those that a component states are the body of the part, in place of a generated
  one. A solid from `step(path)` keeps the colours of its file, whatever `material` says.
- An enclosure is a module or, if it is bought, a component, which has a BOM line: `let case = Enclosure()`. What the
  board needs of it are `out`s, such as `out post: Point3` for `place(pcb, at: case.post)`.
- A component is no part of the board, and has no footprint or position on it, if a mech file places it, if it stands
  outside of the one `board` of the design, or if it states a body and no package.
  - Bodies that overlap by more than 0.05 mm, the tolerance of imported models, are [`mech.collision`]: two parts, a part and
    a body beside the board, the board and such a body, and a part and the board that is folded over it. It is judged `flat`,
    `bent` and in every `fold_state` (12.2); there is one finding for each pair, which names both and the states. Bodies
    beside the board are not compared with each other: a screw reaches into its thread. A STEP file that nobody can import
    leaves the generated body of its part.
  - `clearance(a, b, min:)` in `x.mech.zap` asks for a distance between the bodies of `a` and those of `b`, each with all that is
    in it; the board belongs to its module. Where one state does not keep it, it is [`layout.relation`] with the closest pair.

*Devices.* Each board of a `device` is built and laid out as it is alone, in the context of the device and from the pins of
its own module: `zap solve` pins them. The device itself has no copper and no files for a fab [`fab.device`]. `zap view
--board --3d --png FILE` and the board view of the editor show the boards where they stand, their bends closed, with what is
beside them.

- `mating_face(at:, rot:, tilt:)` in a component or its `package` module says where a connector meets its other half: `at` is
  the middle of the face, z points to the other half, x from contact 1 to the last one. `mated(plug:, socket:)` puts the
  connector whose contacts are on the nets `plug` into the one on the nets `socket`; `Mate` states it. The two faces then
  share their middle and x and look at each other.
- A `place` of a board or of a connector comes first. What a mate joins to something that stands stands too, and so on over
  any number of mates. Boards that nothing relates are shown beside each other.
- Two halves that a `place` or another mate keeps more than 0.1 mm or 0.5° apart are [`mech.misfit`]. A mated connector
  without a mating face is [`mech.no_face`], a mate that more than one connector or none can be meant by [`mech.unclear_mate`].
- A cable is drawn as one curve of its length between its plugs. It is a picture: what lies in its way is not looked at. One
  that is shorter than the way between two ends that stand is [`mech.short_cable`].
- What is on one board, and the board, against what is on another one, and all of it against an enclosure and the plugs
  beside the boards, is [`mech.collision`] as above, with or without a `target`. The finding names both, `the board` where it
  is the board itself, and the view colours them. The two halves of a mate are made to be in each other. The bends of a
  board are closed for this.
- A `place` whose numbers are not known is [`mech.unplaced`].
### 14.5 Documents

`drawing(name, sketch)` and `section(heading, body)` of `std::doc` are the material of generated documents. The data set of a
document has the curves of each drawing as an SVG to scale, and each section in every language that has a table, both in the
order they are stated, those of a module before those of its submodules. The package `@zap/doc` shows them with
`stated-drawing(p, name)` and `sections(p)`.

## 15. Text

- `Text` is what a person reads: a key, a source text, inline translations and arguments. A plain string is a text in the
  source language (`[i18n] source` in `zap.toml`, `en` without it).
- `title` takes a `Text` on modules, ports, nets, fields, outs and meanings. A title never names anything.
- `text("Enable", zh: "使能")` has inline translations. `tr("pin.enable", ..)` takes a key; named arguments that are a `Lang` are
  translations, the others fill placeholders.
- `translations Zh: zh for project { "Enable" = "使能"; pin.enable = "使能" }` is a table: entries by source text or by key, in which any word may stand, also a keyword. The
  subject is `std`, `project` or a package name. Anything else in it is [`kind.body`]; a key twice is
  [`i18n.duplicate_key`]; a placeholder the source text does not have, or one that a `tr` call does not give, is
  [`i18n.placeholder`]. A string with an expression has no entry in a table: it takes inline translations or a key.
- For a language the text is: the inline translation, else the entry of the tables (those that stand in the project, in
  packages, in std) by key, then by source text. A reader gives languages in order of preference and gets the first that
  has the text, else the source text, else any translation. A key without any text is [`i18n.unknown_key`] and shows the
  key.
- A project or package that has a table `for project` in a language wants all its texts and keys in that language and in
  the source language; one that is missing is [`i18n.untranslated`]. Std promises this for `en` and `zh`.
- *Vocabulary.* What has no `title` is looked up by area, declaration and name, then without the declaration:
  `port.Led.anode`, `port.anode`, in the tables for the project, package or std it is declared in. The areas are `type` (modules, structs, enums, interfaces, connection kinds, dimensions),
  `port` (ports, nets, members of interfaces), `field` (parameters, outs, fields), `variant`, `meaning` (`meaning.I2C.sda`),
  `unit` and `kind`. A name that ends in a number is also looked up without it, with the number as `{n}`:
  `port.gpio = "GPIO {n}"`. The headline of a diagnostic has its code as key. Without an entry the technical name is shown.
- Names of nets and parts in fabrication files are paths, never titles.

## 16. Paths and reference formats

### 16.1 Paths

A path is names joined by `.` with keys in `[..]`: `ch[3].led`, `tap[Mid].p`, `named["in"].p`, `t[(0, 1)].p`. In *path order*
names compare by bytes, integers by value, tuples element by element, variants by declaration, strings by bytes; a prefix
comes first. Paths are relative to the root, which has the empty path.

### 16.2 Netlist

One line per net with a pin, `name: pin, pin`; pins in path order, lines in path order of the names. A pin marked `nc` is a
net of its own. A line ends with a line feed.

### 16.3 Placements

One line per instance with a stated position, in path order: `path: (x, y) rot a`, then ` mirror x` or ` mirror y`,
` bottom` and ` locked` where they hold. Lengths in millimetres, angles in degrees, no trailing zeros. A pose is given as
stated, in the frame of the containing
instance.

### 16.4 Facts

One line per fact of a facet, sorted by the path of the instance and then by identity: `path#identity: Type { field: value,
.. }` with the fields in declaration order, defaults included and `None` left out; values in the plain form with coherent
units and exact numbers. Stage names: `circuit`, `schematic`, `layout`, `body`, `doc`.

### 16.5 Boards, wiring and cables

Lists of a design with conductors (9.8), each in path order, a line ending with a line feed:

- `boards`: for each instance of a kind with `designator_scope: print` a line `[path]` and its netlist (16.2) as if it were
  the root; what is connected outside of it has no influence.
- `systems`: one line per system net of two or more nets, `name, name, ..`.
- `wiring`: one line per conductor of the kind `wire` or `core`, `path#identity: ends - ends, section, length, color`. An end
  names the pins and root ports on its net, joined by ` + `, `nc` where there is none; pins of other wires only where there
  is nothing else. Sections are in `mm2`, lengths in `mm`; what is not stated is left out.
- `cables`: one line per instance with cores, `path: Module n x section, length, ends - ends, k of n cores used`. An end names
  the outermost instances that do not hold the cable, looking through mated connectors.

### 16.6 Operating point

`operating` lists the results of 9.9 in SI units, `nominal unit (least .. greatest)`, without the range where it is one
number: a line per electrical net in path order; `instance kind net -> net` with the current of each element; `heat of
instance`; the two conditions of each regulator; what was left out and why. `enclosed` marks a range whose ends need not be
reached, `not counting` the pins without a model that would change the result.
### 16.7 Contexts

`contexts` lists every context in the order of 10.1, each with its target, the numbers of boards, the language, the release
it is compared with, its stages with the fitted components each one handles, the module of its root, and the components
that are not fitted; then every campaign with its contexts.
## 17. Diagnostics

A diagnostic has a code, a severity (error, warning, info, hint), a message, a primary span, labels for the other places
involved, an instance path where it belongs to one, and optional fixes. Codes are stable names; renaming one is a breaking
change of the language.

*One mistake gives one finding.* A `let` whose call has an error creates no instance; a collection whose keys have an error
has no elements; a guard whose condition has an error applies nothing; a statement with an error connects and emits
nothing, and the points it names count as matched; a value with an error takes no part in further checks. Findings of one
code at one span are reported once, with the first instance path in path order. A parse error suppresses the other findings
of its statement.

In the table "by" says when a code can appear: *check* in any `zap check`, *build* only where a lock, a release, a supply
snapshot, a simulator or a WebAssembly module takes part.

| Code | Severity | By | Primary span |
| --- | --- | --- | --- |
| `syntax.invalid_character` | error | check | the character |
| `syntax.unterminated_string` | error | check | the string |
| `syntax.expected_ident` | error | check | the token where a name is required |
| `syntax.expected_expression` | error | check | the token where an expression is required |
| `syntax.expected_type` | error | check | the token where a type is required |
| `syntax.expected_statement` | error | check | the token that starts no statement |
| `syntax.unexpected_token` | error | check | the token that does not fit; for a missing one, the end of the token before |
| `syntax.unclosed_delimiter` | error | check | the opening bracket |
| `syntax.too_deep` | error | check | the token at level 257 |
| `stmt.no_effect` | error | check | the expression |
| `stmt.code_only` | error | check | the `for` or `if` |
| `style.non_ascii` | warning | check | the token (only where the project asks for ASCII) |
| `name.unresolved` | error | check | the name |
| `name.duplicate` | error | check | each later declaration |
| `name.ambiguous` | error | check | the use |
| `name.import_cycle` | error | check | the `use` that closes the cycle, in the file read first |
| `project.manifest` | warning | check | the entry of `zap.toml` with a value that is not understood |
| `project.unknown_key` | error | check | the key or table that `zap.toml` does not have |
| `project.nested` | warning | check | the start of `zap.toml` |
| `project.dependency` | error | check | the entry in `zap.toml` |
| `project.dependency_cycle` | error | check | the entry in `zap.toml` that closes the cycle |
| `project.unknown_context` | error | check | `default_context` in `zap.toml`; no span for a name on the command line |
| `deps.unlocked` | error | check | the entry in `zap.toml` |
| `deps.missing` | error | check | the entry in `zap.toml` |
| `deps.checksum` | error | check | the entry in `zap.toml` |
| `deps.conflict` | error | check | the entry in `zap.toml` read second |
| `deps.changed` | warning | check | the entry in `zap.toml` |
| `deps.lock` | error | check | the start of `zap.toml` |
| `deps.std` | info | check | the start of `zap.toml` |
| `type.mismatch` | error | check | the expression |
| `type.unknown_member` | error | check | the member name |
| `type.unknown_field` | error | check | the field name |
| `type.missing_field` | error | check | the struct value, pattern or context header |
| `type.not_exact` | error | check | the argument |
| `geom.invalid` | error | check | the argument; where it is none alone, the call |
| `geom.rounded` | hint | check | the argument |
| `type.broadcast_keys` | error | check | the statement |
| `units.unknown`, `units.ambiguous`, `units.no_rate` | error | check | the literal |
| `units.mismatch` | error | check | the operator, or the expression of the wrong dimension |
| `range.invalid` | error | check | the range |
| `range.no_nominal` | error | check | the member name |
| `collection.duplicate_key` | error | check | the key list, or the later item |
| `collection.index_out_of_range`, `collection.unknown_key` | error | check | the key |
| `match.non_exhaustive` | error | check | the `match` |
| `match.unreachable` | warning | check | the arm |
| `kind.unknown` | error | check | the kind |
| `kind.property` | error | check | the property |
| `kind.facet` | error | check | the statement, or the facet name |
| `kind.body` | error | check | the statement |
| `kind.subject` | error | check | the subject, or the header without one |
| `kind.component_children` | error | check | the `let` |
| `kind.signature` | error | check | the argument |
| `elab.cycle` | error | check | the first declaration of the cycle in the source |
| `elab.anonymous_instance` | error | check | the call |
| `elab.positional_arg`, `elab.unknown_arg` | error | check | the argument |
| `elab.missing_arg` | error | check | the call |
| `param.preset` | error | check | the argument |
| `purity.outer_read` | error | check | the name read |
| `ambient.unbound` | error | check | the call |
| `phase.too_late` | error | check | the expression of the later phase |
| `phase.unsettled` | error | check | the `let` |
| `connect.kind_mismatch` | error | check | the statement or entry |
| `connect.no_way` | error | check | the part in the chain |
| `connect.chain_end` | error | check | the first or last operand of the chain |
| `connect.unmatched` | error | check | the `let` |
| `connect.nc_connected` | error | check | the `nc` |
| `connect.port_unused` | error | check | the `port` |
| `connect.rest_hides` | warning | check | the `_: nc` |
| `net.merged` | warning | check | the first declaration of the later group |
| `field.empty` | error | check | 8.2 |
| `field.prefer_outside` | warning | check | the wish |
| `settle.unconverged` | info | check | the first relation of the cycle |
| `assert.failed` | error | check | the `assert`; for one of std 8.5 |
| `assert.undecided` | warning | check | the `assert`; for one of std 8.5 |
| `guard.undecided` | warning | check | the `when` |
| `meaning.unknown` | error | check | the meaning or member |
| `meaning.exclusive` | error | check | the later statement; across conductors the `let` of the one that joins them |
| `meaning.pairing` | warning | check | the `let` of the second pin's part |
| `assign.unsatisfiable` | error | check | the `let` |
| `assign.not_offered` | error | check | the `pin` call |
| `erc.range`, `erc.abs_max` | error | check | the `let` of the part with the requirement |
| `erc.overload` | error | check | the `let` of the first source |
| `erc.unavailable` | error | check | the `let` of the part |
| `erc.driver_conflict` | error | check | the `let` of the second driver |
| `erc.no_driver` | warning | check | the `let` of the first input |
| `erc.multiple_sources` | warning | check | the `let` of the second source |
| `erc.purpose` | error | check | the `purpose` call |
| `erc.obligation` | warning | check | the declaration of the net's name |
| `erc.obligation_implicit` | warning | check | the `let` of the part that looks right |
| `erc.no_return` | warning | check | the `let` of the part |
| `erc.ground_island` | warning | check | the declaration of the island's name |
| `erc.domain_crossing` | warning | check | the declaration of the net's name |
| `fact.duplicate` | error | check | the later statement |
| `fact.conflict` | error | check | the inner fact (8.8) |
| `facet.file` | error | check | the statement |
| `facet.no_module` | error | check | the first statement of the file |
| `patch.no_target` | error | check | the selector |
| `override.ports` | error | check | the new module |
| `override.duplicate` | error | check | the later `override` |
| `override.out` | error | check | the entry |
| `override.disconnect` | warning | check | the statement |
| `library.pins` | warning | check | the component of the earlier layer |
| `substitute.fit` | error | check | the component that has the `for` |
| `default.ambiguous` | error | check | the later `default` |
| `sealed.patch` | error | check | the patch |
| `transform.unmatched` | error | check | the `transform` |
| `transform.overlap` | warning | check | the later `transform` |
| `moved.invalid` | error | check | the `moved` |
| `moved.stale` | hint | check | the `moved` |
| `eval.recursion` | error | check | the first function of the cycle in the source |
| `eval.budget` | error | check | the loop or call |
| `gen.duplicate_path` | error | check | the later statement |
| `extern.kernel` | error | check | the declaration |
| `wasm.missing` | error | check | the instance or call |
| `wasm.import`, `wasm.error` | error | build | the instance or call |
| `import.missing` | error | check | the path, or the name of the layer or block |
| `import.unreadable` | error | check | the path |
| `import.incomplete` | warning | check | the call |
| `wasm.untrusted`, `wasm.host` | error | build | the instance or call |
| `wasm.personal` | warning | build | the project |
| `stage.unassigned`, `stage.double` | error | check | the `let` of the part |
| `stage.target` | error | check | the `target` of the context, without one its `stages` |
| `release.maturity` | error | check | the `maturity` |
| `release.unstated` | info | check | the `release` of the context |
| `release.unverified` | error | build | the `let` of the first part of the component |
| `datasheet.unconfirmed` | warning; error in a release | build | the `let` of the first part of the component |
| `limits.unknown` | warning; error in a release | build | the `let` of the first part of the component |
| `market.obsolete` | warning; error in a release | build | the `let` of the first part with the number |
| `market.nrnd` | warning | build | the `let` of the first part with the number |
| `market.unknown` | info | build | the header of the root |
| `stage.service` | error | check | the `stages` |
| `quote.no_quantity` | error | check | the `quantity` |
| `designator.duplicate` | error | check | the later `designate`, or the `let` of the later part |
| `designator.unlocked` | error | build | the `let` of the part |
| `supply.missing` | error | build | the layer in `supply` |
| `parts.series` | error | build | the file in `series/` |
| `change.class` | error | build | the `let` of the instance |
| `change.no_release` | error | build | the `base` |
| `pin.stale`, `pin.missing`, `pin.diverged` | warning | build | the subject's `let`, for the root its header |
| `lock.violated` | error | build | the `let` of the instance |
| `lock.stale` | warning | build | the `let` of the instance |
| `fab.unverified` | info | build | the header of the root |
| `fab.not_assembled` | error | build | the `let` of the part; without any choice the header of the root |
| `fab.no_target` | error | build | the header of the root |
| `fab.no_part` | error, info | build | the instance |
| `fab.no_stage` | info | build | the header of the root |
| `fab.rotation` | info | build | the `let` of the first part |
| `fab.no_design` | error | build | none |
| `assembly.unverified` | info | build | the header of the root |
| `lock.unrated` | warning | build | the `let` of the instance |
| `waive.unused`, `waive.expired` | warning | check | the `waive` |
| `test.invalid` | error | build | the statement of the test, or the `test` |
| `test.no_simulator` | error | build | the `test` |
| `test.no_model` | error | build | the `assert` |
| `model.pins` | error | build | the `simulates` |
| `layer.role`, `layer.region` | error | check | the layer |
| `fab.stackup`, `fab.stiffener` | error | check | the `stackup_region` |
| `stack.lamination`, `stack.layer_map` | error | check | the `stackup_region` |
| `stack.flex_core` | warning | check | the `stackup_region` |
| `bend.region`, `bend.radius`, `bend.cycle` | error | check | the `bend` |
| `bend.keepout` | error | check | the `bend`; for a pad the `let` of its part, for a via its `track` |
| `bend.unknown` | error | check | the `fold_state` |
| `via.kind`, `via.span`, `via.drill`, `via.ring`, `via.aspect`, `via.in_pad`, `via.backdrill`, `via.stacking`, `via.spacing` | error | check | the `track` or `route` |
| `layout.no_board` | error | check | the statement |
| `panel.unsolved` | error | build | the header of the panel |
| `layout.region_overlap` | error | check | the later region |
| `layout.keepout` | error | check | the statement of the object in the area; for a part its `let` |
| `layout.track_path`, `layout.track_net` | error | check | the `track` |
| `layout.tune` | error | check | the `tune` |
| `layout.generated` | error | check | the `teardrops`, `via_fence` or `stitching` |
| `layout.mirror` | error | check | the argument `mirror` |
| `layout.layer` | error | check | the `marking`, `line`, `copper` or `zone` |
| `layout.area` | error | check | the statement with the area |
| `layout.dimension` | error | check | the dimension |
| `layout.mirror_pad` | warning | check | the `track` or `copper` |
| `node.missing` | error | check | the item name |
| `layout.relation` | error | check | the relation |
| `layout.room` | error | check | the `room` |
| `solve.conflict` | error | check | the last relation of the smallest conflicting set |
| `solve.unsupported`, `solve.no_convergence` | error | check | the relation; without one the sketch |
| `solve.invalid_result` | error | check | the sketch |
| `route.unrouted` | warning | check | the `track` or `route` |
| `route.tune` | warning | check | the `tune` |
| `route.generated` | warning | check | the `via_fence` or `stitching` |
| `board.zone_empty` | warning | check | the `zone` |
| `board.pin_mark_cut` | warning | build | the `let` of the part |
| `mech.misfit` | error | build | the `mated` |
| `mech.short_cable` | error | build | the cable |
| `mech.unclear_mate` | warning | build | the `mated` |
| `mech.no_face` | info | check | the `mated` |
| `mech.unplaced` | error | check | the `place` |
| `fab.device` | error | build | the header of the device |
| `fixture.unreached` | info | build | the header of the fixture |
| `mech.collision` | error | check | the `let` of the part, of two parts as in 12.6; between the enclosure and the board that of the enclosure |
| `drc.clearance`, `drc.short`, `drc.track_width`, `drc.drill`, `drc.annular_ring`, `drc.via`, `drc.hole_to_hole`, `drc.outside`, `drc.edge_clearance`, `drc.courtyard_overlap`, `drc.below_target` | error | check | 12.6 |
| `drc.mask_sliver`, `drc.copper_gap`, `drc.silk_gap`, `drc.silk_width`, `drc.silk_over_pad`, `drc.unrouted`, `drc.dangling`, `drc.island` | warning | check | 12.6 |
| `drc.hole_clearance` | error, warning, info | check | 12.6 |
| `assembly.pitch`, `assembly.chip`, `assembly.sides` | error | check | the `let` of the part, of several the first |
| `assembly.board`, `assembly.fiducials` | error | check | the header of the board |
| `assembly.spacing` | warning | check | the `let` of the larger part |
| `assembly.edge`, `assembly.stencil`, `assembly.tombstone`, `assembly.thermal`, `assembly.via_in_pad` | warning | check | the `let` of the part |
| `assembly.break_line` | warning | check | the `let` of the part, or the statement of the copper |
| `si.no_path` | error | check | the `xsignal` |
| `si.length`, `si.delay`, `si.vias`, `si.skew` | error | check | the statement; for a required `length` the net |
| `si.impedance`, `si.return_gap`, `si.return_via`, `si.parallel` | warning | check | the `route`, relation or limit that asks; for a plane the copper |
| `pdn.vias`, `pdn.cover`, `pdn.neck` | warning | check | the statement |
| `spacing.clearance`, `spacing.creepage` | error | check | as in 12.6, with the `insulation` |
| `spacing.function`, `spacing.solid` | warning | check | as in 12.6, with the `mains` or `insulation` |
| `spacing.unstated` | error | check | the `mains` or `insulation`; the root for what the context lacks |
| `spacing.assumed`, `spacing.voltage` | warning | check | the net; the root for a missing altitude |
| `spacing.unknown` | info | check | the net |
| `spacing.unjudged` | info | build | the net |
| `spacing.source` | info | build | the root |
| `pdn.drop` | warning | check | the `max_drop`, or the pin with the required voltage |
| `pdn.current` | warning | check | the copper that gets warmest, else the net |
| `pdn.unstated` | info | check | the net |
| `package.pad` | error | check | the `pad` call, the entry of `pads`, or the parameter |
| `package.pad_unnamed` | warning | check | the parameter `pads` |
| `package.statement` | error | check | the statement in the `package` module |
| `footprint.unknown_package` | error | check | the `let` of the part |
| `footprint.unspecified` | error | build | the `let` of the part |
| `symbol.pin` | error | check | the parameter `symbol` |
| `sch.invalid`, `sch.wire_net` | error | check | the statement |
| `sch.label_ambiguous` | warning | check | the `expand`, or the canvas |
| `i18n.duplicate_key` | error | check | the later entry |
| `i18n.placeholder` | error | check | the entry, or the call |
| `i18n.unknown_key` | warning | check | the call |
| `i18n.untranslated` | info | check | the text or the entry |

## 18. Corpus format

- `corpus/*.zap` hold cases. A line `// --- case: name` starts one; its text is the file `case.zap` of a project of its
  own. A line `// --- file: path` starts a further file of the case (`case.pcb.zap`, `lib/helper.zap`). `std::*` is
  `std/*.zap`. The context is `Default` of the case if there is one, else the unnamed one of 10.1. A case without a module
  that can be the root is only checked, not built.
- `//~ severity code` at the end of a line expects one diagnostic whose primary span starts on that line, `//~^` on the line
  above, each `^` one line more; `@col` and `"text"` narrow it to a column and a part of the message. Diagnostics and
  expectations match one to one, so a case without expectations is free of findings. Codes marked *build* do not occur.
- `projects/*.zap` hold cases of 4.1 with several projects. The files of a case lie in one Git repository; the project is
  the one in `board/`, built from its root file. In a `zap.toml` an expectation stands in a comment: `# //~ error code`.
- `<file>.<case>.<stage>.ref` holds the expected output of a stage of section 16: `netlist`, `placements`, `boards`, `systems`, `wiring`, `cables`, `operating` or a facet name.
  A stage without a file is not compared.

`tools/check_spec.py` proves that the documents fit together: it parses the corpus and std with the grammar of section
3, and checks that every kernel form, every std fact and every code has a place in this text and a case in the corpus.

## 19. Index of the std facts

`std` is the vocabulary of 0.4. The packages of `docs/21-pro.typ` added to it, each with its own section here and cases,
without a change of sections 2 to 8:


| Facet | Module | Calls and sections |
| --- | --- | --- |
| `circuit` | `std::electrical` | `require`, `provide`, `unavailable` (9.3); `pin`, `swappable` (9.5) |
| `circuit` | `std::conductor` | `conducts` (9.8) |
| `circuit` | `std::model` | `resists`, `holds`, `draws`, `regulates`, `blocks`, `stores`, `induces`, `rectifies`, `contacts` (9.9), `simulates` (11.3) |
| `any` | `std::si` | `xsignal`, `passes`, `match_length`, `match_delay`, `max_length`, `max_delay`, `max_parallel`, `return_path`, `supply_vias`, `plane_cover`, `plane_neck`, `max_drop` (12.8) |
| `any` | `std::insulation` | `mains`, `insulation` (12.10) |
| `layout` | `std::layout` | `place` (12.1); `board_outline`, `bend`, `room`, `keepout`, `keepin`, `style`, `dimension`, `angle_dimension`, `radius_dimension`, `diameter_dimension`, `ordinate_dimension` (12.5); `stackup_region`, `fold_state` (12.2); `zone`, `track`, `tune`, `route`, `copper`, `teardrops`, `via_fence`, `stitching` (12.4); `pad`, `marking`, `line`, `footprint` (14.2) |
| `any` | `std::design` | `purpose`, `needs` (9.4); `waive`, `note`, `todo` (11.2); `designate` (10.3); `allow` (10.6); `maturity`, `market`, `provenance`, `limits` (10.8) |
| `any` | `std::relations` | `dist`, `dist_x`, `dist_y`, `near`, `apart`, `clearance`, `parallel`, `perpendicular`, `collinear`, `tangent`, `angle`, `horizontal`, `vertical`, `dir`, `coincident`, `on`, `inside`, `outside`, `midpoint`, `concentric`, `fixed`, `same_side`, `align`, `symmetric`, `distribute`, `order`, `equal`, `ratio`, `compact`, `loop`, `bundle`, `profile`, `follow`, `same_length`, `path_length`, `skew`, `straight`, `bend_radius`, `max_vias`, `no_cross` (12.3) |
| `body` | `std::mech` | `body`, `place` (14.4) |
| `any` | `std::mech` | `mating_face`, `mated` (14.4) |
| `schematic` | `std::schematic` | `place`, `label`, `wire`, `expand`, `style` (14.1) |
| `schematic` | `std::symbol` | `stroke`, `pin_anchor` (14.3) |
| `doc` | `std::doc` | `drawing`, `section` (14.5) |
| `any` | `std::check` | `finding` (11.1) |
| `any` | `std::test` | `plan` (11.3) |

## 20. Differences from 0.3

Language 0.4 has no compatibility with 0.3: no editions, no deprecated forms, no migration command. Removed, with what
stands in their place:

| 0.3 | 0.4 |
| --- | --- |
| `component` for every block, `param` | `module` and `component`; header parameters |
| `a ~ b`, `x ~ nc` | port blocks, net bodies, `connect a, b`; `x: nc`, `_: nc` |
| `connect.unconnected` | [`connect.unmatched`], an error |
| `place .. at ..`, `zone ..`, `track ..`, `route ..`, `outline ..`, `label ..`, `wire ..` | calls of std facts in the facet file |
| `constrain`, `affinity`, `place .. near ..` | relations (12.3) |
| `spec p { require .. provide .. }`, `spec X`, `tag`, `class`, `rule` | `require(..)`, `provide(..)`, meanings, queries |
| `role`, `requires name` | exclusive meanings, `needs(self, M)` |
| `for P(x)` after a `let` | `purpose(part, P(x))` |
| `provide I2C`, `mcu.require(I2C)`, `pin a = b` | `can [..]`, `assign(mcu, I2C)`, `pin(a, b)` |
| `set`, `show`, `variant`, `populated` | `default`, `transform`, `context`, `fitted` |
| `implicit` ports, `with rail { .. }` | `ambient` parameters, `with rail: r` |
| `field` in a component | `out` |
| `within` | `in` |
| `\|x\| e`, `x => e` | `(x) => e` |
| `assert .. allow undecided because ..` | `waive("assert.undecided", ..)` or a lint level |
| `Range::Exact(..)` and the other forms of 0.2 | `Range { .. }` |
| `emit f(..)`, `Fragment[circuit]` | a call statement, `Fragment` |
| pages (`sheet`), `label .. as nc` | one canvas per module; `nc` belongs to the circuit |
| floats with outward rounding | exact rationals (5.4) |

Not in language 0.4, by decision: run-time modes and scenarios (a test sweeps, 11.3), named instances of meanings and
conditional `can` sets, multiple inheritance of contexts, visibility (`pub`; everything is public until 1.0), traits and
macros, compound unit suffixes (`10V / 1us` says the same without a second grammar for units).

## 21. Editing together

A *session* is a project that several participants change at once: people, agents, commands, the file system. This
section says what becomes of their changes. It does not change what a source means.

### 21.1 Transactions and statements

A change is a *transaction*: it has one author, is made against the state its author saw, and is committed as a whole or
not at all. Any number of people commit; what an agent changes is a *proposal*, which changes nothing until a person
accepts it.

Between two states a statement is the same one when it has the same *key*: a declaration its path (16.1), a fact its
identity (16.4), any other statement its content within its module. A statement renamed in between is still the same one,
also when it changed besides. What a statement consists of are its *properties*: an argument, a field, a clause, its name.

A transaction made against an older state is compared with what others committed since, property by property:

- Changes of different statements, and of different properties of one statement, are both kept.
- Where both changed one property differently, or one removed a statement the other changed, the transaction committed first
  stands. The later one becomes a proposal of its author, as a whole.

A file that does not parse has no statements. There lines take the place of properties.

### 21.2 Undo

Each participant undoes and redoes its own transactions, last first. A proposal belongs to the undo history of the person who
accepted it. Nobody's undo skips, reorders or removes a transaction of somebody else.

An undo is a new transaction: the opposite of the one it takes back, made against the state right after that one. So 21.1 says what
happens when others changed the same statement later:

| Since then somebody else | The undo |
|---|---|
| changed another statement, or another property of this one | is committed; the other change stays |
| renamed the statement | is committed on the statement under its new name |
| changed the same property to another value | becomes a proposal; the text stays as the other one left it |
| changed a statement the undo would remove | becomes a proposal; the statement stays, with their change |
| removed the statement | becomes a proposal; the statement stays removed |
| changed the property and took that back, or made it what the undo wants | is committed, or has nothing left to do |

A transaction over several statements is undone as a whole: one property in the way makes all of its undo a proposal, which names
the properties in conflict with both values. The step has left the history then, so the next undo takes back the
transaction before it. Whoever accepts the proposal has seen what it replaces; accepting is a transaction of theirs, which they can undo.

An undo can leave a design with errors: a part goes, and a connection somebody else drew to it stays. That is
reported as in any source; nothing of theirs is removed to avoid it. Redo follows the same rules. A change of the commit
the files are based on (a checkout, a pull) ends all histories.
