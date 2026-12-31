; Colours from the grammar alone. Where several patterns match, the later one counts (Neovim, tree-sitter-highlight).

(identifier) @variable

; Used names: a capital starts the name of a type, a module or a variant by convention.
((identifier) @type
  (#match? @type "^\\p{Lu}"))

; Declarations
(module kind: (identifier) @keyword.type)
(module name: (identifier) @module.definition)
(module language: (identifier) @constant)
(kind_decl name: (identifier) @type.definition)
(kind_property name: (identifier) @property)
(struct name: (identifier) @type.definition)
(struct (fact_marker) name: (identifier) @attribute)
(fact_marker (identifier) @property)
(enum name: (identifier) @type.definition)
(type_alias name: (identifier) @type.definition)
(interface name: (identifier) @type.definition)
(connection name: (identifier) @type.definition)
(connection medium: (identifier) @type)
(dim name: (identifier) @type.definition)
(unit name: (identifier) @constant)
(unit_clause (identifier) @constant)
(prefixes name: (identifier) @constant)
(variant name: (identifier) @constructor)
(fn name: (identifier) @function)
(generics (identifier) @type)
(param name: (identifier) @variable.parameter)
(lambda_param name: (identifier) @variable.parameter)
(field_def name: (identifier) @property)
(member_def name: (identifier) @property)
(port name: (identifier) @variable.member)
(net name: (identifier) @variable.member)
(out name: (identifier) @property)
(facets_clause (identifier) @property)
(through_clause (identifier) @property)
(entry name: (identifier) @property)
(text_key (identifier) @property)
(text_key (string) @property)

; Meanings
(meaning name: (identifier) @attribute)
(meaning_member name: (identifier) @attribute)
(meaning_ref (identifier) @attribute)
(pair (identifier) @attribute)

; Imports
(use path: (identifier) @module)
((use path: (identifier) @type)
  (#match? @type "^\\p{Lu}"))
(use_list (identifier) @variable)
((use_list (identifier) @type)
  (#match? @type "^\\p{Lu}"))

; Types
(path_type (identifier) @type)
(module_type (signature_part name: (identifier) @property))
(signature_item name: (identifier) @property)

; Expressions
(call_expr callee: (name_expr (identifier) @function.call .))
((call_expr callee: (name_expr (identifier) @constructor .))
  (#match? @constructor "^\\p{Lu}"))
(member_expr member: (identifier) @property)
(call_expr callee: (member_expr member: (identifier) @function.method.call))
(arg name: (identifier) @variable.parameter)
(record_entry key: (identifier) @property)
(record_entry . (identifier) @property .)
(fact_expr (identifier) @attribute)
(pat_field name: (identifier) @property)
(call_pat . (identifier) @constructor)
(record_pat . (identifier) @constructor)

; Literals
(number) @number
(quantity) @number
(date) @string.special
(string) @string
(string_expr) @string
(string_content) @string
(escape_sequence) @string.escape
(interpolation ["{" "}"] @punctuation.special)
["true" "false"] @boolean
"nc" @constant.builtin
(wildcard_expr) @operator
(rest_pat) @operator

; Keywords
[
  "assert" "because" "can" "connect" "connection" "default" "disconnect" "dim" "enum" "exclusive" "extends" "extern"
  "fact" "field" "across" "through" "from" "gen" "interface" "is" "kind" "let" "meaning" "module" "moved" "net" "of"
  "offset" "out" "override" "pairs" "port" "prefer" "prefixes" "sketch" "struct" "title" "transform" "type" "unit"
  "where" "with"
] @keyword

["ambient" "key" "resolved" "sealed"] @keyword.modifier
["if" "then" "else" "match" "when"] @keyword.conditional
"for" @keyword.repeat
"fn" @keyword.function
"use" @keyword.import
["and" "in" "not" "or"] @keyword.operator

; Punctuation
[
  "=" "==" "!=" "<=" ">=" "+" "-" "*" "/" "^" "&" "±" "+-" "|" ".." "=>" "->" "<->" "#" "@"
] @operator
(binary_expr operator: ["<" ">"] @operator)
(type_args ["<" ">"] @punctuation.bracket)
(generics ["<" ">"] @punctuation.bracket)
["(" ")" "[" "]"] @punctuation.bracket
(block ["{" "}"] @punctuation.bracket)
(record ["{" "}"] @punctuation.bracket)
["," ";" ":" "::" "."] @punctuation.delimiter

(comment) @comment
(doc_comment) @comment.documentation
