//! Bash, and the other shells that tree-sitter-bash can parse, such
//! as sh and zsh.

use tree_sitter as ts;

use super::convert::{ChildEdit, Converter, Quirks};
use super::newline_terminators::NewlineTerminators;
use super::TreeSitterConfig;

pub(super) fn config() -> TreeSitterConfig {
    let language_fn = tree_sitter_bash::LANGUAGE;
    let language = tree_sitter::Language::new(language_fn);

    TreeSitterConfig {
        language: language.clone(),
        atom_nodes: ["string", "raw_string", "heredoc_body", "simple_expansion"]
            .into_iter()
            .collect(),
        delimiter_tokens: vec![("(", ")"), ("{", "}"), ("[", "]")],
        ignore_trailing_tokens: vec![],
        highlight_query: ts::Query::new(&language, tree_sitter_bash::HIGHLIGHT_QUERY).unwrap(),
        quirks: Some(&Bash),
        sub_languages: vec![],
    }
}

struct Bash;

impl Quirks for Bash {
    fn edit_children<'a>(
        &self,
        converter: &Converter<'a, '_>,
        cursor: &ts::TreeCursor<'_>,
    ) -> Vec<ChildEdit<'a>> {
        TERMINATORS.edit_children(converter, &cursor.node())
    }
}

/// tree-sitter-bash doesn't produce a node for a newline terminator,
/// so we infer them.
const TERMINATORS: NewlineTerminators = NewlineTerminators {
    token: ";",
    newline_kinds: &[],
    statement_lists: &[
        "program",
        "compound_statement",
        "subshell",
        "do_group",
        "if_statement",
        "elif_clause",
        "else_clause",
        "while_statement",
        "for_statement",
        "case_statement",
        "case_item",
        "command_substitution",
        "process_substitution",
    ],
    // The `_statement` supertype.
    statements: &[
        "c_style_for_statement",
        "case_statement",
        "command",
        "compound_statement",
        "declaration_command",
        "for_statement",
        "function_definition",
        "if_statement",
        "list",
        "negated_command",
        "pipeline",
        "redirected_statement",
        "subshell",
        "test_command",
        "unset_command",
        "variable_assignment",
        "variable_assignments",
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
