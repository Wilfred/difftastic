//! The fish shell.

use tree_sitter as ts;

use super::convert::{ChildEdit, Converter, Quirks};
use super::newline_terminators::NewlineTerminators;
use super::TreeSitterConfig;

pub(super) fn config() -> TreeSitterConfig {
    let language = tree_sitter_fish::language();
    let highlight_query = ts::Query::new(&language, tree_sitter_fish::HIGHLIGHTS_QUERY).unwrap();

    TreeSitterConfig {
        language,
        atom_nodes: ["single_quote_string", "double_quote_string"]
            .into_iter()
            .collect(),
        delimiter_tokens: vec![("(", ")"), ("{", "}"), ("[", "]")],
        ignore_trailing_tokens: vec![],
        highlight_query,
        quirks: Some(&Fish),
        sub_languages: vec![],
    }
}

struct Fish;

impl Quirks for Fish {
    fn edit_children<'a>(
        &self,
        converter: &Converter<'a, '_>,
        cursor: &ts::TreeCursor<'_>,
    ) -> Vec<ChildEdit<'a>> {
        TERMINATORS.edit_children(converter, &cursor.node())
    }
}

/// Unlike tree-sitter-bash, tree-sitter-fish produces nodes for
/// newline terminators.
const TERMINATORS: NewlineTerminators = NewlineTerminators {
    token: ";",
    newline_kinds: &["\n", "\r", "\r\n"],
    statement_lists: &[
        "program",
        "begin_statement",
        "if_statement",
        "else_if_clause",
        "else_clause",
        "while_statement",
        "for_statement",
        "switch_statement",
        "case_clause",
        "function_definition",
        "command_substitution",
    ],
    // The `_statement` rule.
    statements: &[
        "begin_statement",
        "break",
        "command",
        "conditional_execution",
        "continue",
        "for_statement",
        "function_definition",
        "if_statement",
        "negated_statement",
        "pipe",
        "redirect_statement",
        "return",
        "switch_statement",
        "while_statement",
    ],
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_terminator_kinds_exist() {
        TERMINATORS.assert_kinds_exist(&config().language);
    }
}
