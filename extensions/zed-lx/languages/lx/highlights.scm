; Keywords
[
  "fn" "let" "mut" "struct" "enum" "trait" "impl" "pub" "copy" "const"
  "defer" "errdefer" "return" "break" "continue" "while" "loop" "for" "in"
  "if" "else" "match" "as" "mod" "use"
  "or" "catch"
] @keyword

; 保留字（SPEC §2.3）：编译器认识、但 Tree-sitter 语法里没有对应 token，
; 所以只能按标识符内容匹配。写成字面量会让整份查询加载失败
; （`Invalid node type "dyn"`，Zed 会丢掉全部高亮）。
((identifier) @keyword.reserved
  (#match? @keyword.reserved "^(dyn|move|ref|where|async|await|unsafe)$"))

[
  "true" "false"
] @constant.builtin

(self) @variable.special
(self_parameter) @variable.special

(primitive_type) @type.builtin

; Declarations
(function_item name: (identifier) @function)
(struct_item name: (identifier) @type)
(enum_item name: (identifier) @type)
(trait_item name: (identifier) @type)
(type_parameter name: (identifier) @type.parameter)
(enum_variant name: (identifier) @type)
(field_declaration name: (identifier) @property)
(const_item name: (identifier) @constant)
(global_let name: (identifier) @variable)

(named_type (path (identifier) @type))

; Variables and parameters
(parameter name: (identifier) @variable.parameter)
(closure_parameter name: (identifier) @variable.parameter)
(let_statement pattern: (pattern (identifier) @variable))
(for_statement pattern: (pattern (identifier) @variable))

; Calls and members
(call_expression function: (identifier) @function.call)
(call_expression function: (path (identifier) @function.call))
(method_call_expression method: (identifier) @function.method)
(field_expression field: (identifier) @property)
; 元组取元素：`t.0` / `t.1`
(field_expression field: (number_literal) @property)
(path (identifier) @variable)

; Literals
(string_literal) @string
(template_string) @string
(dedent_string) @string
(char_literal) @character
(number_literal) @number

(line_comment) @comment
(block_comment) @comment

; Operators
[
  "+" "-" "*" "/" "%" "==" "!=" "<" "<=" ">" ">="
  "&&" "||" "|" "^" "&" "<<" ">>"
  "=" "+=" "-=" "*=" "/="
  "?" "!" "&mut" ".." "..="
] @operator

; Punctuation
[
  "{" "}" "[" "]" "(" ")"
] @punctuation.bracket

[
  "," ";" ":" "::" "." "=>"
] @punctuation.delimiter
