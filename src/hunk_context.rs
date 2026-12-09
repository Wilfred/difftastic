//! Finding the function or type that contains a hunk.

use line_numbers::LineNumber;

/// The context shown for a hunk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum HunkContext {
    /// The two sides agree on the signature.
    Same(String),
    /// The signatures differ; show the signature with its changes marked.
    Changed { lhs: String, rhs: String },
}

/// The kind of change a signature segment carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SignatureChange {
    Equal,
    Removed,
    Added,
}

/// A run of signature tokens with the same change kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SignatureSegment {
    pub(crate) text: String,
    pub(crate) change: SignatureChange,
}

/// Find the context for the first displayed line of a hunk. Both sides must
/// have a context; when they differ, the context is a diff of the two
/// signatures if the signatures are similar enough.
pub(crate) fn for_hunk(
    lhs_src: &str,
    rhs_src: &str,
    lhs_tree: Option<&tree_sitter::Tree>,
    rhs_tree: Option<&tree_sitter::Tree>,
    lhs_min_line_num: Option<LineNumber>,
    rhs_min_line_num: Option<LineNumber>,
) -> Option<HunkContext> {
    // Regular diff typically shows the context based on what's
    // outside the first line (i.e., the incoming context). We choose
    // to do the same; an alternative would be to look at the entire
    // [start_i..end_i] range and only accept the context if all of
    // the block is within the node, but this seems less useful (in
    // particular, seeing the end of the function would mean we don't
    // get any context, even though it may very well be useful).
    //
    // By convention, we say that {lhs,rhs}_p is just _after_ the
    // point we are interested in, so that we don't have to try to
    // figure out how long that line is.
    let lhs_p = tree_sitter::Point {
        row: lhs_min_line_num?.as_usize(),
        column: 0,
    };
    let rhs_p = tree_sitter::Point {
        row: rhs_min_line_num?.as_usize(),
        column: 0,
    };

    let lhs_context = find_context(lhs_src, lhs_tree, lhs_p)?;
    let rhs_context = find_context(rhs_src, rhs_tree, rhs_p)?;
    if lhs_context == rhs_context {
        Some(HunkContext::Same(lhs_context))
    } else if signature_similarity(&lhs_context, &rhs_context) >= MIN_SIGNATURE_SIMILARITY {
        Some(HunkContext::Changed {
            lhs: lhs_context,
            rhs: rhs_context,
        })
    } else {
        None
    }
}

/// The share of tokens two signatures must have in common for their diff to
/// be shown. Below it the two sides are different definitions rather than one
/// changed signature, and the language name is shown instead.
const MIN_SIGNATURE_SIMILARITY: f32 = 0.5;

/// The byte ranges of the tokens of a signature. A token is a run of
/// identifier characters or a single punctuation character; whitespace is
/// skipped, so a name and its opening parenthesis are separate tokens.
fn signature_tokens(src: &str) -> Vec<(usize, usize)> {
    let mut tokens = Vec::new();
    let mut start = None;
    for (offset, ch) in src.char_indices() {
        if ch.is_whitespace() {
            if let Some(start) = start.take() {
                tokens.push((start, offset));
            }
        } else if ch.is_alphanumeric() || ch == '_' {
            if start.is_none() {
                start = Some(offset);
            }
        } else {
            if let Some(start) = start.take() {
                tokens.push((start, offset));
            }
            tokens.push((offset, offset + ch.len_utf8()));
        }
    }
    if let Some(start) = start {
        tokens.push((start, src.len()));
    }
    tokens
}

/// The number of leading and trailing tokens the two token lists share.
fn common_token_edges(
    lhs: &str,
    lhs_tokens: &[(usize, usize)],
    rhs: &str,
    rhs_tokens: &[(usize, usize)],
) -> (usize, usize) {
    let mut prefix = 0;
    while prefix < lhs_tokens.len()
        && prefix < rhs_tokens.len()
        && lhs[lhs_tokens[prefix].0..lhs_tokens[prefix].1]
            == rhs[rhs_tokens[prefix].0..rhs_tokens[prefix].1]
    {
        prefix += 1;
    }

    let mut suffix = 0;
    while suffix < lhs_tokens.len() - prefix
        && suffix < rhs_tokens.len() - prefix
        && lhs[lhs_tokens[lhs_tokens.len() - 1 - suffix].0
            ..lhs_tokens[lhs_tokens.len() - 1 - suffix].1]
            == rhs[rhs_tokens[rhs_tokens.len() - 1 - suffix].0
                ..rhs_tokens[rhs_tokens.len() - 1 - suffix].1]
    {
        suffix += 1;
    }

    (prefix, suffix)
}

/// The lengths of the longest common subsequence of every pair of token
/// prefixes.
fn lcs_table(
    lhs: &str,
    lhs_tokens: &[(usize, usize)],
    rhs: &str,
    rhs_tokens: &[(usize, usize)],
) -> Vec<Vec<u32>> {
    let mut table = vec![vec![0; rhs_tokens.len() + 1]; lhs_tokens.len() + 1];
    for i in 1..=lhs_tokens.len() {
        for j in 1..=rhs_tokens.len() {
            let lhs_token = &lhs[lhs_tokens[i - 1].0..lhs_tokens[i - 1].1];
            let rhs_token = &rhs[rhs_tokens[j - 1].0..rhs_tokens[j - 1].1];
            table[i][j] = if lhs_token == rhs_token {
                table[i - 1][j - 1] + 1
            } else {
                table[i - 1][j].max(table[i][j - 1])
            };
        }
    }
    table
}

/// The share of the longer signature's tokens that the two have in common.
fn signature_similarity(lhs: &str, rhs: &str) -> f32 {
    let lhs_tokens = signature_tokens(lhs);
    let rhs_tokens = signature_tokens(rhs);
    let table = lcs_table(lhs, &lhs_tokens, rhs, &rhs_tokens);
    let common = table[lhs_tokens.len()][rhs_tokens.len()];
    let total = lhs_tokens.len().max(rhs_tokens.len());
    if total == 0 {
        1.0
    } else {
        common as f32 / total as f32
    }
}

/// The differing part of two signatures, quoting one common token on each
/// side when one signature only gained or lost tokens, so that the change is
/// anchored.
pub(crate) fn signature_diff(lhs: &str, rhs: &str) -> String {
    let lhs_tokens = signature_tokens(lhs);
    let rhs_tokens = signature_tokens(rhs);
    let (prefix, suffix) = common_token_edges(lhs, &lhs_tokens, rhs, &rhs_tokens);
    let mut lhs_start = prefix;
    let mut lhs_end = lhs_tokens.len() - suffix;
    let mut rhs_start = prefix;
    let mut rhs_end = rhs_tokens.len() - suffix;

    if lhs_start == lhs_end || rhs_start == rhs_end {
        if lhs_start > 0 {
            lhs_start -= 1;
            rhs_start -= 1;
        }
        if lhs_end < lhs_tokens.len() {
            lhs_end += 1;
            rhs_end += 1;
        }
    }

    let lhs_mid = token_range_slice(lhs, &lhs_tokens[lhs_start..lhs_end]);
    let rhs_mid = token_range_slice(rhs, &rhs_tokens[rhs_start..rhs_end]);
    format!("{lhs_mid} -> {rhs_mid}")
}

/// The two signatures aligned token by token, with the unchanged tokens
/// shared and the differing ones marked removed or added. The tokens are
/// joined back with the whitespace of their own source, so the result reads
/// as the signature with the changes in place.
pub(crate) fn signature_segments<'a>(lhs: &'a str, rhs: &'a str) -> Vec<SignatureSegment> {
    struct Aligned<'a> {
        text: &'a str,
        change: SignatureChange,
        lhs_span: Option<(usize, usize)>,
        rhs_span: Option<(usize, usize)>,
    }

    let lhs_tokens = signature_tokens(lhs);
    let rhs_tokens = signature_tokens(rhs);
    let table = lcs_table(lhs, &lhs_tokens, rhs, &rhs_tokens);

    // Walk the alignment backwards, then put the tokens back in source order.
    let mut aligned = Vec::new();
    let (mut i, mut j) = (lhs_tokens.len(), rhs_tokens.len());
    while i > 0 || j > 0 {
        let equal = i > 0
            && j > 0
            && &lhs[lhs_tokens[i - 1].0..lhs_tokens[i - 1].1]
                == &rhs[rhs_tokens[j - 1].0..rhs_tokens[j - 1].1];
        if equal {
            aligned.push(Aligned {
                text: &rhs[rhs_tokens[j - 1].0..rhs_tokens[j - 1].1],
                change: SignatureChange::Equal,
                lhs_span: Some(lhs_tokens[i - 1]),
                rhs_span: Some(rhs_tokens[j - 1]),
            });
            i -= 1;
            j -= 1;
        } else if i > 0 && (j == 0 || table[i - 1][j] > table[i][j - 1]) {
            aligned.push(Aligned {
                text: &lhs[lhs_tokens[i - 1].0..lhs_tokens[i - 1].1],
                change: SignatureChange::Removed,
                lhs_span: Some(lhs_tokens[i - 1]),
                rhs_span: None,
            });
            i -= 1;
        } else {
            aligned.push(Aligned {
                text: &rhs[rhs_tokens[j - 1].0..rhs_tokens[j - 1].1],
                change: SignatureChange::Added,
                lhs_span: None,
                rhs_span: Some(rhs_tokens[j - 1]),
            });
            j -= 1;
        }
    }
    aligned.reverse();

    // A space is inserted unless the two tokens were adjacent on the side
    // they both come from; a removed token and an added token have no common
    // side and are always separated.
    fn separated(prev: &Aligned, next: &Aligned) -> bool {
        let spans = match (prev.change, next.change) {
            (SignatureChange::Equal, SignatureChange::Equal)
            | (SignatureChange::Equal, SignatureChange::Added)
            | (SignatureChange::Added, SignatureChange::Equal)
            | (SignatureChange::Added, SignatureChange::Added) => prev.rhs_span.zip(next.rhs_span),
            (SignatureChange::Equal, SignatureChange::Removed)
            | (SignatureChange::Removed, SignatureChange::Equal)
            | (SignatureChange::Removed, SignatureChange::Removed) => {
                prev.lhs_span.zip(next.lhs_span)
            }
            _ => return true,
        };
        match spans {
            Some((prev_span, next_span)) => prev_span.1 != next_span.0,
            None => true,
        }
    }

    let mut segments: Vec<SignatureSegment> = Vec::new();
    for (index, token) in aligned.iter().enumerate() {
        let mut text = String::new();
        if index > 0 && separated(&aligned[index - 1], token) {
            text.push(' ');
        }
        text.push_str(token.text);
        match segments.last_mut() {
            Some(segment) if segment.change == token.change => segment.text.push_str(&text),
            _ => segments.push(SignatureSegment {
                text,
                change: token.change,
            }),
        }
    }
    segments
}

/// The source text covered by a run of tokens.
fn token_range_slice<'src>(src: &'src str, tokens: &[(usize, usize)]) -> &'src str {
    match (tokens.first(), tokens.last()) {
        (Some(first), Some(last)) => &src[first.0..last.1],
        _ => "",
    }
}

fn find_context(
    src: &str,
    tree: Option<&tree_sitter::Tree>,
    context_point: tree_sitter::Point,
) -> Option<String> {
    let tree = tree?;
    let mut cursor = tree.walk();
    find_context_from_cursor(src, &mut cursor, context_point)
}

/// Node kinds that introduce a context: a function or a type
/// definition.
fn is_context_node(kind: &str) -> bool {
    matches!(
        kind,
        // Functions.
        "function_definition"
            | "function_declaration"
            | "function_item"
            | "arrow_function"
            | "function_expression"
            | "func_literal"
            // Methods and constructors.
            | "method"
            | "method_declaration"
            | "method_definition"
            | "singleton_method"
            | "constructor_declaration"
            | "init_declaration"
            | "deinit_declaration"
            // Classes and other type definitions.
            | "class"
            | "class_declaration"
            | "class_definition"
            | "class_specifier"
            | "abstract_class_declaration"
            | "interface_declaration"
            | "record_declaration"
            | "protocol_declaration"
            | "trait_item"
            // Structs and unions.
            | "struct_declaration"
            | "struct_item"
            | "struct_specifier"
            | "union_item"
            | "union_specifier"
            // Enums.
            | "enum_declaration"
            | "enum_definition"
            | "enum_item"
            | "enum_specifier"
            // Namespaces.
            | "namespace_definition"
            // Common Lisp. The grammar keeps `defun` and `lambda` in the
            // same node kind; the lambda is the one without a
            // `function_name`.
            | "defun"
    )
}

/// Node kinds that are anonymous function expressions. The kinds that are
/// always a context are in `is_context_node()`; the rest are a context only
/// when a declaration or assignment names them (`naming_declaration()`) or a
/// call receives them (`call_argument()`).
fn is_anonymous_function_node(kind: &str) -> bool {
    matches!(
        kind,
        "function_definition"
            | "function_expression"
            | "arrow_function"
            | "func_literal"
            | "closure_expression"
            | "fun_expression"
            | "lambda"
            | "lambda_expression"
            | "lambda_literal"
            | "anonymous_function"
            | "block"
            | "block_literal"
            | "do_block"
    )
}

/// Node kinds that form the body of a context node in the grammars
/// that do not expose it through a `body` field.
fn is_body_node(kind: &str) -> bool {
    matches!(
        kind,
        "block"
            | "class_body"
            | "command"
            | "compound_statement"
            | "enum_class_body"
            | "function_body"
            // OCaml's `function` form keeps its cases as direct children.
            | "match_case"
            | "statements"
    )
}

/// The child after which a definition's body starts, for the grammars that
/// keep the body as direct expression children with no field or wrapper:
/// Julia's `signature`, Emacs Lisp's `parameters` and Common Lisp's
/// `defun_header`. A definition with a `body` field needs no boundary.
fn body_boundary<'tree>(node: &tree_sitter::Node<'tree>) -> Option<tree_sitter::Node<'tree>> {
    if node.child_by_field_name("body").is_some() {
        return None;
    }
    let mut cursor = node.walk();
    let mut boundary = None;
    if cursor.goto_first_child() {
        loop {
            let child = cursor.node();
            match cursor.field_name() {
                // Emacs Lisp: the body follows the parameter list of
                // `(defun f (x) ...)`.
                Some("parameters") => boundary = Some(child),
                _ => {
                    // Julia: the body follows the signature child of
                    // `function f(x) ... end`. Common Lisp: the body follows
                    // the header child of `(defun f (x) ...)` and
                    // `(lambda (x) ...)`.
                    if child.kind() == "signature" || child.kind() == "defun_header" {
                        boundary = Some(child);
                    }
                }
            }
            if !cursor.goto_next_sibling() {
                break;
            }
        }
        cursor.goto_parent();
    }
    boundary
}

/// Node kinds that are not part of a definition's signature: attributes, doc
/// comments and other annotations, which push the definition name out of the
/// width-truncated header; and the `=` that separates a declaration from its
/// value and would otherwise trail the signature.
fn is_ignored_node(kind: &str) -> bool {
    matches!(
        kind,
        "attributes"
            | "attribute_list"
            | "attribute_specifier"
            | "modifiers"
            | "comment"
            | "line_comment"
            | "block_comment"
            | "multiline_comment"
            | "doc_comment"
            | "line_doc_comment"
            | "block_doc_comment"
            | "line_outer_doc_comment"
            | "line_inner_doc_comment"
            | "="
    )
}

/// Whether the subtree of a node carries an ignored node.
fn has_ignored_node(node: &tree_sitter::Node) -> bool {
    if is_ignored_node(node.kind()) {
        return true;
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if has_ignored_node(&child) {
            return true;
        }
    }
    false
}

/// The text of a signature child with the ignored nodes of its subtree left
/// out. A comment nested inside a signature child, such as one in a Kotlin
/// class header, is not part of the signature; a child without ignored
/// nodes keeps its source text whole. A space separates the tokens a
/// comment or a line break leaves apart, as it does the children of the
/// definition.
fn append_signature_child(
    context: &mut String,
    src: &str,
    node: &tree_sitter::Node,
    last_token_end: &mut tree_sitter::Point,
) {
    if !has_ignored_node(node) {
        // Add a space between tokens, unless they were
        // already adjacent in the file.
        if !context.is_empty()
            && (node.start_position().row != last_token_end.row
                || node.start_position().column != last_token_end.column)
        {
            context.push(' ');
        }
        context.push_str(&src[node.start_byte()..node.end_byte()]);
        *last_token_end = node.end_position();
        return;
    }
    let mut cursor = node.walk();
    if !cursor.goto_first_child() {
        return;
    }
    loop {
        let child = cursor.node();
        if !is_ignored_node(child.kind()) {
            append_signature_child(context, src, &child, last_token_end);
        }
        if !cursor.goto_next_sibling() {
            break;
        }
    }
}

/// The number of named children of a node with the given kind.
fn count_named_children(node: &tree_sitter::Node, kind: &str) -> usize {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .filter(|child| child.kind() == kind)
        .count()
}

/// The last named child of a node.
fn last_named_child<'tree>(node: &tree_sitter::Node<'tree>) -> Option<tree_sitter::Node<'tree>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor).last()
}

/// The declaration or assignment that names an anonymous function, when the
/// function is its only value. The signature starts at that node, so that
/// `local fn = function()` keeps the name the function is bound to.
fn naming_declaration<'tree>(
    src: &str,
    node: &tree_sitter::Node<'tree>,
) -> Option<tree_sitter::Node<'tree>> {
    if !is_anonymous_function_node(node.kind()) {
        return None;
    }
    let parent = node.parent()?;
    match parent.kind() {
        // JavaScript, TypeScript, Java and C#: `const f = (x) => ...`,
        // `IntUnaryOperator f = x -> ...`, `Func<int, int> f = x => ...`.
        "variable_declarator" => {
            let declaration = parent.parent()?;
            if !matches!(
                declaration.kind(),
                "lexical_declaration" | "variable_declaration" | "local_variable_declaration"
            ) {
                return None;
            }
            if count_named_children(&declaration, "variable_declarator") != 1 {
                return None;
            }
            // JavaScript and Java expose the value as a field, C# keeps it as
            // the last named child of the declarator.
            let is_value = match parent.child_by_field_name("value") {
                Some(value) => value.id() == node.id(),
                None => last_named_child(&parent).map(|child| child.id()) == Some(node.id()),
            };
            if !is_value {
                return None;
            }
            Some(declaration)
        }
        // JavaScript, Python, Ruby and PHP: `f = (x) => ...`,
        // `f = lambda x: x`, `$f = function () ...`.
        "assignment" | "assignment_expression" => {
            if parent.child_by_field_name("right").map(|value| value.id()) != Some(node.id()) {
                return None;
            }
            Some(parent)
        }
        // Elixir: `f = fn x -> ... end`, `@handler = fn ...` and
        // `state.fn = fn ...`.
        "binary_operator" => {
            if parent.child_by_field_name("right").map(|value| value.id()) != Some(node.id()) {
                return None;
            }
            let operator = parent.child_by_field_name("operator")?;
            if &src[operator.start_byte()..operator.end_byte()] != "=" {
                return None;
            }
            let left = parent.child_by_field_name("left")?;
            if !matches!(left.kind(), "identifier" | "unary_operator" | "call") {
                return None;
            }
            Some(parent)
        }
        // Object properties, class fields, JSX props and table fields:
        // `handler: (x) => ...`, `f = (x) => ...`, `onClick={() => ...}`,
        // `fn = function() ...`.
        "pair" | "field_definition" | "field" => {
            if parent.child_by_field_name("value").map(|value| value.id()) != Some(node.id()) {
                return None;
            }
            Some(parent)
        }
        "jsx_expression" => {
            if parent.named_child_count() != 1 {
                return None;
            }
            let attribute = parent.parent()?;
            if attribute.kind() != "jsx_attribute" {
                return None;
            }
            Some(attribute)
        }
        // Default parameter values: `cb = () => ...`, `cb=lambda x: x`.
        "assignment_pattern" => {
            if parent.child_by_field_name("right").map(|value| value.id()) != Some(node.id()) {
                return None;
            }
            Some(parent)
        }
        "default_parameter" => {
            if parent.child_by_field_name("value").map(|value| value.id()) != Some(node.id()) {
                return None;
            }
            Some(parent)
        }
        // Kotlin keeps a default lambda as the last child of the parameter
        // list: `fun f(cb: () -> Unit = { ... })`, Swift keeps it on the
        // declaration itself: `func f(cb: () -> Void = { ... })`.
        "function_value_parameters" => {
            if last_named_child(&parent).map(|child| child.id()) != Some(node.id()) {
                return None;
            }
            Some(parent)
        }
        "function_declaration" => {
            if parent
                .child_by_field_name("default_value")
                .map(|value| value.id())
                != Some(node.id())
            {
                return None;
            }
            Some(parent)
        }
        // Go: a keyed element of a composite literal, `"a": func() { ... }`.
        // The grammar wraps the value in a `literal_element`, so the key is
        // one level up.
        "literal_element" => {
            let outer = parent.parent()?;
            if outer.kind() == "keyed_element" {
                Some(outer)
            } else {
                Some(parent)
            }
        }
        // Lua and Go wrap the value in an `expression_list`.
        "expression_list" => {
            if parent.named_child_count() != 1 {
                return None;
            }
            let outer = parent.parent()?;
            match outer.kind() {
                // Lua: `local f = function() ... end`, `f = function() ...`.
                "assignment_statement" => {
                    let mut cursor = outer.walk();
                    let targets = outer
                        .children(&mut cursor)
                        .find(|child| child.kind() == "variable_list")?;
                    if targets.named_child_count() != 1 {
                        return None;
                    }
                    Some(
                        outer
                            .parent()
                            .filter(|parent| parent.kind() == "variable_declaration")
                            .unwrap_or(outer),
                    )
                }
                // Go: `f := func() ...`.
                "short_var_declaration" => {
                    if outer.child_by_field_name("right").map(|value| value.id())
                        != Some(parent.id())
                    {
                        return None;
                    }
                    if outer
                        .child_by_field_name("left")
                        .map(|left| left.named_child_count())
                        != Some(1)
                    {
                        return None;
                    }
                    Some(outer)
                }
                // Go: `var f = func() ...` and `var (f = func() ...)`.
                "var_spec" => {
                    if outer.child_by_field_name("value").map(|value| value.id())
                        != Some(parent.id())
                    {
                        return None;
                    }
                    let declaration = outer.parent()?;
                    match declaration.kind() {
                        // `var (f = func() ...)` keeps the spec, which is
                        // the line that names the function.
                        "var_spec_list" => Some(outer),
                        "var_declaration"
                            if count_named_children(&declaration, "var_spec") == 1 =>
                        {
                            Some(declaration)
                        }
                        _ => None,
                    }
                }
                _ => None,
            }
        }
        // Rust: `let f = |x| ...`.
        "let_declaration" => {
            if parent.child_by_field_name("value").map(|value| value.id()) != Some(node.id()) {
                return None;
            }
            match parent.child_by_field_name("pattern")?.kind() {
                "identifier" | "mut_pattern" => Some(parent),
                _ => None,
            }
        }
        // C++: `auto f = [](int x) ...`.
        "init_declarator" => {
            if parent.child_by_field_name("value").map(|value| value.id()) != Some(node.id()) {
                return None;
            }
            let declaration = parent.parent()?;
            if declaration.kind() != "declaration"
                || count_named_children(&declaration, "init_declarator") != 1
            {
                return None;
            }
            Some(declaration)
        }
        // Kotlin: `val f = { x -> ... }` and Swift: `let f = { (x) in ... }`.
        "property_declaration" => {
            match parent.child_by_field_name("value") {
                Some(value) => {
                    if value.id() != node.id() {
                        return None;
                    }
                }
                None => {
                    if count_named_children(&parent, "variable_declaration") != 1
                        || last_named_child(&parent).map(|child| child.id()) != Some(node.id())
                    {
                        return None;
                    }
                }
            }
            Some(parent)
        }
        _ => None,
    }
}

/// Node kinds that hold the arguments of a call.
fn is_argument_container(kind: &str) -> bool {
    matches!(kind, "arguments" | "argument_list" | "value_arguments")
}

/// Node kinds that are a call expression.
fn is_call_node(kind: &str) -> bool {
    matches!(
        kind,
        "call"
            | "call_expression"
            | "application_expression"
            | "function_call"
            | "function_call_expression"
            | "invocation_expression"
            | "member_call_expression"
            | "message_expression"
            | "method_invocation"
            | "new_expression"
            | "object_creation_expression"
    )
}

/// Whether a direct child of an argument container is an anonymous function
/// argument. Some grammars wrap every argument in an `argument` or
/// `value_argument` node.
fn is_anonymous_argument(node: &tree_sitter::Node) -> bool {
    if is_anonymous_function_node(node.kind()) {
        return true;
    }
    // OCaml wraps each argument in a parenthesized expression:
    // `List.map (fun x -> ...) xs`.
    if node.kind() == "parenthesized_expression" {
        return node
            .child_by_field_name("expression")
            .is_some_and(|expression| is_anonymous_function_node(expression.kind()));
    }
    matches!(node.kind(), "argument" | "value_argument")
        && last_named_child(node).is_some_and(|child| is_anonymous_function_node(child.kind()))
}

/// The number of direct anonymous function arguments of a call.
fn anonymous_argument_count(container: &tree_sitter::Node) -> usize {
    let mut cursor = container.walk();
    container
        .named_children(&mut cursor)
        .filter(|child| is_anonymous_argument(child))
        .count()
}

/// The call that receives an anonymous function as its only anonymous
/// argument. The signature starts at the call, so that
/// `g.before_test("whatever", function()` keeps the call that the function is
/// passed to.
fn call_argument<'tree>(node: &tree_sitter::Node<'tree>) -> Option<tree_sitter::Node<'tree>> {
    if !is_anonymous_function_node(node.kind()) {
        return None;
    }
    let parent = node.parent()?;
    // Ruby's block is the call's only block argument.
    if parent.kind() == "call"
        && parent.child_by_field_name("block").map(|block| block.id()) == Some(node.id())
    {
        return Some(parent);
    }
    // Objective-C's block literal sits directly in the message expression,
    // `[obj bar:^{ ... }]`. A lambda in the call's `function` field is the
    // callee, not an argument: an IIFE keeps the enclosing context.
    if is_call_node(parent.kind()) {
        if parent
            .child_by_field_name("function")
            .map(|function| function.id())
            == Some(node.id())
        {
            return None;
        }
        return (anonymous_argument_count(&parent) == 1).then_some(parent);
    }
    // OCaml keeps each argument in the call's `argument` field,
    // parenthesized: `List.map (fun x -> ...) xs`. A parenthesized function
    // in the call's `function` field is the callee, so an immediately
    // applied one keeps the enclosing context.
    if parent.kind() == "parenthesized_expression" {
        let call = parent.parent()?;
        if !is_call_node(call.kind())
            || call
                .child_by_field_name("argument")
                .map(|argument| argument.id())
                != Some(parent.id())
        {
            return None;
        }
        return (anonymous_argument_count(&call) == 1).then_some(call);
    }
    // Swift's trailing closure sits directly in the call suffix.
    if parent.kind() == "call_suffix" {
        let call = parent.parent()?;
        if !is_call_node(call.kind()) {
            return None;
        }
        let mut cursor = parent.walk();
        let mut anonymous = 0;
        for child in parent.named_children(&mut cursor) {
            if is_anonymous_function_node(child.kind()) {
                anonymous += 1;
            } else if child.kind() == "value_arguments" {
                anonymous += anonymous_argument_count(&child);
            }
        }
        return (anonymous == 1).then_some(call);
    }
    // Kotlin's trailing lambda sits directly in the call suffix; the other
    // grammars wrap the function in its argument list, sometimes through an
    // `argument` or `value_argument` node.
    if parent.kind() == "annotated_lambda" {
        let suffix = parent.parent()?;
        let call = suffix.parent()?;
        if suffix.kind() != "call_suffix"
            || !is_call_node(call.kind())
            || last_named_child(&parent).map(|child| child.id()) != Some(node.id())
        {
            return None;
        }
        let mut cursor = suffix.walk();
        let lambdas = suffix
            .named_children(&mut cursor)
            .filter(|child| child.kind() == "annotated_lambda")
            .count();
        return (lambdas == 1).then_some(call);
    }
    let container = match parent.kind() {
        "argument" | "value_argument" => parent.parent()?,
        _ => parent,
    };
    if !is_argument_container(container.kind()) {
        return None;
    }
    let parent_of_container = container.parent()?;
    let call = match parent_of_container.kind() {
        "call_suffix" => parent_of_container.parent()?,
        _ => parent_of_container,
    };
    if !is_call_node(call.kind()) {
        return None;
    }
    match call.child_by_field_name("arguments") {
        Some(arguments) if arguments.id() != container.id() => return None,
        // Kotlin and Swift keep the arguments in a `call_suffix`; Elixir and
        // PHP expose the argument list as an unnamed child of the call.
        _ => {}
    }
    if anonymous_argument_count(&container) != 1 {
        return None;
    }
    Some(call)
}

/// The single named child of a node.
fn single_named_child<'tree>(node: &tree_sitter::Node<'tree>) -> Option<tree_sitter::Node<'tree>> {
    if node.named_child_count() != 1 {
        return None;
    }
    let mut cursor = node.walk();
    let child = node.named_children(&mut cursor).next();
    child
}

/// The declaration and the initializer of a variable declaration, when the
/// grammar keeps the name and the initializer in one node. A declaration
/// with several declarators names the declarator whose initializer holds
/// the point, as the declarator alone drops the type the declaration
/// shares; a single declarator keeps the whole declaration. An initializer
/// that is an anonymous function is no match: the declaration or the call
/// that receives it names the function.
fn initializer_declaration<'tree>(
    src: &str,
    node: &tree_sitter::Node<'tree>,
    context_point: tree_sitter::Point,
) -> Option<(tree_sitter::Node<'tree>, tree_sitter::Node<'tree>)> {
    match node.kind() {
        // C and C++.
        "declaration" => {
            if count_named_children(node, "init_declarator") == 1 {
                let mut cursor = node.walk();
                let declarator = node
                    .named_children(&mut cursor)
                    .find(|child| child.kind() == "init_declarator")?;
                Some((*node, declarator.child_by_field_name("value")?))
            } else {
                let declarator = declarator_at_point(node, "init_declarator", context_point)?;
                Some((declarator, declarator.child_by_field_name("value")?))
            }
        }
        // JavaScript and TypeScript, C#, and Lua's `local`/`global`.
        "lexical_declaration" | "variable_declaration" => {
            let declarators = count_named_children(node, "variable_declarator");
            let assignments = count_named_children(node, "assignment_statement");
            if declarators == 1 && assignments == 0 {
                let mut cursor = node.walk();
                let declarator = node
                    .named_children(&mut cursor)
                    .find(|child| child.kind() == "variable_declarator")?;
                Some((*node, declarator_value(&declarator)?))
            } else if declarators > 1 && assignments == 0 {
                let declarator = declarator_at_point(node, "variable_declarator", context_point)?;
                Some((declarator, declarator_value(&declarator)?))
            } else if assignments == 1 {
                let mut cursor = node.walk();
                let assignment = node
                    .named_children(&mut cursor)
                    .find(|child| child.kind() == "assignment_statement")?;
                Some((*node, assignment_value(&assignment)?))
            } else {
                // Zig keeps the name and the value as direct children:
                // `const x = ...`.
                let mut cursor = node.walk();
                let first = node.named_children(&mut cursor).next()?;
                if first.kind() != "identifier" {
                    return None;
                }
                Some((*node, last_named_child(node)?))
            }
        }
        // Lua's and Go's plain assignments.
        "assignment_statement" => {
            if node.parent().map(|parent| parent.kind()) == Some("variable_declaration") {
                // The enclosing `local`/`global` declaration carries the name.
                return None;
            }
            // Go spells the sides as fields; Lua keeps two expression lists.
            if let (Some(left), Some(right)) = (
                node.child_by_field_name("left"),
                node.child_by_field_name("right"),
            ) {
                if left.named_child_count() != 1 {
                    return None;
                }
                return Some((*node, single_named_child(&right)?));
            }
            Some((*node, assignment_value(node)?))
        }
        // JavaScript, PHP, Python and Ruby. Kotlin and Swift name no sides:
        // Swift spells the value as the `result` field, Kotlin keeps it as
        // the last named child.
        "assignment_expression" | "assignment" => {
            if let Some(right) = node.child_by_field_name("right") {
                return Some((*node, right));
            }
            if let Some(result) = node.child_by_field_name("result") {
                return Some((*node, result));
            }
            Some((*node, last_named_child(node)?))
        }
        // Go. A grouped declaration names the spec whose value holds the
        // point; a single spec keeps the `var` keyword in the signature.
        "var_declaration" => {
            let mut cursor = node.walk();
            let list = node
                .children(&mut cursor)
                .find(|child| child.kind() == "var_spec_list");
            if let Some(list) = list {
                let mut list_cursor = list.walk();
                let found = list.named_children(&mut list_cursor).find_map(|spec| {
                    go_spec_value_at(&spec, context_point).map(|value| (spec, value))
                });
                found
            } else if count_named_children(node, "var_spec") == 1 {
                let mut cursor = node.walk();
                let spec = node
                    .named_children(&mut cursor)
                    .find(|child| child.kind() == "var_spec")?;
                Some((
                    *node,
                    single_named_child(&spec.child_by_field_name("value")?)?,
                ))
            } else {
                None
            }
        }
        "short_var_declaration" => {
            let left = node.child_by_field_name("left")?;
            if left.named_child_count() != 1 {
                return None;
            }
            let right = node.child_by_field_name("right")?;
            Some((*node, single_named_child(&right)?))
        }
        // Rust.
        "let_declaration" | "static_item" | "const_item" => {
            Some((*node, node.child_by_field_name("value")?))
        }
        // Java and C++.
        "local_variable_declaration" | "field_declaration" => {
            if count_named_children(node, "variable_declarator") == 1 {
                let mut cursor = node.walk();
                let declarator = node
                    .named_children(&mut cursor)
                    .find(|child| child.kind() == "variable_declarator")?;
                return Some((*node, declarator.child_by_field_name("value")?));
            }
            if count_named_children(node, "variable_declarator") > 1 {
                let declarator = declarator_at_point(node, "variable_declarator", context_point)?;
                return Some((declarator, declarator.child_by_field_name("value")?));
            }
            // C++ keeps a field initializer in the `default_value` field:
            // `int x = [] { ... }();`.
            Some((*node, node.child_by_field_name("default_value")?))
        }
        // Kotlin and Swift.
        "property_declaration" => {
            if let Some(value) = node.child_by_field_name("value") {
                return Some((*node, value));
            }
            // Kotlin keeps the value as the last named child; a declaration
            // without an initializer ends with the name instead.
            let value = last_named_child(node)?;
            if value.kind() == "variable_declaration" {
                return None;
            }
            Some((*node, value))
        }
        // Scala: `val r = ...`.
        "val_definition" => Some((*node, node.child_by_field_name("value")?)),
        // OCaml: `let f = ...`; the grammar keeps the `let` keyword beside
        // the binding, so the declaration is the definition that wraps it.
        "let_binding" => {
            let definition = node.parent()?;
            if definition.kind() != "value_definition" {
                return None;
            }
            Some((definition, node.child_by_field_name("body")?))
        }
        // Haskell: `xs = ...`.
        "bind" => {
            let matched = node.child_by_field_name("match")?;
            Some((*node, matched.child_by_field_name("expression")?))
        }
        // JavaScript and TypeScript class fields: `f = [...]`.
        "field_definition" | "public_field_definition" => {
            let value = node.child_by_field_name("value")?;
            (!is_anonymous_function_node(value.kind())).then_some((*node, value))
        }
        // Elixir: `x = [...]`; the operator text decides, and the left side
        // is a plain binding. A function value is named by the binding that
        // holds it instead.
        "binary_operator" => {
            let operator = node.child_by_field_name("operator")?;
            if &src[operator.start_byte()..operator.end_byte()] != "=" {
                return None;
            }
            if node.child_by_field_name("left")?.kind() != "identifier" {
                return None;
            }
            let value = node.child_by_field_name("right")?;
            (!is_anonymous_function_node(value.kind())).then_some((*node, value))
        }
        _ => None,
    }
}

/// The initializer of a declarator: the grammars name it with a `value`
/// field, C# keeps it as the last named child of the declarator.
fn declarator_value<'tree>(
    declarator: &tree_sitter::Node<'tree>,
) -> Option<tree_sitter::Node<'tree>> {
    declarator.child_by_field_name("value").or_else(|| {
        (declarator.named_child_count() >= 2)
            .then(|| last_named_child(declarator))
            .flatten()
    })
}

/// The declarator of the given kind whose initializer holds the point, for
/// a declaration with several declarators: `int a = 1, b[] = {...}` names
/// `b[]`. A declarator without a value, or with an anonymous function for
/// one, is no match.
fn declarator_at_point<'tree>(
    node: &tree_sitter::Node<'tree>,
    kind: &str,
    context_point: tree_sitter::Point,
) -> Option<tree_sitter::Node<'tree>> {
    let mut cursor = node.walk();
    let found = node
        .named_children(&mut cursor)
        .filter(|child| child.kind() == kind)
        .find(|declarator| {
            declarator
                .child_by_field_name("value")
                .is_some_and(|value| {
                    !is_anonymous_function_node(value.kind())
                        && context_point > value.start_position()
                        && context_point <= value.end_position()
                })
        });
    found
}

/// The single value of a Go `var` spec, when it is not an anonymous
/// function and holds the point.
fn go_spec_value_at<'tree>(
    spec: &tree_sitter::Node<'tree>,
    context_point: tree_sitter::Point,
) -> Option<tree_sitter::Node<'tree>> {
    let value = single_named_child(&spec.child_by_field_name("value")?)?;
    (!is_anonymous_function_node(value.kind())
        && context_point > value.start_position()
        && context_point <= value.end_position())
    .then_some(value)
}

fn assignment_value<'tree>(
    assignment: &tree_sitter::Node<'tree>,
) -> Option<tree_sitter::Node<'tree>> {
    let mut cursor = assignment.walk();
    let values = assignment
        .named_children(&mut cursor)
        .find(|child| child.kind() == "expression_list")?;
    single_named_child(&values)
}

/// The signature of a variable declaration whose initializer contains the
/// point: the declaration up to the initializer, with the assignment operator
/// removed. The initializer is the body of such a context, so a hunk inside a
/// table shows the variable it defines.
fn variable_context(
    src: &str,
    node: &tree_sitter::Node,
    context_point: tree_sitter::Point,
) -> Option<String> {
    let (declaration, value) = initializer_declaration(src, node, context_point)?;
    if context_point <= value.start_position() || context_point > value.end_position() {
        return None;
    }
    let text = &src[declaration.start_byte()..value.start_byte()];
    let mut signature = text.split_whitespace().collect::<Vec<_>>().join(" ");
    while signature.ends_with('=') || signature.ends_with(':') {
        signature.pop();
        signature = signature.trim_end().to_string();
    }
    if signature.is_empty() {
        None
    } else {
        Some(signature)
    }
}

/// The constructor or object expression with an anonymous body or object
/// initializer, as a context: `new Foo() { ... }`, C# `new Foo { ... }` and
/// Kotlin `object : Foo() { ... }` show what the body implements.
fn creation_context(
    src: &str,
    node: &tree_sitter::Node,
    context_point: tree_sitter::Point,
) -> Option<String> {
    let body = if node.kind() == "object_creation_expression" {
        node.child_by_field_name("initializer").or_else(|| {
            let mut cursor = node.walk();
            let body = node
                .named_children(&mut cursor)
                .find(|child| child.kind() == "class_body");
            body
        })?
    } else if node.kind() == "object_literal" {
        // Kotlin: `object : Foo() { ... }`.
        let body = node.child_by_field_name("class_body").or_else(|| {
            let mut cursor = node.walk();
            let body = node
                .named_children(&mut cursor)
                .find(|child| child.kind() == "class_body");
            body
        })?;
        body
    } else {
        return None;
    };
    if context_point <= body.start_position() || context_point > body.end_position() {
        return None;
    }
    let text = &src[node.start_byte()..body.start_byte()];
    let signature = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if signature.is_empty() {
        None
    } else {
        Some(signature)
    }
}

/// The `#define` whose replacement contains the point, as a context: the
/// signature runs from the directive to the replacement, so a hunk inside a
/// macro body shows `#define F(x)`. The replacement of an object-like macro
/// starts on the next line, so the range is the node's own.
fn macro_context(
    src: &str,
    node: &tree_sitter::Node,
    context_point: tree_sitter::Point,
) -> Option<String> {
    if !matches!(node.kind(), "preproc_def" | "preproc_function_def") {
        return None;
    }
    let value = node.child_by_field_name("value")?;
    if context_point <= node.start_position() || context_point > node.end_position() {
        return None;
    }
    let text = &src[node.start_byte()..value.start_byte()];
    let mut signature = text.split_whitespace().collect::<Vec<_>>().join(" ");
    while signature.ends_with('\\') {
        signature.pop();
        signature = signature.trim_end().to_string();
    }
    if signature.is_empty() {
        None
    } else {
        Some(signature)
    }
}

/// The Rust macro definition a hunk inside its rules belongs to, as a
/// context: the signature runs from the directive to the rule delimiters, so
/// a hunk in a rule shows `macro_rules! m`. The delimiters are anonymous
/// tokens of the definition, so the signature drops them.
fn macro_definition_context(
    src: &str,
    node: &tree_sitter::Node,
    context_point: tree_sitter::Point,
) -> Option<String> {
    if node.kind() != "macro_definition" {
        return None;
    }
    let mut cursor = node.walk();
    let first_rule = node
        .children(&mut cursor)
        .find(|child| child.kind() == "macro_rule")?;
    if context_point <= node.start_position() || context_point > node.end_position() {
        return None;
    }
    let text = &src[node.start_byte()..first_rule.start_byte()];
    let mut signature = text.split_whitespace().collect::<Vec<_>>().join(" ");
    while matches!(signature.chars().last(), Some('{' | '(' | '[')) {
        signature.pop();
        signature = signature.trim_end().to_string();
    }
    if signature.is_empty() {
        None
    } else {
        Some(signature)
    }
}

/// The call a `do` block belongs to, as a context: the signature runs from
/// the call to the first statement of the block, so `foo do` is shown.
fn do_block_context(src: &str, node: &tree_sitter::Node) -> Option<String> {
    if node.kind() != "do_block" {
        return None;
    }
    let call = node.parent()?;
    if call.kind() != "call" {
        return None;
    }
    // Ruby keeps its block as the call's `block` field; the anonymous
    // function path names that one.
    if call.child_by_field_name("block").map(|block| block.id()) == Some(node.id()) {
        return None;
    }
    let mut cursor = node.walk();
    let body = node.named_children(&mut cursor).next()?;
    let text = &src[call.start_byte()..body.start_byte()];
    let signature = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if signature.is_empty() {
        None
    } else {
        Some(signature)
    }
}

/// The Clojure `fn` form whose body contains the point, as a context: the
/// signature runs from the form to its parameters, so a hunk in the body
/// shows `(fn [x]`, and the `#()` reader literal shows `#(`. A form with no
/// parameter vector, such as the multi-arity `(fn ([x] ...) ...)`, has its
/// body follow the `fn` symbol, and the signature is `(fn`. The grammar
/// keeps every form in a `list_lit`, so the `fn` symbol is read from the
/// first child.
fn fn_form_context(
    src: &str,
    node: &tree_sitter::Node,
    context_point: tree_sitter::Point,
) -> Option<String> {
    let mut cursor = node.walk();
    let body_start = match node.kind() {
        // The reader literal `#(+ % 1)`: its values are the body.
        "anon_fn_lit" => node
            .named_children(&mut cursor)
            .next()
            .map(|value| value.start_byte())?,
        // The `fn` special form `(fn [x] ...)`. The first child is the `fn`
        // symbol, and a single-arity form keeps its parameters in a vector
        // after it.
        "list_lit" => {
            let mut children = node.named_children(&mut cursor);
            let fn_symbol = children.next()?;
            if fn_symbol.kind() != "sym_lit"
                || &src[fn_symbol.start_byte()..fn_symbol.end_byte()] != "fn"
            {
                return None;
            }
            children
                .find(|child| child.kind() == "vec_lit")
                .map(|params| params.end_byte())
                .unwrap_or_else(|| fn_symbol.end_byte())
        }
        _ => return None,
    };
    if context_point <= node.start_position() || context_point > node.end_position() {
        return None;
    }
    let text = &src[node.start_byte()..body_start];
    let signature = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if signature.is_empty() {
        None
    } else {
        Some(signature)
    }
}

/// The container a declaration defines, when the grammar keeps the name and the
/// container in one node, as in Zig's `const X = struct { ... }`.
fn container_declaration<'tree>(
    node: &tree_sitter::Node<'tree>,
) -> Option<tree_sitter::Node<'tree>> {
    if node.kind() != "variable_declaration" {
        return None;
    }
    let mut cursor = node.walk();
    let found = node.children(&mut cursor).find(|child| {
        matches!(
            child.kind(),
            "struct_declaration" | "enum_declaration" | "union_declaration" | "opaque_declaration"
        )
    });
    found
}

/// Given a cursor (pointing at some node), try to find the most specific
/// context node (a function or a type definition) that contains the given
/// point.
fn find_context_from_cursor(
    src: &str,
    cursor: &mut tree_sitter::TreeCursor,
    context_point: tree_sitter::Point,
) -> Option<String> {
    let node = cursor.node();
    // The point is the start of the first displayed line, which is "just after"
    // the incoming-context boundary: a node that begins exactly at the point
    // is the line itself, not the enclosing definition, so the comparison is
    // non-strict.
    if context_point <= node.start_position() || context_point > node.end_position() {
        return None;
    }
    if node.child_count() == 0 {
        return None;
    }

    // See if this node defines a new context (e.g. a function definition).
    // If so, we combine all of its child node text _except_ the body of the
    // definition itself. So for “fn foo() { 42; }” (which is a
    // function_definition), we should return “fn foo()”, and a change inside a
    // struct body keeps the struct signature. An alternative (probably
    // needed for some languages?) would be to have a list of explicitly
    // allowed node types instead of disallowed ones. This would fix e.g.
    // languages like Julia or elisp, where the grammar doesn't seem to have
    // an idea of the function block itself (so the context becomes the
    // entire function, which then often is not the same on the left and
    // right sides).
    let container = container_declaration(&node);
    let prefix = naming_declaration(src, &node).or_else(|| call_argument(&node));
    let variable = variable_context(src, &node, context_point);
    let block = do_block_context(src, &node);
    let creation = creation_context(src, &node, context_point);
    let macro_sig = macro_context(src, &node, context_point);
    let macro_def = macro_definition_context(src, &node, context_point);
    let fn_form = fn_form_context(src, &node, context_point);
    // An anonymous function without a name of its own or a naming prefix is
    // not a context: a bare `function()` or `() =>` says less than the
    // enclosing definition, so the enclosing context is kept.
    let named_anonymous = prefix.is_some()
        || node.child_by_field_name("name").is_some()
        || node.child_by_field_name("declarator").is_some()
        // Julia's function definition carries no name field; the signature
        // boundary marks it as a definition of its own.
        || body_boundary(&node).is_some();
    let eligible = if is_anonymous_function_node(node.kind()) && !named_anonymous {
        false
    } else {
        is_context_node(node.kind()) || container.is_some() || prefix.is_some()
    };
    let mut context = None;
    if let Some(variable) = variable {
        context = Some(variable);
    } else if let Some(block) = block {
        context = Some(block);
    } else if let Some(creation) = creation {
        context = Some(creation);
    } else if let Some(macro_sig) = macro_sig {
        context = Some(macro_sig);
    } else if let Some(macro_def) = macro_def {
        context = Some(macro_def);
    } else if let Some(fn_form) = fn_form {
        context = Some(fn_form);
    } else if eligible {
        // The grammars name the body with a `body` field; Haskell's class uses
        // `declarations`, Zig's container is a child of the declaration that
        // names it, and the rest are covered by `is_body_node()`.
        let body = node
            .child_by_field_name("body")
            .or_else(|| node.child_by_field_name("declarations"))
            .or_else(|| {
                // Elixir hides an anonymous function's body in its clause.
                if node.kind() != "anonymous_function" {
                    return None;
                }
                let mut cursor = node.walk();
                let clause = node
                    .named_children(&mut cursor)
                    .filter(|child| child.kind() == "stab_clause")
                    .find(|clause| {
                        // The point is the start of its line and a clause
                        // head is indented, so a clause sharing the point's
                        // line contains it.
                        context_point.row >= clause.start_position().row
                            && context_point <= clause.end_position()
                    });
                clause.and_then(|clause| clause.child_by_field_name("right"))
            })
            .or_else(|| {
                // Scala's brace block is the lambda it wraps:
                // `list.map { x => ... }`.
                if node.kind() != "block" || node.named_child_count() != 1 {
                    return None;
                }
                let mut block_cursor = node.walk();
                let child = node.named_children(&mut block_cursor).next()?;
                (child.kind() == "lambda_expression").then_some(child)
            })
            .or(container);
        let body_id = body.map(|body| body.id());
        let body_start = body.map(|body| body.start_byte());
        let boundary = body_id.is_none().then(|| body_boundary(&node)).flatten();
        let mut possible_new_context = String::new();
        cursor.goto_first_child();
        let mut last_token_end = tree_sitter::Point {
            row: usize::MAX,
            column: usize::MAX,
        };
        let mut seen_body = false;
        let mut boundary_passed = false;
        loop {
            let child = cursor.node();
            let is_body = boundary_passed
                || match body_id {
                    Some(body_id) => child.id() == body_id,
                    None => is_body_node(child.kind()),
                };
            if is_body {
                seen_body = true;
            } else if !seen_body && !is_ignored_node(child.kind()) {
                let nested_body = body_start.filter(|body_start| {
                    child.start_byte() < *body_start && *body_start <= child.end_byte()
                });
                match nested_body {
                    Some(body_start) => {
                        // Add a space between tokens, unless they were
                        // already adjacent in the file.
                        if !possible_new_context.is_empty()
                            && (child.start_position().row != last_token_end.row
                                || child.start_position().column != last_token_end.column)
                        {
                            possible_new_context += " ";
                        }
                        // The body sits inside this child: take its prefix.
                        possible_new_context += &src[child.start_byte()..body_start];
                        seen_body = true;
                    }
                    None => {
                        // An earlier clause is not part of the signature of
                        // a body that lives in a later one: f = fn x -> ...
                        // y -> would otherwise carry the whole first clause.
                        let earlier_clause = child.kind() == "stab_clause"
                            && body_start.is_some_and(|start| child.end_byte() < start);
                        if !earlier_clause {
                            append_signature_child(
                                &mut possible_new_context,
                                src,
                                &child,
                                &mut last_token_end,
                            );
                        }
                    }
                }
            }
            if let Some(boundary) = &boundary {
                if boundary.id() == child.id() {
                    boundary_passed = true;
                }
            }
            if !cursor.goto_next_sibling() {
                break;
            }
        }
        cursor.goto_parent();
        if seen_body && (!possible_new_context.is_empty() || prefix.is_some()) {
            // An anonymous function keeps the declaration that names it or
            // the call that receives it, so that `local fn = function()` and
            // `g.before_test("whatever", function()` are the context rather
            // than the bare `function()`. A parameterless lambda has no
            // tokens of its own before the body, so the prefix is the whole
            // context: `cb: () -> Unit =` for a Kotlin default.
            if let Some(prefix) = prefix {
                let prefix = &src[prefix.start_byte()..node.start_byte()];
                possible_new_context = format!("{prefix}{possible_new_context}");
            }
            // Squeeze whitespace, including newlines, into single
            // spaces.
            possible_new_context = possible_new_context
                .split_whitespace()
                .collect::<Vec<&str>>()
                .join(" ");
            context = Some(possible_new_context);
        }
    }

    // Any of the children may define a more specific context than us (e.g.,
    // a function is more specific than a class), so keep on recursing even
    // if this node is a context node.
    cursor.goto_first_child();
    loop {
        let sub_context = find_context_from_cursor(src, cursor, context_point);
        if sub_context.is_some() {
            context = sub_context;
            break;
        }
        if !cursor.goto_next_sibling() {
            break;
        }
    }
    cursor.goto_parent();

    context
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::guess_language::Language;
    use crate::parse::tree_sitter_parser as tsp;

    #[test]
    fn test_find_context() {
        let src = r##"
#include <stdio.h>

int main(int argc, char **argv) {
  printf("hello, world!\n");
}
        "##;
        let tree = tsp::to_tree(&src, &tsp::from_language(Language::C));
        let inside_point = tree_sitter::Point { row: 4, column: 0 };

        let inside_context = find_context(&src, Some(&tree), inside_point);
        assert_eq!(
            inside_context,
            Some("int main(int argc, char **argv)".to_string())
        );

        let outside_point = tree_sitter::Point { row: 1, column: 0 };
        let outside_context = find_context(&src, Some(&tree), outside_point);
        assert_eq!(outside_context, None);
    }

    #[test]
    fn test_find_context_skips_attributes() {
        let src = "/// A documented function.\n#[inline]\nfn foo(x: i32) -> i32 {\n    x\n}\n";
        let tree = tsp::to_tree(src, &tsp::from_language(Language::Rust));
        let inside_point = tree_sitter::Point { row: 3, column: 0 };

        assert_eq!(
            find_context(src, Some(&tree), inside_point),
            Some("fn foo(x: i32) -> i32".to_string())
        );
    }

    #[test]
    fn test_find_context_skips_nested_comment() {
        let src = "fn f(\n    x: i32, /* c */\n    y: i32,\n) {\n    x\n}\n";
        let tree = tsp::to_tree(src, &tsp::from_language(Language::Rust));
        let inside_point = tree_sitter::Point { row: 4, column: 0 };

        assert_eq!(
            find_context(src, Some(&tree), inside_point),
            Some("fn f( x: i32, y: i32, )".to_string())
        );
    }

    #[test]
    fn test_find_context_struct() {
        let src = "struct point {\n  int x;\n  int y;\n};\n";
        let tree = tsp::to_tree(src, &tsp::from_language(Language::C));
        let inside_point = tree_sitter::Point { row: 2, column: 0 };

        assert_eq!(
            find_context(src, Some(&tree), inside_point),
            Some("struct point".to_string())
        );
    }

    #[test]
    fn test_find_context_union() {
        let src = "union value {\n  int i;\n  float f;\n};\n";
        let tree = tsp::to_tree(src, &tsp::from_language(Language::C));
        let inside_point = tree_sitter::Point { row: 2, column: 0 };

        assert_eq!(
            find_context(src, Some(&tree), inside_point),
            Some("union value".to_string())
        );
    }

    #[test]
    fn test_find_context_class() {
        let src = "class Point(Base):\n    x = 0\n    y = 0\n";
        let tree = tsp::to_tree(src, &tsp::from_language(Language::Python));
        let inside_point = tree_sitter::Point { row: 2, column: 0 };

        assert_eq!(
            find_context(src, Some(&tree), inside_point),
            Some("class Point(Base):".to_string())
        );
    }

    #[test]
    fn test_find_context_kotlin_class() {
        let src = "class Foo {\n    val x = 1\n    val y = 2\n}\n";
        let tree = tsp::to_tree(src, &tsp::from_language(Language::Kotlin));
        let inside_point = tree_sitter::Point { row: 2, column: 0 };

        assert_eq!(
            find_context(src, Some(&tree), inside_point),
            Some("class Foo".to_string())
        );
    }

    #[test]
    fn test_find_context_java_method() {
        let src = "class Foo {\n    int bar(int x) {\n        return x;\n    }\n}\n";
        let tree = tsp::to_tree(src, &tsp::from_language(Language::Java));
        let inside_point = tree_sitter::Point { row: 2, column: 0 };

        assert_eq!(
            find_context(src, Some(&tree), inside_point),
            Some("int bar(int x)".to_string())
        );
    }

    #[test]
    fn test_find_context_ruby_singleton_method() {
        let src = "class C\n  def self.foo\n    a()\n  end\nend\n";
        let tree = tsp::to_tree(src, &tsp::from_language(Language::Ruby));
        let inside_point = tree_sitter::Point { row: 2, column: 0 };

        assert_eq!(
            find_context(src, Some(&tree), inside_point),
            Some("def self.foo".to_string())
        );
    }

    #[test]
    fn test_find_context_java_constructor() {
        let src = "class C {\n    C(int x) {\n        a();\n    }\n}\n";
        let tree = tsp::to_tree(src, &tsp::from_language(Language::Java));
        let inside_point = tree_sitter::Point { row: 2, column: 0 };

        assert_eq!(
            find_context(src, Some(&tree), inside_point),
            Some("C(int x)".to_string())
        );
    }

    #[test]
    fn test_find_context_java_compact_constructor() {
        let src = "record P(int x) {\n    P {\n        a();\n    }\n}\n";
        let tree = tsp::to_tree(src, &tsp::from_language(Language::Java));
        let inside_point = tree_sitter::Point { row: 2, column: 0 };

        assert_eq!(
            find_context(src, Some(&tree), inside_point),
            Some("record P(int x)".to_string())
        );
    }

    #[test]
    fn test_find_context_swift_init_and_deinit() {
        let src =
            "class C {\n    init() {\n        a()\n    }\n\n    deinit {\n        b()\n    }\n}\n";
        let tree = tsp::to_tree(src, &tsp::from_language(Language::Swift));
        let inside_point = tree_sitter::Point { row: 2, column: 0 };

        assert_eq!(
            find_context(src, Some(&tree), inside_point),
            Some("init()".to_string())
        );

        let deinit_point = tree_sitter::Point { row: 7, column: 0 };

        assert_eq!(
            find_context(src, Some(&tree), deinit_point),
            Some("deinit".to_string())
        );
    }

    #[test]
    fn test_find_context_csharp_method() {
        let src = "class C {\n    void M() {\n        a();\n    }\n}\n";
        let tree = tsp::to_tree(src, &tsp::from_language(Language::CSharp));
        let inside_point = tree_sitter::Point { row: 2, column: 0 };

        assert_eq!(
            find_context(src, Some(&tree), inside_point),
            Some("void M()".to_string())
        );
    }
    #[test]
    fn test_find_context_js_method() {
        let src = "class Foo {\n  bar(x) {\n    return x;\n  }\n}\n";
        let tree = tsp::to_tree(src, &tsp::from_language(Language::JavaScript));
        let inside_point = tree_sitter::Point { row: 2, column: 0 };

        assert_eq!(
            find_context(src, Some(&tree), inside_point),
            Some("bar(x)".to_string())
        );
    }

    #[test]
    fn test_find_context_js_arrow() {
        let src = "const bar = (x) => {\n  return x;\n};\n";
        let tree = tsp::to_tree(src, &tsp::from_language(Language::JavaScript));
        let inside_point = tree_sitter::Point { row: 1, column: 0 };

        assert_eq!(
            find_context(src, Some(&tree), inside_point),
            Some("const bar = (x) =>".to_string())
        );
    }

    #[test]
    fn test_find_context_go_method() {
        let src = "package main\n\nfunc (t *T) Bar(x int) int {\n\treturn x\n}\n";
        let tree = tsp::to_tree(src, &tsp::from_language(Language::Go));
        let inside_point = tree_sitter::Point { row: 3, column: 0 };

        assert_eq!(
            find_context(src, Some(&tree), inside_point),
            Some("func (t *T) Bar(x int) int".to_string())
        );
    }

    #[test]
    fn test_find_context_zig_struct() {
        let src = "const First = struct {\n    a1: u32,\n    a2: u32,\n};\nconst Second = struct {\n    b1: u32,\n    b2: u32,\n    b3: u32,\n    b4: u32,\n};\n";
        let tree = tsp::to_tree(src, &tsp::from_language(Language::Zig));

        assert_eq!(
            find_context(src, Some(&tree), tree_sitter::Point { row: 2, column: 0 },),
            Some("const First".to_string())
        );
        assert_eq!(
            find_context(src, Some(&tree), tree_sitter::Point { row: 7, column: 0 },),
            Some("const Second".to_string())
        );
    }

    #[test]
    fn test_find_context_haskell_class() {
        let src = "class Foo a where\n  a1 :: a -> a\n  a2 :: a -> a\n  a3 :: a -> a\n";
        let tree = tsp::to_tree(src, &tsp::from_language(Language::Haskell));
        let inside_point = tree_sitter::Point { row: 2, column: 0 };

        assert_eq!(
            find_context(src, Some(&tree), inside_point),
            Some("class Foo a where".to_string())
        );
    }

    #[test]
    fn test_find_context_interface() {
        let src = "interface I {\n    void m();\n}\n";
        let tree = tsp::to_tree(src, &tsp::from_language(Language::Java));
        let inside_point = tree_sitter::Point { row: 1, column: 0 };

        assert_eq!(
            find_context(src, Some(&tree), inside_point),
            Some("interface I".to_string())
        );
    }

    #[test]
    fn test_find_context_protocol() {
        let src = "protocol Greeter {\n    func greet()\n}\n";
        let tree = tsp::to_tree(src, &tsp::from_language(Language::Swift));
        let inside_point = tree_sitter::Point { row: 2, column: 0 };

        assert_eq!(
            find_context(src, Some(&tree), inside_point),
            Some("protocol Greeter".to_string())
        );
    }

    #[test]
    fn test_find_context_record() {
        let src = "record P(int x) {\n    private int y;\n    void m() {\n        a();\n    }\n}\n";
        let tree = tsp::to_tree(src, &tsp::from_language(Language::Java));
        let inside_point = tree_sitter::Point { row: 1, column: 0 };

        assert_eq!(
            find_context(src, Some(&tree), inside_point),
            Some("record P(int x)".to_string())
        );
    }

    #[test]
    fn test_find_context_java_enum_constant() {
        let src = "enum E {\n    A {\n        void m() {\n            a();\n        }\n    },\n    B;\n}\n";
        let tree = tsp::to_tree(src, &tsp::from_language(Language::Java));
        let inside_point = tree_sitter::Point { row: 5, column: 0 };

        assert_eq!(
            find_context(src, Some(&tree), inside_point),
            Some("enum E".to_string())
        );
    }

    #[test]
    fn test_find_context_enum() {
        let src = "enum E {\n    A,\n    B,\n}\n";
        let tree = tsp::to_tree(src, &tsp::from_language(Language::Rust));
        let inside_point = tree_sitter::Point { row: 2, column: 0 };

        assert_eq!(
            find_context(src, Some(&tree), inside_point),
            Some("enum E".to_string())
        );
    }

    #[test]
    fn test_find_context_trait() {
        let src = "trait T {\n    type A;\n    fn m() {\n        a();\n    }\n}\n";
        let tree = tsp::to_tree(src, &tsp::from_language(Language::Rust));
        let inside_point = tree_sitter::Point { row: 1, column: 0 };

        assert_eq!(
            find_context(src, Some(&tree), inside_point),
            Some("trait T".to_string())
        );
    }

    #[test]
    fn test_find_context_abstract_class() {
        let src = "abstract class C {\n    x = 1;\n    m() {\n        a();\n    }\n}\n";
        let tree = tsp::to_tree(src, &tsp::from_language(Language::TypeScript));
        let inside_point = tree_sitter::Point { row: 1, column: 0 };

        assert_eq!(
            find_context(src, Some(&tree), inside_point),
            Some("abstract class C".to_string())
        );
    }

    #[test]
    fn test_find_context_cpp_namespace() {
        let src = "namespace outer {\nint x = 0;\n}\n";
        let tree = tsp::to_tree(src, &tsp::from_language(Language::CPlusPlus));
        let inside_point = tree_sitter::Point { row: 1, column: 0 };

        assert_eq!(
            find_context(src, Some(&tree), inside_point),
            Some("namespace outer".to_string())
        );

        let nested_src = "namespace a::b {\nint x = 0;\n}\n";
        let nested_tree = tsp::to_tree(nested_src, &tsp::from_language(Language::CPlusPlus));

        assert_eq!(
            find_context(nested_src, Some(&nested_tree), inside_point),
            Some("namespace a::b".to_string())
        );
    }

    #[test]
    fn test_find_context_cpp_namespace_keeps_the_function() {
        let src = "namespace outer {\nvoid f() {\n    a();\n}\n}\n";
        let tree = tsp::to_tree(src, &tsp::from_language(Language::CPlusPlus));
        let inside_point = tree_sitter::Point { row: 2, column: 0 };

        assert_eq!(
            find_context(src, Some(&tree), inside_point),
            Some("void f()".to_string())
        );
    }

    #[test]
    fn test_find_context_for_hunk() {
        let lhs_src = "int foo(int x) {\n  return x;\n}\n";
        let rhs_src = "int foo(long x) {\n  return x;\n}\n";
        let lhs_tree = tsp::to_tree(lhs_src, &tsp::from_language(Language::C));
        let rhs_tree = tsp::to_tree(rhs_src, &tsp::from_language(Language::C));

        // The signatures differ but are similar, so their diff is shown.
        assert_eq!(
            for_hunk(
                lhs_src,
                rhs_src,
                Some(&lhs_tree),
                Some(&rhs_tree),
                Some(1.into()),
                Some(1.into()),
            ),
            Some(HunkContext::Changed {
                lhs: "int foo(int x)".to_string(),
                rhs: "int foo(long x)".to_string(),
            })
        );

        // With the same function on both sides, the signature is shown.
        assert_eq!(
            for_hunk(
                lhs_src,
                lhs_src,
                Some(&lhs_tree),
                Some(&lhs_tree),
                Some(1.into()),
                Some(1.into()),
            ),
            Some(HunkContext::Same("int foo(int x)".to_string()))
        );
    }

    #[test]
    fn test_find_context_for_hunk_rename() {
        let lhs_src = "int foo(int x) {\n  return x;\n}\n";
        let rhs_src = "int bar(int x) {\n  return x;\n}\n";
        let lhs_tree = tsp::to_tree(lhs_src, &tsp::from_language(Language::C));
        let rhs_tree = tsp::to_tree(rhs_src, &tsp::from_language(Language::C));

        assert_eq!(
            for_hunk(
                lhs_src,
                rhs_src,
                Some(&lhs_tree),
                Some(&rhs_tree),
                Some(1.into()),
                Some(1.into()),
            ),
            Some(HunkContext::Changed {
                lhs: "int foo(int x)".to_string(),
                rhs: "int bar(int x)".to_string(),
            })
        );
    }

    #[test]
    fn test_find_context_for_hunk_skips_dissimilar_signatures() {
        let lhs_src = "int foo(int x) {\n  return x;\n}\n";
        let rhs_src = "void bar(char *name, double value, long count) {\n  return;\n}\n";
        let lhs_tree = tsp::to_tree(lhs_src, &tsp::from_language(Language::C));
        let rhs_tree = tsp::to_tree(rhs_src, &tsp::from_language(Language::C));

        assert_eq!(
            for_hunk(
                lhs_src,
                rhs_src,
                Some(&lhs_tree),
                Some(&rhs_tree),
                Some(1.into()),
                Some(1.into()),
            ),
            None
        );
    }

    #[test]
    fn test_signature_diff_rename() {
        assert_eq!(
            signature_diff("int foo(int x)", "int bar(int x)"),
            "foo -> bar"
        );
    }

    #[test]
    fn test_signature_diff_added_parameter() {
        assert_eq!(
            signature_diff(
                "static bool f(struct stmt *stmt)",
                "static bool f(struct stmt *stmt, struct region *region)"
            ),
            "stmt) -> stmt, struct region *region)"
        );
    }

    #[test]
    fn test_signature_segments_rename() {
        assert_eq!(
            signature_segments("int foo(int x)", "int bar(int x)"),
            vec![
                SignatureSegment {
                    text: "int".to_string(),
                    change: SignatureChange::Equal,
                },
                SignatureSegment {
                    text: " foo".to_string(),
                    change: SignatureChange::Removed,
                },
                SignatureSegment {
                    text: " bar".to_string(),
                    change: SignatureChange::Added,
                },
                SignatureSegment {
                    text: "(int x)".to_string(),
                    change: SignatureChange::Equal,
                },
            ]
        );
    }

    #[test]
    fn test_signature_segments_added_parameter() {
        assert_eq!(
            signature_segments(
                "static bool f(struct stmt *stmt)",
                "static bool f(struct stmt *stmt, struct region *region)"
            ),
            vec![
                SignatureSegment {
                    text: "static bool f(struct stmt *stmt".to_string(),
                    change: SignatureChange::Equal,
                },
                SignatureSegment {
                    text: ", struct region *region".to_string(),
                    change: SignatureChange::Added,
                },
                SignatureSegment {
                    text: ")".to_string(),
                    change: SignatureChange::Equal,
                },
            ]
        );
    }

    #[test]
    fn test_find_context_variable_initializers() {
        let cases = [
            (
                "const char *const names[] = {\n\t[A] = \"a\",\n};\n",
                Language::C,
                1,
                "const char *const names[]",
            ),
            (
                "int f(void) {\n\tint values[] = {\n\t\t1,\n\t};\n\treturn 0;\n}\n",
                Language::C,
                2,
                "int values[]",
            ),
            (
                "const values = {\n  a: 1,\n};\n",
                Language::JavaScript,
                1,
                "const values",
            ),
            (
                "const values: number[] = [\n  1,\n];\n",
                Language::TypeScript,
                1,
                "const values: number[]",
            ),
            ("local t = {\n  a = 1,\n}\n", Language::Lua, 1, "local t"),
            ("t = {\n  a = 1,\n}\n", Language::Lua, 1, "t"),
            (
                "package main\n\nvar values = map[string]int{\n\t\"a\": 1,\n}\n",
                Language::Go,
                3,
                "var values",
            ),
            (
                "package main\n\nfunc main() {\n\tvalues := []int{\n\t\t1,\n\t}\n\t_ = values\n}\n",
                Language::Go,
                4,
                "values",
            ),
            (
                "values = {\n    \"a\": 1,\n}\n",
                Language::Python,
                1,
                "values",
            ),
            ("values = {\n  a: 1,\n}\n", Language::Ruby, 1, "values"),
            (
                "static VALUES: [i32; 1] = [\n    1,\n];\n",
                Language::Rust,
                1,
                "static VALUES: [i32; 1]",
            ),
            (
                "fn main() {\n    let values = [\n        1,\n    ];\n}\n",
                Language::Rust,
                2,
                "let values",
            ),
            (
                "class C {\n    void M() {\n        var values = new[] {\n            1,\n        };\n    }\n}\n",
                Language::CSharp,
                3,
                "var values",
            ),
            (
                "class C {\n    void m() {\n        int[] values = {\n            1,\n        };\n    }\n}\n",
                Language::Java,
                3,
                "int[] values",
            ),
            (
                "<?php\n$values = [\n    1,\n];\n",
                Language::Php,
                2,
                "$values",
            ),
            (
                "fun main() {\n    val values = listOf(\n        1,\n    )\n}\n",
                Language::Kotlin,
                2,
                "val values",
            ),
            ("let values = [\n    1,\n]\n", Language::Swift, 1, "let values"),
        ];
        for (src, language, row, expected) in cases {
            assert_eq!(
                context_at(src, language, row),
                Some(expected.to_string()),
                "{language:?}: {src}"
            );
        }
    }

    #[test]
    fn test_find_context_variable_initializer_on_declaration_line() {
        let src = "const int values[] = {\n\t1,\n};\n";
        assert_eq!(context_at(src, Language::C, 0), None);
    }

    #[test]
    fn test_find_context_variable_initializers_more_shapes() {
        let cases = [
            // C++: an in-class field initializer shows the field.
            (
                "class C {\n  int x = [] {\n    a();\n    return 1;\n  }();\n};\n",
                Language::CPlusPlus,
                3,
                "int x",
            ),
            // Zig: a local binding shows the name.
            (
                "pub fn f() void {\n    const x = [_]i32{\n        1,\n        2,\n    };\n}\n",
                Language::Zig,
                3,
                "const x",
            ),
            // Scala: a value definition shows the name.
            ("val r = List(\n  1,\n  2\n)\n", Language::Scala, 2, "val r"),
            // Haskell: a binding shows the name.
            (
                "module M where\nxs = [\n  1,\n  2\n]\n",
                Language::Haskell,
                3,
                "xs",
            ),
            // OCaml: a binding shows the name.
            ("let f = fun x ->\n  x + 1\n", Language::OCaml, 1, "let f"),
            // Kotlin and Swift: a plain assignment shows the target.
            (
                "fun f() {\n    var x = 0\n    x = listOf(\n        1,\n        2,\n    )\n}\n",
                Language::Kotlin,
                4,
                "x",
            ),
            (
                "func f() {\n    var x = 0\n    x = [\n        1,\n        2\n    ]\n}\n",
                Language::Swift,
                4,
                "x",
            ),
        ];
        for (src, language, row, expected) in cases {
            assert_eq!(
                context_at(src, language, row),
                Some(expected.to_string()),
                "{language:?}: {src}"
            );
        }
    }

    #[test]
    fn test_find_context_class_field_values() {
        let cases = [
            (
                "class C {\n  f = [\n    1,\n    2,\n  ];\n}\n",
                Language::JavaScript,
                2,
                "f",
            ),
            (
                "class C {\n  f = [\n    1,\n    2,\n  ];\n}\n",
                Language::TypeScript,
                2,
                "f",
            ),
            // A function initializer keeps the declaration that names it.
            (
                "class C {\n  f = function() {\n    g();\n  };\n}\n",
                Language::JavaScript,
                2,
                "f = function()",
            ),
        ];
        for (src, language, row, expected) in cases {
            assert_eq!(
                context_at(src, language, row),
                Some(expected.to_string()),
                "{language:?}: {src}"
            );
        }
    }

    #[test]
    fn test_find_context_variable_initializers_multi_declarator() {
        let cases = [
            // The declarator alone: the type is shared, so it is not part of
            // the initializer the hunk sits in.
            ("int a = 1, b[] = {\n\t2,\n};\n", Language::C, 1, "b[]"),
            (
                "const a = 1, f = [\n  2,\n];\n",
                Language::JavaScript,
                1,
                "f",
            ),
            (
                "class C {\n  void m() {\n    int a = 1, b[] = {\n      2,\n    };\n  }\n}\n",
                Language::Java,
                3,
                "b[]",
            ),
        ];
        for (src, language, row, expected) in cases {
            assert_eq!(
                context_at(src, language, row),
                Some(expected.to_string()),
                "{language:?}: {src}"
            );
        }
        // A function initializer keeps the naming rule: with two declarators
        // the rule refuses, so the language name is kept.
        let src = "const a = 1, f = () => {\n  g();\n};\n";
        assert_eq!(context_at(src, Language::JavaScript, 1), None);
    }

    #[test]
    fn test_signature_similarity_at_the_floor() {
        // Four tokens against two: exactly MIN_SIGNATURE_SIMILARITY, which
        // for_hunk keeps.
        assert_eq!(signature_similarity("a b c d", "a b"), 0.5);
    }

    #[test]
    fn test_signature_segments_type_change() {
        assert_eq!(
            signature_segments("int foo(int x)", "int foo(long x)"),
            vec![
                SignatureSegment {
                    text: "int foo(".to_string(),
                    change: SignatureChange::Equal,
                },
                SignatureSegment {
                    text: "int".to_string(),
                    change: SignatureChange::Removed,
                },
                SignatureSegment {
                    text: " long".to_string(),
                    change: SignatureChange::Added,
                },
                SignatureSegment {
                    text: " x)".to_string(),
                    change: SignatureChange::Equal,
                },
            ]
        );
    }

    #[test]
    fn test_find_context_for_hunk_in_struct() {
        let lhs_src = "struct point {\n  int x;\n};\n";
        let rhs_src = "struct point {\n  int x;\n  int y;\n};\n";
        let lhs_tree = tsp::to_tree(lhs_src, &tsp::from_language(Language::C));
        let rhs_tree = tsp::to_tree(rhs_src, &tsp::from_language(Language::C));

        // The struct signatures match, so the field change keeps the
        // containing struct as the context.
        assert_eq!(
            for_hunk(
                lhs_src,
                rhs_src,
                Some(&lhs_tree),
                Some(&rhs_tree),
                Some(1.into()),
                Some(1.into()),
            ),
            Some(HunkContext::Same("struct point".to_string()))
        );
    }

    #[test]
    fn test_find_context_without_trees() {
        assert_eq!(
            for_hunk("x", "y", None, None, Some(0.into()), Some(0.into())),
            None
        );
    }

    fn context_at(src: &str, language: Language, row: usize) -> Option<String> {
        let tree = tsp::to_tree(src, &tsp::from_language(language));
        find_context(src, Some(&tree), tree_sitter::Point { row, column: 0 })
    }

    #[test]
    fn test_find_context_lua_assigned_function() {
        let src = "local fn = function(x)\n  return x\nend\n";
        assert_eq!(
            context_at(src, Language::Lua, 1),
            Some("local fn = function(x)".to_string())
        );
    }

    #[test]
    fn test_find_context_lua_assigned_function_global() {
        let src = "fn = function(x)\n  return x\nend\n";
        assert_eq!(
            context_at(src, Language::Lua, 1),
            Some("fn = function(x)".to_string())
        );
    }

    #[test]
    fn test_find_context_lua_assigned_function_field() {
        let src = "t.fn = function(x)\n  return x\nend\n";
        assert_eq!(
            context_at(src, Language::Lua, 1),
            Some("t.fn = function(x)".to_string())
        );
    }

    #[test]
    fn test_find_context_lua_assigned_function_skips_multi_value() {
        let src = "local a, fn = 1, function(x)\n  return x\nend\n";
        assert_eq!(context_at(src, Language::Lua, 1), None);
    }

    #[test]
    fn test_find_context_js_assigned_function_expression() {
        let src = "const fn = function(x) {\n  return x;\n};\n";
        assert_eq!(
            context_at(src, Language::JavaScript, 1),
            Some("const fn = function(x)".to_string())
        );
    }

    #[test]
    fn test_find_context_typescript_assigned_function() {
        let src = "const fn: (x: number) => number = (x) => {\n  return x;\n};\n";
        assert_eq!(
            context_at(src, Language::TypeScript, 1),
            Some("const fn: (x: number) => number = (x) =>".to_string())
        );
    }

    #[test]
    fn test_find_context_js_assigned_function_assignment() {
        let src = "fn = (x) => {\n  return x;\n};\n";
        assert_eq!(
            context_at(src, Language::JavaScript, 1),
            Some("fn = (x) =>".to_string())
        );
    }

    #[test]
    fn test_find_context_js_assigned_function_skips_multi_declarator() {
        let src = "const a = 1, fn = (x) => {\n  return x;\n};\n";
        assert_eq!(context_at(src, Language::JavaScript, 1), None);
    }

    #[test]
    fn test_find_context_go_assigned_function_short_declaration() {
        let src =
            "package main\n\nfunc main() {\n\tfn := func(x int) int {\n\t\treturn x\n\t}\n}\n";
        assert_eq!(
            context_at(src, Language::Go, 4),
            Some("fn := func(x int) int".to_string())
        );
    }

    #[test]
    fn test_find_context_go_assigned_function_var_declaration() {
        let src = "package main\n\nvar fn = func(x int) int {\n\treturn x\n}\n";
        assert_eq!(
            context_at(src, Language::Go, 3),
            Some("var fn = func(x int) int".to_string())
        );
    }

    #[test]
    fn test_find_context_go_assigned_function_grouped_var_declaration() {
        let src = "package main\n\nvar (\n\tfn = func(x int) int {\n\t\treturn x\n\t}\n)\n";
        assert_eq!(
            context_at(src, Language::Go, 4),
            Some("fn = func(x int) int".to_string())
        );
    }

    #[test]
    fn test_find_context_go_grouped_var_values() {
        let cases = [
            (
                "package main\n\nvar (\n\tt = map[string]int{\n\t\t\"a\": 1,\n\t}\n)\n",
                4,
                "t",
            ),
            (
                "package main\n\nvar (\n\ta = 1\n\tt = map[string]int{\n\t\t\"a\": 1,\n\t}\n)\n",
                5,
                "t",
            ),
            // A spec without a value names nothing.
            ("package main\n\nvar (\n\tu int\n)\n", 3, ""),
        ];
        for (src, row, expected) in cases {
            let expected = (!expected.is_empty()).then(|| expected.to_string());
            assert_eq!(
                context_at(src, Language::Go, row),
                expected,
                "row {row}: {src}"
            );
        }
    }

    #[test]
    fn test_find_context_go_assigned_function_skips_multi_value() {
        let src =
            "package main\n\nfunc main() {\n\ta, fn := 1, func() int {\n\t\treturn 1\n\t}\n\t_, _ = a, fn\n}\n";
        assert_eq!(
            context_at(src, Language::Go, 4),
            Some("func main()".to_string())
        );
    }

    #[test]
    fn test_find_context_rust_assigned_closure() {
        let src = "fn main() {\n    let fn_ = |x: i32| {\n        x\n    };\n}\n";
        assert_eq!(
            context_at(src, Language::Rust, 2),
            Some("let fn_ = |x: i32|".to_string())
        );
    }

    #[test]
    fn test_find_context_rust_assigned_mutable_closure() {
        let src = "fn main() {\n    let mut f = |x: i32| {\n        x\n    };\n}\n";
        assert_eq!(
            context_at(src, Language::Rust, 2),
            Some("let mut f = |x: i32|".to_string())
        );
    }

    #[test]
    fn test_find_context_rust_bare_closure_keeps_outer_function() {
        let src =
            "fn main() {\n    let v = vec![1];\n    v.iter().map(|x| {\n        x\n    });\n}\n";
        assert_eq!(
            context_at(src, Language::Rust, 3),
            Some("v.iter().map(|x|".to_string())
        );
    }

    #[test]
    fn test_find_context_rust_method_callback() {
        let src =
            "impl S {\n    fn process(&self) {\n        v.iter().map(|x| {\n            x * 2\n        });\n    }\n}\n";
        assert_eq!(
            context_at(src, Language::Rust, 3),
            Some("v.iter().map(|x|".to_string())
        );
    }

    #[test]
    fn test_find_context_rust_unnamed_closure_keeps_outer_function() {
        let src = "fn main() {\n    (|| {\n        1\n    });\n}\n";
        assert_eq!(
            context_at(src, Language::Rust, 2),
            Some("fn main()".to_string())
        );
    }

    #[test]
    fn test_find_context_python_assigned_lambda() {
        let src = "fn = lambda x: (\n    x\n)\n";
        assert_eq!(
            context_at(src, Language::Python, 1),
            Some("fn = lambda x:".to_string())
        );
    }

    #[test]
    fn test_find_context_ruby_assigned_lambda() {
        let src = "fn = ->(x) {\n  x\n}\n";
        assert_eq!(
            context_at(src, Language::Ruby, 1),
            Some("fn = ->(x)".to_string())
        );
    }

    #[test]
    fn test_find_context_csharp_assigned_lambda() {
        let src = "class C {\n    void M() {\n        Func<int, int> fn = (x) => {\n            return x;\n        };\n    }\n}\n";
        assert_eq!(
            context_at(src, Language::CSharp, 3),
            Some("Func<int, int> fn = (x) =>".to_string())
        );
    }

    #[test]
    fn test_find_context_cpp_assigned_lambda() {
        let src = "int main() {\n    auto fn = [](int x) {\n        return x;\n    };\n}\n";
        assert_eq!(
            context_at(src, Language::CPlusPlus, 2),
            Some("auto fn = [](int x)".to_string())
        );
    }

    #[test]
    fn test_find_context_java_assigned_lambda() {
        let src = "class C {\n    void m() {\n        java.util.function.IntUnaryOperator fn = x -> {\n            return x;\n        };\n    }\n}\n";
        assert_eq!(
            context_at(src, Language::Java, 3),
            Some("java.util.function.IntUnaryOperator fn = x ->".to_string())
        );
    }

    #[test]
    fn test_find_context_kotlin_assigned_lambda() {
        let src = "fun main() {\n    val fn = { x: Int ->\n        x\n    }\n}\n";
        assert_eq!(
            context_at(src, Language::Kotlin, 2),
            Some("val fn = { x: Int ->".to_string())
        );
    }

    #[test]
    fn test_find_context_swift_assigned_lambda() {
        let src = "let fn = { (x: Int) -> Int in\n    x\n}\n";
        assert_eq!(
            context_at(src, Language::Swift, 1),
            Some("let fn = { (x: Int) -> Int in".to_string())
        );
    }

    #[test]
    fn test_find_context_php_assigned_function() {
        let src = "<?php\n$fn = function ($x) {\n    return $x;\n};\n";
        assert_eq!(
            context_at(src, Language::Php, 2),
            Some("$fn = function ($x)".to_string())
        );
    }

    #[test]
    fn test_find_context_lua_callback() {
        let src = "g.before_test(\"whatever\", function(x)\n  return x\nend)\n";
        assert_eq!(
            context_at(src, Language::Lua, 1),
            Some("g.before_test(\"whatever\", function(x)".to_string())
        );
    }

    #[test]
    fn test_find_context_lua_callback_skips_two_callbacks() {
        let src = "g.run(function(x)\n  return x\nend, function(y)\n  return y\nend)\n";
        assert_eq!(context_at(src, Language::Lua, 1), None);
    }

    #[test]
    fn test_find_context_lua_callback_uses_inner_call() {
        let src = "g.outer(g.inner(function(x)\n  return x\nend))\n";
        assert_eq!(
            context_at(src, Language::Lua, 1),
            Some("g.inner(function(x)".to_string())
        );
    }

    #[test]
    fn test_find_context_js_callback() {
        let src = "apply(\"x\", (a) => {\n  return a;\n});\n";
        assert_eq!(
            context_at(src, Language::JavaScript, 1),
            Some("apply(\"x\", (a) =>".to_string())
        );
    }

    #[test]
    fn test_find_context_js_callback_function_expression() {
        let src = "apply(\"x\", function(a) {\n  return a;\n});\n";
        assert_eq!(
            context_at(src, Language::JavaScript, 1),
            Some("apply(\"x\", function(a)".to_string())
        );
    }

    #[test]
    fn test_find_context_js_callback_skips_two_callbacks() {
        let src = "apply((a) => {\n  return a;\n}, (b) => {\n  return b;\n});\n";
        assert_eq!(context_at(src, Language::JavaScript, 1), None);
    }

    #[test]
    fn test_find_context_go_callback() {
        let src = "package main\n\nfunc main() {\n\tapply(\"x\", func(a int) int {\n\t\treturn a\n\t})\n}\n";
        assert_eq!(
            context_at(src, Language::Go, 4),
            Some("apply(\"x\", func(a int) int".to_string())
        );
    }

    #[test]
    fn test_find_context_rust_callback() {
        let src = "fn main() {\n    apply(\"x\", |a: i32| {\n        a\n    });\n}\n";
        assert_eq!(
            context_at(src, Language::Rust, 2),
            Some("apply(\"x\", |a: i32|".to_string())
        );
    }

    #[test]
    fn test_find_context_rust_callback_skips_two_closures() {
        let src = "fn main() {\n    apply(|| {\n        1\n    }, || {\n        2\n    });\n}\n";
        assert_eq!(
            context_at(src, Language::Rust, 2),
            Some("fn main()".to_string())
        );
    }

    #[test]
    fn test_find_context_python_callback() {
        let src = "apply(\"x\", lambda a: (\n    a\n))\n";
        assert_eq!(
            context_at(src, Language::Python, 1),
            Some("apply(\"x\", lambda a:".to_string())
        );
    }

    #[test]
    fn test_find_context_ruby_callback() {
        let src = "apply(\"x\", ->(a) {\n  a\n})\n";
        assert_eq!(
            context_at(src, Language::Ruby, 1),
            Some("apply(\"x\", ->(a)".to_string())
        );
    }

    #[test]
    fn test_find_context_csharp_callback() {
        let src = "class C {\n    void M() {\n        Apply(\"x\", (a) => {\n            return a;\n        });\n    }\n}\n";
        assert_eq!(
            context_at(src, Language::CSharp, 3),
            Some("Apply(\"x\", (a) =>".to_string())
        );
    }

    #[test]
    fn test_find_context_cpp_callback() {
        let src = "int main() {\n    apply(\"x\", [](int a) {\n        return a;\n    });\n}\n";
        assert_eq!(
            context_at(src, Language::CPlusPlus, 2),
            Some("apply(\"x\", [](int a)".to_string())
        );
    }

    #[test]
    fn test_find_context_java_callback() {
        let src = "class C {\n    void m() {\n        apply(\"x\", a -> {\n            return a;\n        });\n    }\n}\n";
        assert_eq!(
            context_at(src, Language::Java, 3),
            Some("apply(\"x\", a ->".to_string())
        );
    }

    #[test]
    fn test_find_context_kotlin_callback() {
        let src = "fun main() {\n    apply(\"x\", { a: Int ->\n        a\n    })\n}\n";
        assert_eq!(
            context_at(src, Language::Kotlin, 2),
            Some("apply(\"x\", { a: Int ->".to_string())
        );
    }

    #[test]
    fn test_find_context_kotlin_trailing_lambda() {
        let src = "fun main() {\n    list.map { a ->\n        a\n    }\n}\n";
        assert_eq!(
            context_at(src, Language::Kotlin, 2),
            Some("list.map { a ->".to_string())
        );
    }

    #[test]
    fn test_find_context_swift_callback() {
        let src = "apply(\"x\", { (a: Int) -> Int in\n    a\n})\n";
        assert_eq!(
            context_at(src, Language::Swift, 1),
            Some("apply(\"x\", { (a: Int) -> Int in".to_string())
        );
    }

    #[test]
    fn test_find_context_php_callback() {
        let src = "<?php\napply(\"x\", function ($a) {\n    return $a;\n});\n";
        assert_eq!(
            context_at(src, Language::Php, 2),
            Some("apply(\"x\", function ($a)".to_string())
        );
    }
    #[test]
    fn test_find_context_bare_anonymous_functions_keep_enclosing_context() {
        let cases = [
            (
                "function outer() {\n  return (x) => {\n    return x;\n  };\n}\n",
                Language::JavaScript,
                2,
                Some("function outer()"),
            ),
            (
                "function outer() {\n  return cond ? (x) => {\n    return x;\n  } : null;\n}\n",
                Language::JavaScript,
                2,
                Some("function outer()"),
            ),
            (
                "const handlers = [(x) => {\n  return x;\n}];\n",
                Language::JavaScript,
                1,
                Some("const handlers"),
            ),
            (
                "local t = { fn = function(x)\n  return x\nend }\n",
                Language::Lua,
                1,
                Some("fn = function(x)"),
            ),
            (
                "const obj = { handler: (x) => {\n  return x;\n} };\n",
                Language::JavaScript,
                1,
                Some("handler: (x) =>"),
            ),
            (
                "class C {\n  f = (x) => {\n    return x;\n  };\n}\n",
                Language::JavaScript,
                2,
                Some("f = (x) =>"),
            ),
            (
                "const C = () => <div onClick={() => {\n  return 1;\n}} />;\n",
                Language::JavascriptJsx,
                1,
                Some("onClick={() =>"),
            ),
            (
                "function outer() {\n  (function(x) {\n    return x;\n  })(1);\n}\n",
                Language::JavaScript,
                2,
                Some("function outer()"),
            ),
            (
                "((x) => {\n  return x;\n});\n",
                Language::JavaScript,
                1,
                None,
            ),
        ];
        for (src, language, row, expected) in cases {
            assert_eq!(
                context_at(src, language, row),
                expected.map(|value| value.to_string()),
                "{language:?}: {src}"
            );
        }
    }

    #[test]
    fn test_find_context_anonymous_function_default_parameter() {
        let cases = [
            (
                "function outer(cb = () => {\n  return 1;\n}) {}\n",
                Language::JavaScript,
                1,
                "cb = () =>",
            ),
            (
                "def f(cb = lambda x: (\n    x\n)):\n    pass\n",
                Language::Python,
                1,
                "cb = lambda x:",
            ),
            (
                "fun register(cb: () -> Unit = {\n    a()\n    b()\n}) {\n    cb()\n}\n",
                Language::Kotlin,
                2,
                "(cb: () -> Unit = {",
            ),
            (
                "func register(cb: () -> Void = {\n    a()\n}) {\n    cb()\n}\n",
                Language::Swift,
                2,
                "func register(cb: () -> Void = {",
            ),
        ];
        for (src, language, row, expected) in cases {
            assert_eq!(
                context_at(src, language, row),
                Some(expected.to_string()),
                "{language:?}: {src}"
            );
        }
    }

    #[test]
    fn test_find_context_elixir_binding() {
        let cases = [
            (
                "defmodule M do\n  @handler = fn x ->\n    a()\n    x\n  end\nend\n",
                Language::Elixir,
                3,
                "@handler = fn x ->",
            ),
            (
                "def init(state) do\n  state.handler = fn x ->\n    a()\n    x\n  end\nend\n",
                Language::Elixir,
                3,
                "state.handler = fn x ->",
            ),
            (
                "defmodule M do\n  f = fn\n    x ->\n      a()\n      x\n    y -> y\n  end\nend\n",
                Language::Elixir,
                4,
                "f = fn x ->",
            ),
            (
                "defmodule M do\n  f = fn\n    x ->\n      a()\n      x\n    y -> y\n  end\nend\n",
                Language::Elixir,
                2,
                "f = fn x ->",
            ),
            (
                "defmodule M do\n  f = fn\n    x -> x\n    y ->\n      a()\n      b()\n  end\nend\n",
                Language::Elixir,
                5,
                "f = fn y ->",
            ),
        ];
        for (src, language, row, expected) in cases {
            assert_eq!(
                context_at(src, language, row),
                Some(expected.to_string()),
                "{language:?}: {src}"
            );
        }
    }

    #[test]
    fn test_find_context_elixir_plain_binding() {
        let cases = [
            (
                "header = 1\nx = [\n  1,\n  3\n]\n",
                Language::Elixir,
                2,
                "x",
            ),
            // The right side keeps the binding name whatever holds the hunk:
            // `x = other ++ [...]` reads as one assignment.
            ("x = other ++ [\n  1,\n]\n", Language::Elixir, 1, "x"),
        ];
        for (src, language, row, expected) in cases {
            assert_eq!(
                context_at(src, language, row),
                Some(expected.to_string()),
                "{language:?}: {src}"
            );
        }
        // The left side is a plain binding: a field or attribute access is
        // no plain binding, so the enclosing definition is kept, and a
        // compound assignment is no binding at all.
        let src = "def init(state) do\n  state.fn = [\n    1,\n  ]\nend\n";
        assert_eq!(
            context_at(src, Language::Elixir, 2),
            Some("def init(state) do".to_string())
        );
        let src = "x <- [\n  1,\n]\n";
        assert_eq!(context_at(src, Language::Elixir, 1), None);
    }

    #[test]
    fn test_find_context_plain_assignment() {
        let cases = [
            (
                "int x;\nvoid f(void) {\n    x = foo(\n        1,\n    );\n}\n",
                Language::C,
                3,
                "x",
            ),
            (
                "int x;\nvoid f() {\n    x = foo(\n        1,\n    );\n}\n",
                Language::CPlusPlus,
                3,
                "x",
            ),
            (
                "fn main() {\n    let mut x = 0;\n    x = foo(\n        1,\n    );\n}\n",
                Language::Rust,
                3,
                "x",
            ),
            (
                "class C {\n    int x;\n    void m() {\n        x = foo(\n            1,\n        );\n    }\n}\n",
                Language::Java,
                4,
                "x",
            ),
            (
                "class C {\n    int x;\n    void M() {\n        x = foo(\n            1,\n        );\n    }\n}\n",
                Language::CSharp,
                4,
                "x",
            ),
            (
                "package main\n\nfunc main() {\n\tvar x []int\n\tx = []int{\n\t\t1,\n\t}\n}\n",
                Language::Go,
                5,
                "x",
            ),
        ];
        for (src, language, row, expected) in cases {
            assert_eq!(
                context_at(src, language, row),
                Some(expected.to_string()),
                "{language:?}: {src}"
            );
        }
    }

    #[test]
    fn test_find_context_anonymous_class() {
        let cases = [
            (
                "class C {\n    void m() {\n        new Runnable() {\n            {\n                x();\n            }\n        };\n    }\n}\n",
                Language::Java,
                4,
                "new Runnable()",
            ),
            (
                "class C {\n    void M() {\n        var x = new Foo {\n            A = 1,\n            B = 2,\n        };\n    }\n}\n",
                Language::CSharp,
                4,
                "new Foo",
            ),
            (
                "val x = object : Runnable {\n  override fun run() {\n    a()\n  }\n}\n",
                Language::Kotlin,
                1,
                "object : Runnable",
            ),
        ];
        for (src, language, row, expected) in cases {
            assert_eq!(
                context_at(src, language, row),
                Some(expected.to_string()),
                "{language:?}: {src}"
            );
        }
    }

    #[test]
    fn test_find_context_grammars_without_body_fields() {
        let cases = [
            (
                "function f(x)\n    a\n    return x + 1\nend\n",
                Language::Julia,
                2,
                "function f(x)",
            ),
            (
                "(defun f (x)\n  a\n  (+ x 1))\n",
                Language::EmacsLisp,
                2,
                "(defun f (x)",
            ),
            (
                "(defun f (x)\n  \"doc\"\n  a\n  (+ x 1))\n",
                Language::EmacsLisp,
                3,
                "(defun f (x)",
            ),
            (
                "function f\n    echo a\n    echo b\nend\n",
                Language::Fish,
                2,
                "function f",
            ),
            (
                "function f --description 'x'\n    echo a\n    echo b\nend\n",
                Language::Fish,
                3,
                "function f --description 'x'",
            ),
        ];
        for (src, language, row, expected) in cases {
            assert_eq!(
                context_at(src, language, row),
                Some(expected.to_string()),
                "{language:?}: {src}"
            );
        }
    }

    #[test]
    fn test_find_context_macro() {
        let cases = [
            (
                "#define F(x) do { \\\n    a(); \\\n} while (0)\n",
                Language::C,
                1,
                "#define F(x)",
            ),
            ("#define G \\\n    (1 + 2)\n", Language::C, 1, "#define G"),
            (
                "#define H(x) \\\n    do { x++; } while (0)\n",
                Language::CPlusPlus,
                1,
                "#define H(x)",
            ),
            (
                "#define G \\\n    (1 + 2)\n",
                Language::CPlusPlus,
                1,
                "#define G",
            ),
        ];
        for (src, language, row, expected) in cases {
            assert_eq!(
                context_at(src, language, row),
                Some(expected.to_string()),
                "{language:?}: {src}"
            );
        }
    }

    #[test]
    fn test_find_context_macro_skips_the_directive_line() {
        // The directive line is the node itself, and a macro without a
        // replacement has no body, so neither is a context.
        let src = "#define F(x) do { \\\n    a(); \\\n} while (0)\n";
        assert_eq!(context_at(src, Language::C, 0), None);
        let guard_src = "#define GUARD\nint x = 1;\n";
        assert_eq!(context_at(guard_src, Language::C, 1), None);
    }

    #[test]
    fn test_find_context_rust_macro_definition() {
        let src = "macro_rules! m {\n    ($x:expr) => {\n        a();\n    };\n}\n";
        assert_eq!(
            context_at(src, Language::Rust, 3),
            Some("macro_rules! m".to_string())
        );
    }

    #[test]
    fn test_find_context_rust_macro_invocation_keeps_the_enclosing_context() {
        let src = "fn f() {\n    m!(|x| {\n        a();\n        x + 1\n    });\n}\n";
        assert_eq!(
            context_at(src, Language::Rust, 3),
            Some("fn f()".to_string())
        );
    }

    #[test]
    fn test_find_context_more_trailing_blocks() {
        let cases = [
            (
                "Enum.map(list, fn x ->\n  x\nend)\n",
                Language::Elixir,
                1,
                "Enum.map(list, fn x ->",
            ),
            ("if cond do\n  x\nend\n", Language::Elixir, 1, "if cond do"),
            (
                "Enum.map list do\n  x\nend\n",
                Language::Elixir,
                1,
                "Enum.map list do",
            ),
            (
                "items.map do\n  _1\nend\n",
                Language::Ruby,
                1,
                "items.map do",
            ),
            (
                "foo(\"x\") { (y) in\n    y\n}\n",
                Language::Swift,
                1,
                "foo(\"x\") { (y) in",
            ),
        ];
        for (src, language, row, expected) in cases {
            assert_eq!(
                context_at(src, language, row),
                Some(expected.to_string()),
                "{language:?}: {src}"
            );
        }
    }

    #[test]
    fn test_find_context_go_keyed_element() {
        let src = "var fns = map[string]func(){\n\t\"a\": func() {\n\t\ta()\n\t\tb()\n\t},\n}\n";
        assert_eq!(
            context_at(src, Language::Go, 3),
            Some("\"a\": func()".to_string())
        );
    }

    #[test]
    fn test_find_context_object_creation_callback() {
        let cases = [
            (
                "class C {\n    void m() {\n        new Thread(() -> {\n            return;\n        });\n    }\n}\n",
                Language::Java,
                3,
                "new Thread(() ->",
            ),
            (
                "new Foo(() => {\n  return 1;\n});\n",
                Language::JavaScript,
                1,
                "new Foo(() =>",
            ),
            (
                "class C {\n    void M() {\n        new Foo(() => {\n            return;\n        });\n    }\n}\n",
                Language::CSharp,
                3,
                "new Foo(() =>",
            ),
            (
                "<?php\nnew Foo(function ($x) {\n    return $x;\n});\n",
                Language::Php,
                2,
                "new Foo(function ($x)",
            ),
        ];
        for (src, language, row, expected) in cases {
            assert_eq!(
                context_at(src, language, row),
                Some(expected.to_string()),
                "{language:?}: {src}"
            );
        }
    }

    #[test]
    fn test_find_context_objc_message_block() {
        let src = "void f(void) {\n    [obj bar:^{\n        x();\n    }];\n}\n";
        assert_eq!(
            context_at(src, Language::ObjC, 2),
            Some("[obj bar:^".to_string())
        );
    }

    #[test]
    fn test_find_context_scala_brace_block() {
        let src = "list.map { x =>\n  x + 1\n}\n";
        assert_eq!(
            context_at(src, Language::Scala, 1),
            Some("list.map {".to_string())
        );
    }

    #[test]
    fn test_find_context_trailing_blocks() {
        let cases = [
            (
                "foo { (x) in\n    x\n}\n",
                Language::Swift,
                2,
                "foo { (x) in",
            ),
            (
                "items.map { |x|\n  x\n}\n",
                Language::Ruby,
                1,
                "items.map { |x|",
            ),
            (
                "items.map do |x|\n  x\nend\n",
                Language::Ruby,
                1,
                "items.map do |x|",
            ),
            (
                "f = fn x ->\n  x\nend\n",
                Language::Elixir,
                1,
                "f = fn x ->",
            ),
            ("foo do\n  x\nend\n", Language::Elixir, 1, "foo do"),
        ];
        for (src, language, row, expected) in cases {
            assert_eq!(
                context_at(src, language, row),
                Some(expected.to_string()),
                "{language:?}: {src}"
            );
        }
    }

    #[test]
    fn test_find_context_ocaml_call_fun() {
        let src = "let () = List.map (fun x ->\n  x + 1) [1; 2]\n";
        assert_eq!(
            context_at(src, Language::OCaml, 1),
            Some("List.map (fun x ->".to_string())
        );
    }

    #[test]
    fn test_find_context_ocaml_call_function() {
        let src = "let () = List.iter (function\n  | A -> a) xs\n";
        assert_eq!(
            context_at(src, Language::OCaml, 1),
            Some("List.iter (function |".to_string())
        );
    }

    #[test]
    fn test_find_context_ocaml_call_skips_two_funs() {
        let src = "let () = fold_left (fun a ->\n  a + 1) (fun b ->\n  b + 2) 0\n";
        assert_eq!(
            context_at(src, Language::OCaml, 1),
            Some("let ()".to_string())
        );
    }

    #[test]
    fn test_find_context_ocaml_applied_fun_keeps_the_enclosing_context() {
        let src = "let () = (fun x ->\n  x + 1) 3\n";
        assert_eq!(
            context_at(src, Language::OCaml, 1),
            Some("let ()".to_string())
        );
    }

    #[test]
    fn test_find_context_clojure_fn() {
        let src = "(def f (fn [x]\n  (+ x 1)))\n";
        assert_eq!(
            context_at(src, Language::Clojure, 1),
            Some("(fn [x]".to_string())
        );
    }

    #[test]
    fn test_find_context_clojure_named_fn() {
        let src = "(fn f [x]\n  x)\n";
        assert_eq!(
            context_at(src, Language::Clojure, 1),
            Some("(fn f [x]".to_string())
        );
    }

    #[test]
    fn test_find_context_clojure_multi_arity_fn() {
        let src = "(fn ([x]\n  x)\n  ([x y] x))\n";
        assert_eq!(
            context_at(src, Language::Clojure, 1),
            Some("(fn".to_string())
        );
    }

    #[test]
    fn test_find_context_clojure_anon_fn_literal() {
        let src = "(map #(do\n  (prn %))\n  [1 2 3])\n";
        assert_eq!(
            context_at(src, Language::Clojure, 1),
            Some("#(".to_string())
        );
    }

    #[test]
    fn test_find_context_clojure_fn_skips_the_form_line() {
        let src = "(map #(do\n  (prn %))\n  [1 2 3])\n";
        assert_eq!(context_at(src, Language::Clojure, 0), None);
    }

    #[test]
    fn test_find_context_common_lisp_lambda() {
        let src = "(mapcar (lambda (x)\n  (* x 2)) '(1 2 3))\n";
        assert_eq!(
            context_at(src, Language::CommonLisp, 1),
            Some("(lambda (x)".to_string())
        );
    }

    #[test]
    fn test_find_context_common_lisp_defun() {
        let src = "(defun f (x)\n  (+ x 1))\n";
        assert_eq!(
            context_at(src, Language::CommonLisp, 1),
            Some("(defun f (x)".to_string())
        );
    }

    #[test]
    fn test_find_context_common_lisp_defun_skips_the_header_line() {
        let src = "(defun f (x)\n  (+ x 1))\n";
        assert_eq!(context_at(src, Language::CommonLisp, 0), None);
    }
}
