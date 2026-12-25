const PREC = {
  closure: 1,
  struct: 2,
  assign: 3,
  range: 4,
  or: 5,
  and: 6,
  compare: 7,
  bitor: 8,
  bitxor: 9,
  bitand: 10,
  shift: 11,
  add: 12,
  mul: 13,
  cast: 14,
  unary: 15,
  call: 16,
  index: 17,
};

function commaSep(rule) {
  return optional(seq(rule, repeat(seq(',', rule)), optional(',')));
}

function commaSep1(rule) {
  return seq(rule, repeat(seq(',', rule)), optional(','));
}

function commaSepNl($, rule) {
  return optional(seq(
    optional($._nl),
    rule,
    repeat(seq(',', optional($._nl), rule)),
    optional(','),
    optional($._nl),
  ));
}

module.exports = grammar({
  name: 'lx',

  extras: $ => [
    /[ \t\r]/,
    $.line_comment,
    $.block_comment,
  ],

  word: $ => $.identifier,

  conflicts: $ => [
    [$.return_statement],
    [$.break_statement],
    [$.closure_parameter, $.path],
    [$._pattern_atom, $.path],
    // `x is Path(…)` 里 `(` 是变体模式实参还是紧随其后的别的构造，交给 GLR 分叉
    [$.path_pattern],
    // `path { … }`：可能是结构体字面量（`Rect { w, h }`），也可能是表达式语句后的
    // 裸 JSON 对象字面量（`{ "k": v }`）；交给 GLR 按 `{` 后内容分叉。
    [$._expression, $.struct_literal],
    [$.named_type],
    // type 层 seq(choice, optional('?'))：`&`/tuple 后的 `?` 归属歧义（impl &(a, b)?）
    [$.type],
  ],

  rules: {
    // 顶层除项之外也接受裸语句：文档片段块（`n += 1`）、速查表、粘贴半截代码都不至于整片变 ERROR。
    source_file: $ => repeat(choice($._nl, $.attribute, $._item, $._statement)),

    _nl: $ => /\n+/,

    _item: $ => choice(
      $.function_item,
      $.struct_item,
      $.enum_item,
      $.trait_item,
      $.impl_item,
      $.const_item,
      $.global_let,
      $.mod_decl,
      $.use_decl,
      $.type_alias,
    ),

    // -----------------------------------------------------------------
    // 顶层项
    // -----------------------------------------------------------------

    function_item: $ => seq(
      optional($._visibility),
      optional(choice('async', 'blocking', 'extern')),
      'fn',
      field('name', $.identifier),
      optional($.type_parameters),
      field('parameters', $.parameters),
      optional(seq(':', field('return_type', $.type))),
      // extern fn 声明是 `;` 结尾（无块）：`extern fn c_abs(x: i32): i32;`
      field('body', choice($.block, ';')),
      optional(';'),
    ),

    parameters: $ => seq(
      '(',
      commaSepNl($, choice($.self_parameter, $.parameter)),
      optional(','),
      // 变参：`fn apply_var(n: i32, ...)`——`...` 单独或跟在参数后
      optional('...'),
      ')',
    ),

    parameter: $ => seq(
      optional('mut'),
      field('name', $.identifier),
      optional(choice('~', '?')),
      ':',
      field('type', $.type),
      optional(seq('=', field('default', $._expression))),
    ),

    self_parameter: $ => seq(
      optional('&'),
      optional('mut'),
      'self',
    ),

    type_parameters: $ => seq(
      '<',
      commaSep1($.type_parameter),
      '>',
    ),

    type_parameter: $ => seq(
      field('name', $.identifier),
      optional(seq(':', $.trait_bound)),
    ),

    trait_bound: $ => seq(
      $.path,
      repeat(seq('+', $.path)),
    ),

    struct_item: $ => seq(
      optional($._visibility),
      optional('copy'),
      'struct',
      field('name', $.identifier),
      optional($.type_parameters),
      choice($.field_declaration_list, $.tuple_field_declaration_list),
      optional(';'),
    ),

    field_declaration_list: $ => seq(
      '{',
      commaSepNl($, $.field_declaration),
      '}',
    ),

    field_declaration: $ => seq(
      optional('pub'),
      field('name', $.identifier),
      ':',
      field('type', $.type),
    ),

    tuple_field_declaration_list: $ => seq(
      '(',
      commaSep1($.type),
      ')',
    ),

    enum_item: $ => seq(
      optional($._visibility),
      optional('copy'),
      'enum',
      field('name', $.identifier),
      optional($.type_parameters),
      '{',
      commaSepNl($, $.enum_variant),
      '}',
      optional(';'),
    ),

    enum_variant: $ => seq(
      field('name', $.identifier),
      optional(choice($.tuple_field_declaration_list, $.field_declaration_list)),
    ),

    trait_item: $ => seq(
      optional($._visibility),
      'trait',
      field('name', $.identifier),
      '{',
      repeat(choice($._nl, $.function_signature, $.function_item, $.trait_assoc_type)),
      '}',
    ),

    // trait 体内关联类型：`type Item: Copy` / `type Item = i32`
    trait_assoc_type: $ => seq(
      'type',
      field('name', $.identifier),
      optional(seq(':', $.trait_bound)),
      optional(seq('=', field('default', $.type))),
      optional(';'),
    ),

    function_signature: $ => seq(
      'fn',
      field('name', $.identifier),
      $.parameters,
      optional(seq(':', $.type)),
    ),

    impl_item: $ => seq(
      'impl',
      optional($.type_parameters),
      field('type', $.type),
      optional(seq('for', field('trait', $.type))),
      '{',
      repeat(choice($._nl, $.function_item, $.trait_assoc_type)),
      '}',
    ),

    const_item: $ => seq(
      optional($._visibility),
      'const',
      field('name', $.identifier),
      ':',
      $.type,
      '=',
      $._expression,
      optional(';'),
    ),

    // 顶层 `let` 优先按 global_let 解析（下面 source_file 也允许裸语句，两者前缀重叠）。
    global_let: $ => prec(1, seq(
      optional($._visibility),
      'let',
      optional('mut'),
      field('name', $.identifier),
      optional(seq(':', $.type)),
      '=',
      choice($._expression, $.block),
      optional(';'),
    )),

    // `type Name = T;` 类型别名 与 `extern type Name;` 不透明类型
    // （extern 形态可带泛型参数 `extern type Handle<T>;`，无 `=`）
    type_alias: $ => prec(1, seq(
      optional($._visibility),
      optional('extern'),
      'type',
      field('name', $.identifier),
      optional($.type_parameters),
      optional(seq('=', field('type', $.type))),
      optional(';'),
    )),

    // `mod foo;` / `mod foo { ... }`：与 crates/lx/src/parser.rs 的 mod_decl 一致
    mod_decl: $ => seq(
      optional($._visibility),
      'mod',
      field('name', $.identifier),
      choice(
        ';',
        seq('{', repeat(choice($._nl, $._item)), '}'),
      ),
    ),

    // `use crate::a::b;` / `use a::b as c`：与 parser.rs 的 use_decl 一致
    use_decl: $ => seq(
      optional($._visibility),
      'use',
      field('path', $.path),
      optional(seq('as', field('alias', $.identifier))),
      optional(';'),
    ),

    // -----------------------------------------------------------------
    // 块与语句
    // -----------------------------------------------------------------

    block: $ => seq('{', repeat(choice($._nl, $._statement)), '}'),

    // 作用域块语句（`{ let y = 1; ... }`）。必须换行打头：
    // 否则 `let p = P { a: 1 }` 会被拆成 `P` + 块，结构体字面量就没了。
    block_statement: $ => prec(1, seq($._nl, $.block)),

    _statement: $ => choice(
      $.block_statement,
      $.let_statement,
      $.defer_statement,
      $.errdefer_statement,
      $.return_statement,
      $.break_statement,
      $.continue_statement,
      $.while_statement,
      $.for_statement,
      $.assignment_statement,
      $.expression_statement,
    ),

    let_statement: $ => seq(
      'let',
      optional('mut'),
      field('pattern', $.pattern),
      optional(seq(':', $.type)),
      '=',
      field('value', choice($._expression, $.block)),
      optional(';'),
    ),

    defer_statement: $ => seq('defer', $._expression, optional(';')),

    errdefer_statement: $ => seq('errdefer', $._expression, optional(';')),

    return_statement: $ => seq('return', optional($._expression), optional(';')),

    break_statement: $ => seq('break', optional($._expression), optional(';')),

    continue_statement: $ => seq('continue', optional(';')),

    while_statement: $ => seq('while', field('condition', $._expression), field('body', $.block)),

    loop_statement: $ => seq('loop', field('body', $.block)),

    // `for i, v in xs` 双绑定：第一个模式是下标，第二个是元素；单绑定时省略前者。
    for_statement: $ => seq(
      'for',
      optional(seq(
        field('index_pattern', $.pattern),
        ',',
      )),
      field('pattern', $.pattern),
      'in',
      field('iterable', $._expression),
      field('body', $.block),
    ),

    assignment_statement: $ => seq(
      field('left', $._place),
      field('operator', choice('=', '+=', '-=', '*=', '/=')),
      field('right', $._expression),
      optional(';'),
    ),

    _place: $ => choice(
      $.identifier,
      $.field_expression,
      $.index_expression,
      $.deref_expression,
    ),

    deref_expression: $ => prec(PREC.unary, seq('*', $._place)),

    expression_statement: $ => seq($._expression, optional(';')),

    // -----------------------------------------------------------------
    // 模式
    // -----------------------------------------------------------------

    // `|` 并模式：`pat_atom ('|' pat_atom)*`，与 parser.rs 的 pat() 一致
    // `|` 并模式由 pattern 自己吃掉：`x is A | B` 是 `x is (A | B)`，
    // 不是 `(x is A) | B`（prec.right 让 `|` 留在 pattern 里）。
    pattern: $ => prec.right(seq($._pattern_atom, repeat(seq('|', $._pattern_atom)))),

    _pattern_atom: $ => choice(
      $.identifier,
      $.wildcard_pattern,
      $.literal,
      $.path_pattern,
      $.tuple_pattern,
      $.array_pattern,
      $.struct_pattern,
    ),

    wildcard_pattern: $ => '_',

    // 数组 / 切片 / Vec 模式：`[x, y, ..]`，`..` 只在末尾
    array_pattern: $ => seq(
      '[',
      optional(choice(
        '..',
        seq(commaSep1($.pattern), optional(seq(',', '..'))),
        // `[.., t]`：头部省略 + 尾部绑定
        seq('..', ',', commaSep1($.pattern)),
      )),
      ']',
    ),

    // 结构体 / 具名字段变体模式：`Point { x: 0, y, .. }`
    struct_pattern: $ => seq(
      field('path', $.path),
      '{',
      commaSepNl($, choice($.struct_pattern_field, '..', $.struct_update)),
      '}',
    ),

    struct_pattern_field: $ => seq(
      field('name', $.identifier),
      optional(seq(':', field('pattern', $.pattern))),
    ),

    // 剩余项：`Variant(a, ..)` / `(a, ..)` / `[a, ..rest]`（`..` 可带绑定名）
    rest_pattern: $ => seq('..', optional($.identifier)),

    path_pattern: $ => prec(PREC.call, seq(
      $.path,
      optional(seq('(', commaSep(choice($.pattern, $.rest_pattern)), ')')),
    )),

    tuple_pattern: $ => seq('(', commaSep(choice($.pattern, $.rest_pattern)), ')'),

    // -----------------------------------------------------------------
    // 表达式
    // -----------------------------------------------------------------

    _expression: $ => choice(
      $.binary_expression,
      $.is_expression,
      $.unary_expression,
      $.cast_expression,
      $.call_expression,
      $.block_call_expression,
      $.method_call_expression,
      $.try_expression,
      $.await_expression,
      $.spawn_expression,
      $.or_expression,
      $.catch_expression,
      $.field_expression,
      $.index_expression,
      $.range_expression,
      $.if_expression,
      $.loop_statement,
      $.match_expression,
      $.closure_expression,
      $.struct_literal,
      $.json_object,
      $.array_literal,
      $.tuple_expression,
      $.parenthesized_expression,
      $.path,
      $.self,
      $.unit_expression,
      $.literal,
    ),

    literal: $ => choice(
      $.number_literal,
      $.string_literal,
      $.char_literal,
      $.byte_char_literal,
      $.template_string,
      $.dedent_string,
      $.prefixed_template_string,
      $.xml_template,
      $.boolean_literal,
    ),

    boolean_literal: $ => choice('true', 'false'),

    // `()`：unit 值（`Result::Ok(())` 的空实参）
    unit_expression: $ => seq('(', ')'),

    parenthesized_expression: $ => seq('(', $._expression, ')'),

    // 元组表达式要求至少一个逗号（`(a, b)`），这样 `(a)` 只会是括号表达式，无需动态歧义。
    tuple_expression: $ => seq(
      '(',
      $._expression,
      ',',
      $._expression,
      repeat(seq(',', $._expression)),
      optional(','),
      ')',
    ),

    unary_expression: $ => prec(PREC.unary, seq(
      field('operator', choice('-', '!', '&', '&mut', '*')),
      field('operand', $._expression),
    )),

    binary_expression: $ => choice(
      ...[
        ['+', PREC.add], ['-', PREC.add],
        ['*', PREC.mul], ['/', PREC.mul], ['%', PREC.mul],
        ['==', PREC.compare], ['!=', PREC.compare],
        ['<', PREC.compare], ['<=', PREC.compare], ['>', PREC.compare], ['>=', PREC.compare],
        ['&&', PREC.and], ['||', PREC.or],
        ['|', PREC.bitor], ['^', PREC.bitxor], ['&', PREC.bitand],
        ['<<', PREC.shift], ['>>', PREC.shift],
      ].map(([op, p]) => prec.left(p, seq(
        field('left', $._expression),
        field('operator', op),
        field('right', $._expression),
      ))),
    ),

    cast_expression: $ => prec.left(PREC.cast, seq(
      field('value', $._expression),
      'as',
      field('type', $.type),
    )),

    // `expr is pat`：模式判定（`if x is Pat && guard { … }` 的条件）。
    // 优先级在 `&&` 与位运算之间，`a && b is P` 解析为 `a && (b is P)`。
    is_expression: $ => prec.left(PREC.compare, seq(
      field('value', $._expression),
      'is',
      field('pattern', $.pattern),
    )),

    range_expression: $ => prec.left(PREC.range, seq(
      optional(field('start', $._expression)),
      choice('..', '..='),
      optional(field('end', $._expression)),
    )),

    call_expression: $ => prec(PREC.call, seq(
      field('function', choice($.identifier, $.path)),
      field('arguments', $.arguments),
    )),

    // 无括号块实参：`spawn_thread { … }`、`task_group { … }`（并发原语，
    // 块直接当调用参数；与语句层的 `{ let … }` 块靠 conflict + prec 区分）
    // function 只收并发原语名（`spawn_thread`/`task_group`/`spawn_blocking` 等），
    // 不收任意 identifier——否则 `while xs { … }` 的 cond 会被抢成块调用
    block_call_expression: $ => prec(PREC.call + 1, seq(
      field('function', choice(
        'spawn', 'spawn_thread', 'spawn_blocking',
        'task_group', 'blocking',
      )),
      field('body', $.block),
    )),

    method_call_expression: $ => prec(PREC.index + 1, seq(
      field('receiver', $._expression),
      '.',
      field('method', $.identifier),
      field('arguments', $.arguments),
    )),

    try_expression: $ => prec.left(PREC.call, seq(
      field('value', $._expression),
      '?',
    )),

    // `expr.await`：async 链尾取任务结果（与 try 同样绑住前面整个表达式）
    await_expression: $ => prec.left(PREC.call, seq(
      field('value', $._expression),
      '.await',
    )),

    // `spawn expr` / `spawn_blocking expr`：无括号调用（任务体直接跟表达式）
    spawn_expression: $ => prec.left(PREC.call, seq(
      field('function', choice('spawn', 'spawn_blocking')),
      field('value', $._expression),
    )),

    // `expr or { … }`：值通道就地兜底（错误路径设计稿 §6）。后缀关键字
    // 绑住它前面整个表达式，所以取最低优先级（比区间 `..` 还松）。
    or_expression: $ => prec.left(PREC.struct + 1, seq(
      field('value', $._expression),
      'or',
      field('fallback', $.block),
    )),

    // `expr catch (e) { … }`：panic 边界（错误路径设计稿 §4）。绑定可省。
    // 注意：左侧只收 `_expression`，不收块形态 `{ … } catch { … }`。
    // 把 `$.block` 放进表达式位会把 `Rect { w, h }` 解析成「路径 + 块语句」
    // （struct_literal 是 `prec(-1)`，抢不过），语法树上整片变 ERROR。
    // 块形态由真正的 parser 支持，编辑器高亮这一形状暂有噪声（见设计稿 §4 已知限制）。
    catch_expression: $ => prec.left(PREC.struct + 1, seq(
      field('value', $._expression),
      'catch',
      optional(field('binding', $.catch_binding)),
      field('handler', $.block),
    )),

    catch_binding: $ => seq('(', field('name', $.identifier), ')'),

    field_expression: $ => prec(PREC.index, seq(
      field('object', $._expression),
      '.',
      // 元组取元素用 `t.0`、`t.1`：字段位置可以是数字
      field('field', choice($.identifier, $.number_literal)),
    )),

    index_expression: $ => prec(PREC.index, seq(
      field('object', $._expression),
      '[',
      field('index', $._expression),
      ']',
    )),

    arguments: $ => seq(
      '(',
      commaSepNl($, choice($.labelled_argument, $._expression)),
      ')',
    ),


    // 命名实参：`label = expr`；`label~` 是 `label = label` 的简写
    labelled_argument: $ => seq(
      field('label', $.identifier),
      choice(
        '~',
        seq('=', field('value', $._expression)),
      ),
    ),

    if_expression: $ => prec.right(seq(
      'if',
      field('condition', $._expression),
      field('then', $.block),
      optional(seq('else', field('else', choice($.if_expression, $.block)))),
    )),

    match_expression: $ => seq(
      'match',
      field('scrutinee', $._expression),
      '{',
      repeat(choice($._nl, $.match_arm)),
      '}',
    ),

    // 分支体里的块归 match_arm，不再当作"块表达式"（两者前缀相同，靠优先级定胜负）。
    match_arm: $ => prec(1, seq(
      field('pattern', $.pattern),
      optional(seq('if', field('guard', $._expression))),
      '=>',
      field('body', choice($._expression, $.block)),
      optional(','),
    )),

    closure_expression: $ => prec.right(PREC.closure, seq(
      '(',
      commaSep($.closure_parameter),
      ')',
      optional(seq(':', $.type)),
      '=>',
      field('body', choice($._expression, $.block)),
    )),

    closure_parameter: $ => seq(
      field('name', $.identifier),
      optional(seq(':', $.type)),
    ),

    struct_literal: $ => seq(
      field('name', $.path),
      '{',
      commaSepNl($, choice($.struct_field_initializer, $.struct_update)),
      '}',
    ),

    // JSON 对象字面量：`{ "key": value, ... }`（类型注解是 Json 时的裸对象，
    // 无类型前缀；与块语句的 `{ … }` 靠「首字段是字符串键」区分）
    json_object: $ => prec(1, seq(
      '{',
      commaSepNl($, $.json_field),
      '}',
    )),

    json_field: $ => seq(
      field('name', $.string_literal),
      ':',
      // 值可以是嵌套 JSON 对象（`"nested": { … }`）或任意表达式
      field('value', $._expression),
    ),

    // `Rect { w: 1 }` 与简写 `Rect { w, h }`（字段名同名变量）都合法。
    struct_field_initializer: $ => choice(
      seq(
        field('name', $.identifier),
        ':',
        field('value', $._expression),
      ),
      // JSON 对象字面量：字符串键 `"name": value`
      seq(
        field('name', $.string_literal),
        ':',
        field('value', $._expression),
      ),
      field('name', $.identifier),
    ),

    // `Type { field: v, ..base }`：函数式更新，其余字段从 base 搬移
    struct_update: $ => seq('..', $._expression),

    array_literal: $ => seq(
      '[',
      choice(
        seq(commaSepNl($, $._expression)),
        seq($._expression, ';', $._expression),
      ),
      ']',
    ),

    self: $ => 'self',

    // `@` 开头的模块路径（`@a::f()`、`@shape::poly::name()`、`@core::json::Json`）
    path: $ => seq(
      optional('@'),
      $.identifier,
      repeat(seq('::', $.identifier)),
    ),

    // -----------------------------------------------------------------
    // 类型
    // -----------------------------------------------------------------

    type: $ => seq(
      choice(
        $.primitive_type,
        $.named_type,
        $.reference_type,
        $.array_type,
        $.slice_type,
        $.function_type,
        $.unit_type,
        $.tuple_type,
        // 括号包裹的单类型：`(fn(): i32)?`、`(i32)`（非元组的圆括号类型）
        $.parenthesized_type,
      ),
      // `T?` 后缀统一在 type 层收（T 可以是任意类型形态）
      optional('?'),
    ),

    // 元组类型 `(i32, str)`；`()` 由 unit_type 负责。
    tuple_type: $ => prec(1, seq('(', $._type_list, ')')),


    _type_list: $ => seq($.type, seq(',', $.type), repeat(seq(',', $.type)), optional(',')),

    primitive_type: $ => choice(
      'i32', 'i64', 'usize', 'u32', 'u64',
      'f32', 'f64', 'bool', 'char', 'str',
      'i8', 'i16', 'u8', 'u16', 'isize',
    ),

    named_type: $ => seq(
      $.path,
      optional($.type_arguments),
    ),

    type_arguments: $ => seq('<', commaSep1($.type), '>'),

    reference_type: $ => seq(
      choice('&', '&mut'),
      $.type,
    ),

    array_type: $ => seq(
      '[',
      $.type,
      ';',
      $._expression,
      ']',
    ),

    slice_type: $ => seq('[', $.type, ']'),

    function_type: $ => seq(
      'fn',
      optional('mut'),
      '(',
      commaSep($.type),
      ')',
      optional(seq(':', $.type)),
    ),

    unit_type: $ => seq('(', ')'),

    parenthesized_type: $ => seq('(', $.type, ')'),

    // -----------------------------------------------------------------
    // 词法
    // -----------------------------------------------------------------

    // `pub` / `pub(all)` / `pub(crate)` 可见性（隐藏规则：不产生节点，
    // 保持旧语料与既有高亮查询对裸 `pub` 的兼容）
    _visibility: $ => choice(
      'pub',
      seq('pub', '(', choice('all', 'crate'), ')'),
    ),

    // `#[test]` / `#[derive(Eq, Ord)]` / `#[ffi(symbol = "abs")]`：
    // 独立成项（见 source_file）：repeat 到 `]` 停，不会贪婪吞掉属性后面
    // 的 `fn`/参数名；内容按 token 化收，不建子树
    attribute: $ => seq(
      '#',
      '[',
      repeat(choice(
        $.identifier,
        $.string_literal,
        $.number_literal,
        '=',
        ',',
        '(',
        ')',
        // 数组值：`borrow = ["items"]`（array_literal 收完整数组，
        // 结束 `]` 留给字面量）
        seq('=', $.array_literal),
      )),
      ']',
    ),

    identifier: $ => /[A-Za-z_][A-Za-z0-9_]*/,

    // 整数/浮点字面量可带类型后缀（SPEC §4）：`42i64`、`9usize`、`1.5f32`。
    // 后缀必须是合法类型名，否则 `0xFF` 后面的标识符就会被吞掉。
    number_literal: $ => token(seq(
      choice(
        /0x[0-9a-fA-F_]+/,
        /0o[0-7_]+/,
        /0b[01_]+/,
        /[0-9][0-9_]*(\.[0-9_]+)?([eE][+-]?[0-9]+)?/,
      ),
      optional(choice(
        'i8', 'i16', 'i32', 'i64', 'isize',
        'u8', 'u16', 'u32', 'u64', 'usize',
        'f32', 'f64',
      )),
    )),

    string_literal: $ => token(seq(
      '"',
      repeat(choice(/[^"\\]/, /\\./)),
      '"',
    )),

    char_literal: $ => token(seq(
      "'",
      repeat1(choice(/[^'\\]/, /\\./)),
      "'",
    )),

    // 字节字符 `b'a'`
    byte_char_literal: $ => token(seq(
      'b',
      "'",
      repeat1(choice(/[^'\\]/, /\\./)),
      "'",
    )),

    template_string: $ => token(seq(
      '`',
      repeat(choice(/[^`\\]/, /\\./)),
      '`',
    )),

    dedent_string: $ => token(seq(
      'd',
      '`',
      repeat(choice(/[^`\\]/, /\\./)),
      '`',
    )),

    // DSL sigil 前缀模板（`xml`...`` / `ui`...``）：前缀是标识符且紧跟反引号
    prefixed_template_string: $ => token(seq(
      /[A-Za-z_][A-Za-z0-9_]*/,
      '`',
      repeat(choice(/[^`\\]/, /\\./)),
      '`',
    )),

    // XML DSL 模板（`xml`...``）：按 XML 子集做词法切分（注释 / 标签 / 属性 /
    // 实体 / 文本），只拆出可着色的节点、不做标签嵌套配对——不合法结构交给编译器
    // 报 LX0362，这里不产生 ERROR，避免高亮整片失效。
    // 开头 `xml`+反引号合成一个 token，长度比裸标识符 `xml` 长，避免把普通变量
    // `xml` 误判成模板，也避免与 prefixed_template_string 的前缀分支打架。
    xml_template: $ => seq(
      $._xml_template_head,
      repeat(choice(
        $.xml_comment,
        $.xml_close_tag,
        $.xml_open_tag,
        $.xml_entity,
        $.xml_interp,
        '&',
        '$',
        $.xml_text,
      )),
      '`',
    ),

    _xml_template_head: $ => token(prec(1, seq('xml', '`'))),

    xml_open_tag: $ => seq(
      '<',
      field('name', $.xml_tag_name),
      repeat(choice($.xml_attribute, $.xml_ws)),
      optional('/'),
      '>',
    ),

    xml_close_tag: $ => seq(
      '</',
      field('name', $.xml_tag_name),
      optional($.xml_ws),
      '>',
    ),

    xml_attribute: $ => seq(
      field('name', $.xml_attribute_name),
      optional($.xml_ws),
      '=',
      optional($.xml_ws),
      field('value', $.xml_attribute_value),
    ),

    xml_tag_name: $ => /[A-Za-z_][A-Za-z0-9_.:-]*/,

    xml_attribute_name: $ => /[A-Za-z_][A-Za-z0-9_.:-]*/,

    // 属性值拆成「引号 + 文本/插值 + 引号」：`${…}` 走 lx 表达式规则（变量、
    // 数字、运算符各自着色），普通文本仍由外层 xml_attribute_value 当字符串
    xml_attribute_value: $ => choice(
      seq('"', repeat(choice($.xml_interp, $._xml_attr_text_dq, '$')), '"'),
      seq("'", repeat(choice($.xml_interp, $._xml_attr_text_sq, '$')), "'"),
    ),

    _xml_attr_text_dq: $ => token(/([^"`\\$]|\\.)+/),

    _xml_attr_text_sq: $ => token(/([^'`\\$]|\\.)+/),

    // 注释按 XML 规则到第一个 `-->`；中间允许单 `-`（`-` 后必须不是 `-`）
    xml_comment: $ => token(seq('<!--', /([^-`\\]|-[^-`\\]|\\.)*/, '-->')),

    xml_entity: $ => /&(#x[0-9A-Fa-f]+|#[0-9]+|[A-Za-z][A-Za-z0-9]*);/,

    // 文本：直到 `<`、模板结束反引号、转义符、实体 `&` 或插值 `$` 为止；
    // `\`` 由 `\\.` 吃掉，不会提前结束模板。
    xml_text: $ => /([^<`\\&$]|\\.)+/,

    // 模板插值 `${expr}`：按普通 lx 表达式解析（不包成 token），插值里的
    // 变量/数字/运算符由现有高亮规则着色；`{` 嵌套由表达式语法自己配对。
    xml_interp: $ => seq('${', $._expression, '}'),

    xml_ws: $ => /[ \t\r\n]+/,

    line_comment: $ => token(seq('//', /.*/)),

    block_comment: $ => token(seq(
      '/*',
      repeat(choice(
        /[^*/]/,
        '*',
        '/',
      )),
      '*/',
    )),
  },
});
