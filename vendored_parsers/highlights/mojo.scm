[
  "fn"
  "def"
  "struct"
  "trait"
  "comptime"
  "alias"
  "var"
  "raises"
  "return"
  "if"
  "elif"
  "else"
  "for"
  "while"
  "match"
  "case"
  "import"
  "from"
  "as"
  "with"
  "try"
  "except"
  "finally"
  "raise"
  "assert"
  "del"
  "global"
  "nonlocal"
  "lambda"
  "async"
  "await"
  "mut"
  "borrowed"
  "inout"
  "owned"
  "capturing"
  "imm"
  "deinit"
] @keyword

[
  "and"
  "or"
  "not"
  "in"
  "is"
] @keyword.operator

[
  (true)
  (false)
  (none)
] @constant.builtin

[
  (string)
  (concatenated_string)
  (t_string)
] @string

[
  (integer)
  (float)
] @number

(comment) @comment

[
  "("
  ")"
  "["
  "]"
  "{"
  "}"
] @punctuation.bracket
