//! Finding the function or type that contains a hunk.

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
            | "compact_constructor_declaration"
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

/// Node kinds that form the body of a context node in the grammars
/// that do not expose it through a `body` field.
fn is_body_node(kind: &str) -> bool {
    matches!(
        kind,
        "block" | "class_body" | "compound_statement" | "enum_class_body" | "function_body"
    )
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
    // An anonymous function is a context only when it carries its own name;
    // otherwise the enclosing definition, or the language name, is shown.
    let named_anonymous = node.child_by_field_name("name").is_some()
        || node.child_by_field_name("declarator").is_some();
    let eligible = if is_anonymous_function_node(node.kind()) && !named_anonymous {
        false
    } else {
        is_context_node(node.kind()) || container.is_some()
    };
    let mut context = None;
    if eligible {
        // The grammars name the body with a `body` field; Haskell's class uses
        // `declarations`, Zig's container is a child of the declaration that
        // names it, and the rest are covered by `is_body_node()`.
        let body = node
            .child_by_field_name("body")
            .or_else(|| node.child_by_field_name("declarations"))
            .or(container);
        let body_id = body.map(|body| body.id());
        let mut possible_new_context = String::new();
        cursor.goto_first_child();
        let mut last_token_end = tree_sitter::Point {
            row: usize::MAX,
            column: usize::MAX,
        };
        let mut seen_body = false;
        loop {
            let child = cursor.node();
            let is_body = match body_id {
                Some(body_id) => child.id() == body_id,
                None => is_body_node(child.kind()),
            };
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
            Some("P".to_string())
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

        // The arrow is anonymous, so it is not a context on its own.
        assert_eq!(find_context(src, Some(&tree), inside_point), None);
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
            Some("struct point".to_string())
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
