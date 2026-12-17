; Keywords
[
  "fn" "let" "mut" "struct" "enum" "trait" "impl" "pub" "copy" "const"
  "defer" "errdefer" "return" "break" "continue" "while" "loop" "for" "in"
  "if" "else" "match" "as" "mod" "use" "is"
  "or" "catch"
] @keyword

[
  "true" "false"
] @constant.builtin

(self) @variable.special
(self_parameter) @variable.special

(primitive_type) @type.builtin

; 通用标识符兜底：先按变量着色，后面的具体规则（保留字、声明、类型、变体、
; 调用、字段等）会按查询顺序覆盖它——Tree-sitter 高亮以靠后的捕获为准。
; 这些通用规则必须放在具体的 @type / @function / @keyword 之前，
; 否则 `(path (identifier) @variable)` 会把它们全部盖回变量色
; （`let x: Json` 的 Json 跟变量同色就是被它覆盖造成的）。
(path (identifier) @variable)
(pattern (identifier) @variable)

; 保留字（SPEC §2.3）：编译器认识、但 Tree-sitter 语法里没有对应 token，
; 所以只能按标识符内容匹配。写成字面量会让整份查询加载失败
; （`Invalid node type "dyn"`，Zed 会丢掉全部高亮）。
((identifier) @keyword.reserved
  (#match? @keyword.reserved "^(dyn|move|ref|where|async|await|unsafe)$"))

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

; 模式里的枚举变体 / 结构体名：大写开头的裸标识符是变体短写（`x is Number`），
; 长写 `Number(…)` 与 `Shape { … }` 的路径段也按类型着色，和变量区分开
((pattern (identifier) @type)
  (#match? @type "^[A-Z]"))
(path_pattern (path (identifier) @type))
(struct_pattern path: (path (identifier) @type))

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

; 类型名出现在值位置时同样按类型着色：结构体字面量 `Point { .. }`、
; 大写开头的变体构造 `Number(5)`（与函数调用区分；约定函数名小写）
(struct_literal name: (path (identifier) @type))
((call_expression function: (identifier) @type)
  (#match? @type "^[A-Z]"))

; Literals
(string_literal) @string
(template_string) @string
(dedent_string) @string
(char_literal) @character
(number_literal) @number

; JSON 字面量：对象键按属性着色（覆盖上面的字符串色），null 常量单列
(json_field name: (string_literal) @property)
((identifier) @constant.builtin
  (#match? @constant.builtin "^null$"))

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

; XML DSL 模板（xml`...`）：按 XML 语义分别着色——标签名、属性名、属性值、
; 实体与注释各用一类颜色，和普通变量/字符串区分开（文本内容不捕获，保持默认色）
(xml_open_tag (xml_tag_name) @tag)
(xml_close_tag (xml_tag_name) @tag)
(xml_attribute (xml_attribute_name) @attribute)
(xml_attribute (xml_attribute_value) @string)
(xml_comment) @comment
(xml_entity) @string.special
; 插值 `${…}` 内部按 lx 表达式解析：变量/数字/运算符走现有规则，
; 只把插值定界符标成特殊色（不要整体捕获 xml_interp，否则会盖掉内部变量色）
(xml_interp "${" @string.special)
(xml_interp "}" @string.special)
(xml_open_tag "<" @punctuation.bracket)
(xml_open_tag "/" @punctuation.bracket)
(xml_open_tag ">" @punctuation.bracket)
(xml_close_tag "</" @punctuation.bracket)
(xml_close_tag ">" @punctuation.bracket)
(xml_attribute "=" @punctuation.delimiter)
