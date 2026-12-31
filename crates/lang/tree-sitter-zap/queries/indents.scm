; Captures of nvim-treesitter: what a bracket opens is indented until the line of the closing one.

[
  (block)
  (table)
  (record)
  (field_list)
  (variant_list)
  (member_list)
  (meaning_body)
  (use_list)
  (arm_list)
  (record_pat)
  (map_type)
  (param_list)
  (arg_list)
  (lambda_params)
  (list_expr)
  (index_list)
  (tuple_expr)
  (paren_expr)
  (list_type)
  (tuple_type)
  (module_type)
  (can_clause)
  (exclusive)
] @indent.begin

["}" ")" "]"] @indent.branch @indent.end

; The branches of a conditional expression on lines of their own, and a chain of members.
(if_expr) @indent.begin
(member_expr) @indent.begin

[
  (string)
  (string_expr)
  (comment)
  (doc_comment)
] @indent.auto

(ERROR) @indent.auto
