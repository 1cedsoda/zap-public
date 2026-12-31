/**
 * @file Zap, language 0.4 (spec/spec.md, sections 2 and 3)
 *
 * The rules follow `zap_syntax::parser::grammar`, and the named nodes carry the names of its
 * `SyntaxKind`s in snake case, so that `tests/corpus.rs` can compare both trees node by node.
 *
 * What the language decides by looking ahead (line ends, which `{` opens a record, unit suffixes, labels and
 * contextual words) is decided in `src/scanner.c`.
 */

/// <reference types="tree-sitter-cli/dsl" />
// @ts-check

// Spec section 3.1; one level of the table is 10.
const PREC = {
  reason: 10,
  where: 20,
  or: 30,
  and: 40,
  not: 50,
  compare: 60,
  union: 70,
  range: 80,
  bound: 85,
  plus_minus: 90,
  add: 100,
  multiply: 110,
  negate: 120,
  power: 130,
  of: 135,
  postfix: 140,
};

const KEYWORDS = [
  'use', 'let', 'port', 'net', 'connect', 'assert', 'when', 'match', 'with', 'default', 'override', 'transform',
  'moved', 'gen', 'if', 'then', 'else', 'for', 'in', 'where', 'and', 'or', 'not', 'true', 'false', 'nc', 'because',
  'prefer', 'is', 'can', 'fn', 'struct', 'enum', 'interface', 'connection', 'meaning', 'type',
];

/** One or more `rule`s with `separator` between them. */
const sep1 = (separator, rule) => seq(rule, repeat(seq(separator, rule)));

/** The elements of `(..)`, `[..]` and `<..>`. */
const commas = rule => optional(seq(sep1(',', rule), optional(',')));

/** The elements of `{..}`: a line end separates too. */
const lines = ($, rule) => optional(seq(sep1($._separator, rule), optional($._separator)));

const path = $ => sep1('::', $.identifier);

/** The clauses of a module header behind its name. */
const header = $ => [
  optional($.param_list),
  optional($.extends_clause),
  optional($.for_clause),
  optional($.facets_clause),
  optional($.through_clause),
  optional($.title_clause),
  optional($.is_clause),
  optional($.from_clause),
];

export default grammar({
  name: 'zap',

  word: $ => $.identifier,

  extras: $ => [/\p{White_Space}/, $.comment, $.doc_comment],

  // The order is that of `enum TokenType` in src/scanner.c.
  externals: $ => [
    $._newline,
    $._block_open,
    $._brace_open,
    $._record_open,
    $.number,
    $.quantity,
    $.date,
    $._tolerance_sign,
    $._label,
    $._shorthand,
    $._out,
    $._kind,
    $._extern,
    $._dim,
    $._unit,
    $._prefixes,
    $._sketch,
    $._title,
    $._sealed,
    $._ambient,
    $._resolved,
    $._key,
    $._exclusive,
    $._pairs,
    $._fact,
    $._of,
    $._from,
    $._extends,
    $._field,
    $._across,
    $._through,
    $._offset,
    $._disconnect,
    $._module,
    $._text_key,
    $._error_sentinel,
  ],

  reserved: {
    global: _ => KEYWORDS,
    word: _ => [],
  },

  conflicts: $ => [
    // `(a, b)` is a tuple until `=>` follows it.
    [$.lambda_param, $.name_expr],
    // In the body of a meaning a comma ends `pairs a <-> b` or continues it.
    [$.pairs],
    // A string in a table is a key when `=` follows it.
    [$.text_key, $.literal],
  ],

  supertypes: $ => [$._statement, $._expression, $._type, $._pattern],

  rules: {
    source_file: $ => optional($._statements),

    comment: _ => token(seq('//', /[^\n]*/)),
    doc_comment: _ => token(prec(1, seq('///', optional(/[^\/\n][^\n]*/)))),

    identifier: _ => /[\p{Alphabetic}_°][\p{Alphabetic}\p{N}_°]*/,

    // ---- lists and blocks -----------------------------------------------------------------------------------

    _statements: $ =>
      choice(
        seq(repeat1(choice(seq($._statement, $._end), ';')), optional($._statement)),
        $._statement,
      ),
    _end: $ => choice($._newline, ';'),
    _separator: $ => choice($._newline, ',', ';'),
    block: $ => seq(alias($._block_open, '{'), optional($._statements), '}'),

    // ---- statements -------------------------------------------------------------------------------------------

    _statement: $ => choice($._body_statement, $.entry),
    // `a: B` is an entry, except in the body of a meaning.
    _body_statement: $ =>
      choice(
        $.use,
        $.module,
        $.extern,
        $.kind_decl,
        $.struct,
        $.enum,
        $.type_alias,
        $.interface,
        $.connection,
        $.meaning,
        $.exclusive,
        $.pairs,
        $.dim,
        $.unit,
        $.prefixes,
        $.fn,
        $.port,
        $.port_all,
        $.net,
        $.let,
        $.connect,
        $.assert,
        $.out,
        $.when,
        $.with,
        $.default,
        $.override,
        $.disconnect,
        $.transform,
        $.moved,
        $.gen,
        $.if,
        $.for,
        $.relation,
        $.expr_stmt,
      ),

    use: $ =>
      seq(
        'use',
        choice(
          sep1('::', field('path', $.identifier)),
          seq(
            choice(seq('.', '/'), repeat1(seq('..', '/'))),
            sep1('/', field('path', $.identifier)),
            repeat(seq('::', field('path', $.identifier))),
          ),
        ),
        optional(seq('::', choice('*', $.use_list))),
      ),
    use_list: $ => seq($._open, lines($, $.identifier), '}'),

    module: $ =>
      seq(
        field('kind', $.identifier),
        field('name', $.identifier),
        choice(
          seq(...header($), optional(choice($._initializer, field('body', $.block)))),
          seq(
            ':',
            field('language', $.identifier),
            ...header($),
            optional(choice($._initializer, field('body', $.table))),
          ),
        ),
      ),
    extends_clause: $ => seq(alias($._extends, 'extends'), $._postfix),
    for_clause: $ => seq('for', $._postfix),
    facets_clause: $ => seq('->', '[', commas($.identifier), ']'),
    through_clause: $ => seq(alias($._through, 'through'), $.identifier, '->', $.identifier),
    from_clause: $ => seq(alias($._from, 'from'), $._postfix),
    _initializer: $ => seq('=', field('value', $._expression)),

    // The checker rejects statements here; the parser takes them.
    table: $ => seq($._open, lines($, choice($.text_entry, $._statement)), '}'),
    text_entry: $ =>
      prec.dynamic(1, seq(field('key', $.text_key), '=', field('value', $._expression))),
    text_key: $ =>
      choice(
        $.string,
        seq(alias($._text_key, $.identifier), repeat(seq('.', reserved('word', $.identifier)))),
      ),

    extern: $ =>
      seq(
        alias($._extern, 'extern'),
        choice($.module, seq($.fn, alias($._extern_from, $.from_clause))),
      ),
    _extern_from: $ => seq(alias($._from, 'from'), $._expression),

    kind_decl: $ =>
      prec.right(
        seq(alias($._kind, 'kind'), field('name', $.identifier), ':', sep1(',', $.kind_property)),
      ),
    kind_property: $ => seq(field('name', $._any_label), ':', field('value', $._expression)),

    struct: $ =>
      seq(
        optional($.fact_marker),
        'struct',
        field('name', $.identifier),
        optional($.generics),
        field('body', $.field_list),
      ),
    fact_marker: $ => seq(alias($._fact, 'fact'), '(', $.identifier, ')'),
    field_list: $ => seq($._open, lines($, $.field_def), '}'),
    field_def: $ => $._typed_label,
    _typed_label: $ =>
      seq(field('name', $._any_label), ':', field('type', $._type), optional($._initializer)),
    generics: $ => seq('<', commas($.identifier), '>'),

    enum: $ => seq('enum', field('name', $.identifier), optional($.generics), field('body', $.variant_list)),
    variant_list: $ => seq($._open, lines($, $.variant), '}'),
    variant: $ =>
      seq(
        field('name', $.identifier),
        optional(choice(alias($.variant_params, $.param_list), $.field_list)),
      ),
    variant_params: $ => seq('(', commas(choice($.param, alias($.positional_param, $.param))), ')'),
    positional_param: $ => field('type', $._type),

    type_alias: $ =>
      seq('type', field('name', $.identifier), optional($.generics), '=', field('type', $._type)),

    interface: $ =>
      seq('interface', field('name', $.identifier), optional($.param_list), field('body', $.member_list)),
    connection: $ =>
      seq(
        'connection',
        field('name', $.identifier),
        optional(seq(':', field('medium', $.identifier))),
        field('body', $.member_list),
      ),
    member_list: $ =>
      seq($._open, lines($, choice($.net, $.member_def, $.relation, $.expr_stmt)), '}'),
    member_def: $ =>
      seq(
        optional(
          choice(alias($._field, 'field'), alias($._across, 'across'), alias($._through, 'through')),
        ),
        field('name', $.identifier),
        ':',
        field('type', $._type),
        repeat($._attachment),
        optional($._initializer),
      ),

    meaning: $ =>
      seq(
        'meaning',
        field('name', $.identifier),
        optional($.param_list),
        optional(seq(':', $.meanings)),
        optional($.title_clause),
        optional($._initializer),
        optional(field('body', $.meaning_body)),
      ),
    meaning_body: $ => seq($._open, lines($, choice($.meaning_member, $._body_statement)), '}'),
    meaning_member: $ =>
      seq(field('name', $.identifier), ':', $.meanings, optional(field('body', $.meaning_body))),
    // `+` belongs to the meanings, not to an addition around them.
    meanings: $ => prec.left(PREC.postfix, sep1('+', $.meaning_ref)),
    meaning_ref: $ =>
      prec.right(
        PREC.postfix,
        seq(path($), optional(alias($._glued_args, $.arg_list)), repeat(seq('.', $.identifier))),
      ),
    exclusive: $ => seq(alias($._exclusive, 'exclusive'), '[', commas($.meaning_ref), ']'),
    pairs: $ => seq(alias($._pairs, 'pairs'), sep1(',', $.pair)),
    pair: $ => seq($.identifier, '<->', $.identifier),

    dim: $ => seq(alias($._dim, 'dim'), field('name', $.identifier), optional($._initializer)),
    unit: $ =>
      seq(
        alias($._unit, 'unit'),
        field('name', choice($.identifier, alias('%', $.identifier))),
        optional(seq(':', field('type', $._type))),
        $._initializer,
        repeat($.unit_clause),
      ),
    unit_clause: $ =>
      choice(
        seq(alias($._offset, 'offset'), $._expression),
        seq(alias($._prefixes, 'prefixes'), $.identifier),
      ),
    prefixes: $ => seq(alias($._prefixes, 'prefixes'), field('name', $.identifier), $._initializer),

    fn: $ =>
      seq(
        'fn',
        field('name', $.identifier),
        optional($.generics),
        $.param_list,
        optional($.ret_type),
        optional(field('body', $.block)),
      ),
    ret_type: $ => seq('->', $._type),
    param_list: $ => seq('(', commas($.param), ')'),
    param: $ =>
      seq(
        repeat(
          choice(alias($._ambient, 'ambient'), alias($._resolved, 'resolved'), alias($._key, 'key')),
        ),
        optional('..'),
        $._typed_label,
      ),

    _attachment: $ => choice($.is_clause, $.can_clause, $.title_clause),
    is_clause: $ => seq('is', $.meanings),
    can_clause: $ => seq('can', '[', commas($.meaning_ref), ']'),
    // `is` after a title starts the next clause.
    title_clause: $ => prec(PREC.compare + 1, seq(alias($._title, 'title'), $._expression)),

    port: $ =>
      seq(
        'port',
        field('name', $.identifier),
        ':',
        field('type', $._type),
        repeat($._attachment),
        optional(seq('=', 'nc')),
        optional($.record),
      ),
    port_all: $ => seq('port', '..', $._expression),
    net: $ =>
      seq(
        'net',
        field('name', $.identifier),
        optional(seq(':', field('type', $._type))),
        repeat($._attachment),
        optional($.record),
      ),
    let: $ =>
      seq(
        optional(alias($._sealed, 'sealed')),
        'let',
        field('pattern', $._pattern),
        optional(seq(':', field('type', $._type))),
        $._initializer,
      ),
    connect: $ =>
      prec.right(
        seq('connect', $._expression, choice(repeat1(seq(',', $._expression)), repeat1(seq('->', $._expression)))),
      ),
    assert: $ => seq('assert', $._expression),
    out: $ =>
      seq(
        alias($._out, 'out'),
        field('name', $.identifier),
        ':',
        field('type', $._type),
        optional($.title_clause),
        optional($._initializer),
      ),
    when: $ => seq('when', field('condition', $._expression), field('body', $.block)),
    with: $ =>
      seq(
        'with',
        field('name', $.identifier),
        ':',
        field('value', $._expression),
        optional(field('body', $.block)),
      ),
    default: $ => seq('default', $._postfix, optional(seq('where', $._expression))),
    override: $ => seq('override', field('target', $._expression), choice($._initializer, $.record)),
    disconnect: $ =>
      seq('override', alias($._disconnect, 'disconnect'), alias($._spaced_args, $.arg_list)),
    transform: $ => seq('transform', field('target', $._expression), ':', field('function', $._expression)),
    moved: $ => seq('moved', field('old', $._postfix), '->', field('new', $._postfix)),
    gen: $ => seq('gen', field('body', $.block)),
    if: $ =>
      seq(
        'if',
        field('condition', $._expression),
        field('then', $.block),
        optional(seq('else', field('else', choice($.if, $.block)))),
      ),
    for: $ => seq('for', sep1(',', $.binding), field('body', $.block)),
    // The filter belongs to the binding, not to a query it goes over.
    binding: $ =>
      prec(
        PREC.where + 1,
        seq(
          field('pattern', $._pattern),
          'in',
          field('over', $._expression),
          optional(seq('where', field('filter', $._expression))),
        ),
      ),
    entry: $ => seq(field('name', $.identifier), ':', field('value', $._expression)),
    relation: $ => seq(field('left', $._expression), '=', field('right', $._expression)),
    expr_stmt: $ => $._expression,

    // ---- types ------------------------------------------------------------------------------------------------

    _type: $ => choice($.path_type, $.list_type, $.map_type, $.tuple_type, $.fn_type, $.module_type),
    path_type: $ =>
      seq(path($), optional($.type_args), optional(alias($._glued_args, $.arg_list))),
    type_args: $ => seq(token.immediate('<'), commas($._type), '>'),
    list_type: $ => seq('[', $._type, optional(seq(';', $._expression)), ']'),
    map_type: $ => seq($._open, field('key', $._map_key), ':', field('value', $._type), '}'),
    // A list or a call is an expression here.
    _map_key: $ =>
      choice(
        alias($.key_type, $.path_type),
        $.map_type,
        $.tuple_type,
        $.fn_type,
        $.list_expr,
        alias($.key_call, $.call_expr),
      ),
    key_call: $ => seq(field('callee', $.name_expr), alias($._glued_args, $.arg_list)),
    key_type: $ => seq(path($), optional($.type_args)),
    tuple_type: $ => seq('(', commas($._type), ')'),
    fn_type: $ => seq($.tuple_type, '->', $._type),
    module_type: $ => seq(alias($._module, 'module'), '(', commas($.signature_part), ')'),
    signature_part: $ =>
      seq(
        field('name', $.identifier),
        ':',
        choice(seq('[', commas($.signature_item), ']'), $.identifier),
      ),
    signature_item: $ => seq(field('name', $.identifier), optional(seq(':', $._type))),

    // ---- patterns ---------------------------------------------------------------------------------------------

    _pattern: $ => choice($._pattern_atom, $.or_pat),
    or_pat: $ => seq($._pattern_atom, repeat1(seq('|', $._pattern_atom))),
    _pattern_atom: $ =>
      choice($.rest_pat, $.literal_pat, $.tuple_pat, $.name_pat, $.call_pat, $.record_pat),
    rest_pat: _ => '..',
    literal_pat: $ =>
      choice(seq(optional('-'), choice($.number, $.quantity)), $.date, $.string, 'true', 'false'),
    tuple_pat: $ => seq('(', commas($._pattern), ')'),
    name_pat: $ => seq(path($), optional(alias($.pattern_index, $.index_list))),
    pattern_index: $ => seq(token.immediate('['), commas($._expression), ']'),
    call_pat: $ => seq(path($), token.immediate('('), commas($.pat_field), ')'),
    record_pat: $ =>
      seq(path($), $._open, lines($, choice($.rest_pat, alias($.record_pat_field, $.pat_field))), '}'),
    pat_field: $ => seq(optional(seq(field('name', $.identifier), ':')), $._pattern),
    record_pat_field: $ => seq(field('name', $.identifier), optional(seq(':', $._pattern))),

    // ---- expressions ------------------------------------------------------------------------------------------

    _expression: $ =>
      choice(
        $._postfix,
        $.lambda,
        $.if_expr,
        $.match_expr,
        $.prefix_expr,
        $.binary_expr,
        $.tolerance_expr,
        $.prefer_expr,
        $.because_expr,
        $.where_expr,
        $.is_expr,
      ),

    _postfix: $ =>
      choice(
        $.literal,
        $.string_expr,
        $.name_expr,
        $.paren_expr,
        $.tuple_expr,
        $.list_expr,
        $.record,
        $.sketch_expr,
        $.fact_expr,
        $.call_expr,
        $.index_expr,
        $.member_expr,
        $.with_expr,
        $.record_expr,
        $.of_expr,
      ),

    literal: $ => choice($.number, $.quantity, $.date, $.string, 'true', 'false', 'nc'),
    string: $ => seq('"', optional($._text), token.immediate('"')),
    string_expr: $ =>
      seq('"', optional($._text), repeat1(seq($.interpolation, optional($._text))), token.immediate('"')),
    _text: $ => repeat1(choice($.string_content, $.escape_sequence)),
    // White space and `//` in a string are text, so this wins over the extras.
    string_content: _ => token.immediate(prec(2, /([^"\\{}\n]|\}\})+|\}/)),
    escape_sequence: _ => token.immediate(prec(2, choice(/\\u\{[0-9a-fA-F]*\}/, /\\[^\n]/, '{{'))),
    interpolation: $ => seq(token.immediate(prec(2, '{')), $._expression, '}'),

    name_expr: $ => path($),
    paren_expr: $ => seq('(', $._expression, optional(','), ')'),
    tuple_expr: $ =>
      seq('(', optional(seq($._expression, repeat1(seq(',', $._expression)), optional(','))), ')'),
    list_expr: $ => seq('[', commas($._expression), ']'),

    record: $ => $._record_body,
    _record_body: $ => seq($._open, lines($, $.record_entry), '}'),
    continued_record: $ => seq(alias($._record_open, '{'), lines($, $.record_entry), '}'),
    record_entry: $ =>
      choice(
        seq('..', $._expression),
        seq(field('key', alias($._label, $.identifier)), ':', field('value', $._expression)),
        alias($._shorthand, $.identifier),
        seq(
          field('key', $._expression),
          optional(seq(choice(':', '='), field('value', $._expression))),
        ),
      ),
    record_expr: $ =>
      prec(
        PREC.postfix,
        seq(field('base', choice($.name_expr, $.call_expr)), alias($.continued_record, $.record)),
      ),
    with_expr: $ => prec(PREC.postfix, seq(field('base', $._postfix), 'with', $.record)),
    sketch_expr: $ => seq(alias($._sketch, 'sketch'), $.block),

    call_expr: $ =>
      prec(PREC.postfix, seq(field('callee', $._postfix), alias($._glued_args, $.arg_list))),
    _glued_args: $ => seq(token.immediate('('), commas($.arg), ')'),
    _spaced_args: $ => seq('(', commas($.arg), ')'),
    arg: $ =>
      seq(
        optional(seq(field('name', alias($._label, $.identifier)), ':')),
        field('value', choice($._expression, $.wildcard_expr)),
      ),
    index_expr: $ => prec(PREC.postfix, seq(field('base', $._postfix), $.index_list)),
    index_list: $ => seq(token.immediate('['), commas(choice($._expression, $.wildcard_expr)), ']'),
    wildcard_expr: _ => '*',
    member_expr: $ =>
      prec(
        PREC.postfix,
        seq(field('base', $._postfix), '.', field('member', reserved('word', $.identifier))),
      ),
    of_expr: $ =>
      prec(PREC.of, seq(field('query', $.name_expr), alias($._of, 'of'), field('of', $._postfix))),

    // `c#layout::place@t(b: u)`.
    fact_expr: $ =>
      prec.right(
        PREC.postfix,
        seq(
          optional(field('base', $._postfix)),
          '#',
          path($),
          optional(
            seq(
              '@',
              field('site', choice(alias($.text_site, $.literal), $.list_expr, $._site)),
              optional(alias($._glued_args, $.arg_list)),
            ),
          ),
        ),
      ),
    text_site: $ => $.string,
    _site: $ =>
      choice(
        alias($.site_name, $.name_expr),
        alias($.site_member, $.member_expr),
        alias($.site_index, $.index_expr),
      ),
    site_name: $ => $.identifier,
    site_member: $ => prec(PREC.postfix + 1, seq($._site, token.immediate('.'), $.identifier)),
    site_index: $ => prec(PREC.postfix + 1, seq($._site, alias($.pattern_index, $.index_list))),

    prefix_expr: $ =>
      choice(
        prec(PREC.not, seq('not', $._expression)),
        prec(PREC.bound, seq(choice('>=', '<='), $._expression)),
        prec(PREC.negate, seq('-', $._expression)),
      ),
    binary_expr: $ => {
      const left = (level, ...operators) =>
        prec.left(
          level,
          seq(
            field('left', $._expression),
            field('operator', operators.length > 1 ? choice(...operators) : operators[0]),
            field('right', $._expression),
          ),
        );
      return choice(
        left(PREC.or, 'or'),
        left(PREC.and, 'and'),
        left(PREC.compare, '==', '!=', '<', '<=', '>', '>=', 'in'),
        left(PREC.union, '|'),
        left(PREC.range, '..'),
        left(PREC.plus_minus, '±', '+-'),
        left(PREC.add, '+', '-'),
        left(PREC.multiply, '*', '/', '&'),
        // The right side may be negated: `2 ^ -1`.
        prec.right(
          PREC.power,
          seq(field('left', $._expression), field('operator', '^'), field('right', $._expression)),
        ),
      );
    },
    tolerance_expr: $ =>
      prec.left(
        PREC.add,
        seq(
          field('nominal', $._expression),
          alias($._tolerance_sign, 'sign'),
          $.quantity,
          alias($._tolerance_sign, 'sign'),
          $.quantity,
        ),
      ),
    prefer_expr: $ => prec.left(PREC.reason, seq($._expression, 'prefer', $._expression)),
    because_expr: $ => prec.left(PREC.reason, seq($._expression, 'because', $._expression)),
    where_expr: $ => prec.left(PREC.where, seq($._expression, 'where', $._expression)),
    is_expr: $ =>
      choice(
        prec.left(PREC.compare, seq($._expression, 'is', $.meanings)),
        prec(PREC.compare, seq('is', $.meanings)),
      ),

    if_expr: $ =>
      seq(
        'if',
        field('condition', $._expression),
        'then',
        field('then', $._expression),
        'else',
        field('else', $._expression),
      ),
    match_expr: $ => seq('match', field('value', $._expression), $.arm_list),
    arm_list: $ => seq($._open, lines($, $.arm), '}'),
    arm: $ => seq(field('pattern', $._pattern), $._arrow),
    lambda: $ => seq($.lambda_params, $._arrow),
    lambda_params: $ => seq('(', commas($.lambda_param), ')'),
    lambda_param: $ => seq(field('name', $.identifier), optional(seq(':', field('type', $._type)))),
    _arrow: $ => seq('=>', field('body', choice($.block, $._expression))),

    // ---- words ------------------------------------------------------------------------------------------------

    _open: $ => alias($._brace_open, '{'),
    // Any word directly before `:`, keywords included.
    _any_label: $ => alias($._label, $.identifier),
  },
});
