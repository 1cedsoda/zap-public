// --- case: ok
// Spellings, spaced suffixes, keywords as labels, interpolation and a brace in a string.
use std::units::*
use std::electrical::*
use std::passive::Resistor
use std::design::*

let r_unicode = 4.7 kΩ ± 1 %
let r_ascii = 4.7kOhm +- 1%
let n = 1_000
let label = "{n} parts, {{literal}} braces"

module Main() {
  port a: Net
  port b: Net
  let r = Resistor(value: r_ascii) { a: a, b: b }
  todo(r, "order {n}", due: 2027-01-15)
  assert r_unicode in r_ascii
  assert label == "1000 parts, {{literal}} braces"
}

// --- case: old_connect
// `~` is no token.
use std::electrical::Net

module Main() {
  net a
  net b
  a ~ b //~ error syntax.invalid_character
}

// --- case: unterminated
let s = "open //~ error syntax.unterminated_string

// --- case: keyword_as_name
use std::electrical::Net

module Main() {
  net match //~ error syntax.expected_ident
}

// --- case: end_of_statement
// A binary operator at the end of a line continues the expression, one at the start of a line does not.
use std::units::*

let a = 1V +
  2V
let b = 1V
  + 2V //~ error syntax.expected_expression

// --- case: no_effect
// A comparison as a statement states nothing: a relation is written with `=` or `in`.
use std::units::*
use std::electrical::Net

module Main() {
  net v
  v.voltage <= 5V //~ error stmt.no_effect
}

// --- case: expected_type
use std::electrical::Net
module Main() {
  net a: = //~ error syntax.expected_type
}

// --- case: expected_statement
use std::electrical::Net
module Main() {
  net a
  => //~ error syntax.expected_statement
}

// --- case: unclosed
let list = [1, 2 //~ error syntax.unclosed_delimiter

// --- case: too_deep
// Brackets nest at most 256 levels.
let deep = [[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[1]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]] //~ error syntax.too_deep
