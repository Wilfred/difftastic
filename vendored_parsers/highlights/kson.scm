(comment) @comment

[
  (double_quoted_string)
  (single_quoted_string)
  (unquoted_string)
] @string

(escape_sequence) @string.escape

(number) @number

[
  (true)
  (false)
  (null)
] @constant.builtin

(embed_tag) @tag
