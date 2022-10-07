//! Finding the function that contains a hunk.

use line_numbers::LineNumber;

/// Find the context for the first displayed line of a hunk, if both
/// sides agree on it.
pub(crate) fn for_hunk(
    lhs_src: &str,
    rhs_src: &str,
    lhs_tree: Option<&tree_sitter::Tree>,
    rhs_tree: Option<&tree_sitter::Tree>,
    lhs_min_line_num: Option<LineNumber>,
    rhs_min_line_num: Option<LineNumber>,
) -> Option<String> {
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
        Some(lhs_context)
    } else {
        None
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

/// Node kinds that introduce a context: a function definition.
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
    )
}

/// Node kinds that are anonymous function expressions: a context only when
/// the function carries its own name. A bare `function()` or `() =>` says
/// less than the enclosing definition, so it is not shown on its own.
fn is_anonymous_function_node(kind: &str) -> bool {
    matches!(
        kind,
        "function_definition" | "function_expression" | "arrow_function" | "func_literal"
    )
}

/// Node kinds that form the body of a context node.
fn is_body_node(kind: &str) -> bool {
    matches!(
        kind,
        "compound_statement" | "block" | "function_body" | "statement_block"
    )
}

/// Node kinds that are not part of a definition's signature: attributes, doc
/// comments and other annotations, which push the definition name out of the
/// width-truncated header.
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

/// Given a cursor (pointing at some node), try to find the most
/// specific function-like node that contains the given point.
fn find_context_from_cursor(
    src: &str,
    cursor: &mut tree_sitter::TreeCursor,
    context_point: tree_sitter::Point,
) -> Option<String> {
    let node = cursor.node();
    // The point is the start of the first displayed line, which is
    // "just after" the incoming-context boundary: a node that begins
    // exactly at the point is the line itself, not the enclosing
    // function, so the comparison is non-strict.
    if context_point <= node.start_position() || context_point > node.end_position() {
        return None;
    }
    if node.child_count() == 0 {
        return None;
    }

    // See if this node defines a new context (e.g. a function
    // definition). If so, we combine all of its child node text
    // _except_ the body of the function definition itself. So for
    // “fn foo() { 42; }” (which is a function_definition), we should
    // return “fn foo()”. An alternative (probably needed for some
    // languages?) would be to have a list of explicitly allowed node
    // types instead of disallowed ones. This would fix e.g. languages
    // like Julia or elisp, where the grammar doesn't seem to have an
    // idea of the function block itself (so the context becomes the
    // entire function, which then often is not the same on the left
    // and right sides).
    // An anonymous function is a context only when it carries its own name;
    // otherwise the enclosing definition, or the language name, is shown.
    let named_anonymous = node.child_by_field_name("name").is_some()
        || node.child_by_field_name("declarator").is_some();
    let eligible = if is_anonymous_function_node(node.kind()) && !named_anonymous {
        false
    } else {
        is_context_node(node.kind())
    };
    let mut context = None;
    if eligible {
        let mut possible_new_context = String::new();
        cursor.goto_first_child();
        let mut last_token_end = tree_sitter::Point {
            row: usize::MAX,
            column: usize::MAX,
        };
        let mut seen_body = false;
        loop {
            let child = cursor.node();
            let is_body = is_body_node(child.kind());
            if is_body {
                seen_body = true;
            } else if !seen_body && !is_ignored_node(child.kind()) {
                append_signature_child(&mut possible_new_context, src, &child, &mut last_token_end);
            }
            if !cursor.goto_next_sibling() {
                break;
            }
        }
        cursor.goto_parent();
        if seen_body && !possible_new_context.is_empty() {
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
    fn test_find_context_js_arrow() {
        let src = "const bar = (x) => {\n  return x;\n};\n";
        let tree = tsp::to_tree(src, &tsp::from_language(Language::JavaScript));
        let inside_point = tree_sitter::Point { row: 1, column: 0 };

        // The arrow is anonymous, so it is not a context on its own.
        assert_eq!(find_context(src, Some(&tree), inside_point), None);
    }

    #[test]
    fn test_find_context_for_hunk() {
        let lhs_src = "int foo(int x) {\n  return x;\n}\n";
        let rhs_src = "int foo(long x) {\n  return x;\n}\n";
        let lhs_tree = tsp::to_tree(lhs_src, &tsp::from_language(Language::C));
        let rhs_tree = tsp::to_tree(rhs_src, &tsp::from_language(Language::C));

        // The function signatures differ, so there is no context that
        // both sides agree on.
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

        // With the same function on both sides, the context is shown.
        assert_eq!(
            for_hunk(
                lhs_src,
                lhs_src,
                Some(&lhs_tree),
                Some(&lhs_tree),
                Some(1.into()),
                Some(1.into()),
            ),
            Some("int foo(int x)".to_string())
        );
    }

    #[test]
    fn test_find_context_without_trees() {
        assert_eq!(
            for_hunk("x", "y", None, None, Some(0.into()), Some(0.into())),
            None
        );
    }
}
