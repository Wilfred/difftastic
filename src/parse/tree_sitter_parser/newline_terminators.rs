//! Statement terminators, for languages where a newline can end a
//! statement.

use line_numbers::{LinePositions, SingleLineSpan};
use tree_sitter as ts;

use super::convert::{ChildEdit, Converter};
use super::TreeSitterNodeName;
use crate::parse::syntax::{AtomKind, Syntax};

/// In some languages, a newline can end a statement just like an
/// explicit token does. For example, `a; b` and `a\nb` are the same
/// shell program, but `a b` is a different one.
///
/// Difftastic usually ignores whitespace, so without this, replacing
/// `;` with a newline looks like the `;` was deleted, and joining two
/// statements by deleting a newline isn't a change at all.
///
/// Within a statement list, we replace every terminator token
/// (whether explicit or a newline) with a single canonical terminator
/// after each statement that is followed by another statement. If
/// there's no terminator token, it must have been a newline that the
/// grammar doesn't produce a node for. Terminators after the last
/// statement in a list don't do anything, so we discard them.
pub(super) struct NewlineTerminators {
    /// The explicit token that is equivalent to a newline, e.g. `;`.
    pub(super) token: &'static str,

    /// The node kinds that the grammar uses for newline terminators,
    /// e.g. `"\n"`. This is empty if the grammar doesn't produce
    /// nodes for them.
    pub(super) newline_kinds: &'static [TreeSitterNodeName],

    /// Node kinds whose children include statements separated by
    /// terminators, e.g. a block or a loop.
    pub(super) statement_lists: &'static [TreeSitterNodeName],

    /// Node kinds that are statements.
    pub(super) statements: &'static [TreeSitterNodeName],
}

impl NewlineTerminators {
    /// How to convert the children of `parent`. If it's a statement
    /// list, skip every terminator, and follow each statement that's
    /// followed by another statement with a canonical terminator.
    ///
    /// This looks at all the children at once, because finding the
    /// parent or siblings of a tree-sitter node takes time linear in
    /// the number of siblings.
    pub(super) fn edit_children<'a>(
        &self,
        converter: &Converter<'a, '_>,
        parent: &ts::Node<'_>,
    ) -> Vec<ChildEdit<'a>> {
        if !self.statement_lists.contains(&parent.kind()) {
            return vec![];
        }

        let is_statement = |node: &ts::Node<'_>| self.statements.contains(&node.kind());
        let is_terminator = |node: &ts::Node<'_>| {
            node.kind() == self.token || self.newline_kinds.contains(&node.kind())
        };

        let children: Vec<ts::Node<'_>> = parent.children(&mut parent.walk()).collect();
        let mut result = vec![ChildEdit::Keep; children.len()];

        for (i, child) in children.iter().enumerate() {
            if is_terminator(child) {
                result[i] = ChildEdit::Skip;
                continue;
            }
            if !is_statement(child) {
                continue;
            }

            // Find the next child that isn't a terminator or a comment,
            // and the first terminator before it.
            let mut first_terminator = None;
            let mut next = None;
            for later in &children[i + 1..] {
                if is_terminator(later) {
                    if first_terminator.is_none() {
                        first_terminator = Some(*later);
                    }
                } else if !later.is_extra() {
                    next = Some(*later);
                    break;
                }
            }

            // If this is the last statement (e.g. before a keyword like
            // `fi`), its terminator does nothing. If something other than
            // a statement follows (e.g. `&`), that's the terminator.
            if !next.is_some_and(|n| is_statement(&n)) {
                continue;
            }

            let position = match first_terminator {
                Some(token) if token.kind() == self.token => converter
                    .nl_pos
                    .from_region(token.start_byte(), token.end_byte()),
                _ => newline_position(converter.src, converter.nl_pos, child.end_byte()),
            };
            result[i] = ChildEdit::FollowedBy(Syntax::new_atom(
                converter.arena,
                position,
                self.token.to_owned(),
                AtomKind::Normal,
            ));
        }

        result
    }

    /// Panic if any of these node kinds don't exist in `language`.
    #[cfg(test)]
    pub(super) fn assert_kinds_exist(&self, language: &ts::Language) {
        let named = (self.statement_lists.iter())
            .chain(self.statements)
            .map(|kind| (kind, true));
        let anonymous = std::iter::once(&self.token)
            .chain(self.newline_kinds)
            .map(|kind| (kind, false));

        for (kind, is_named) in named.chain(anonymous) {
            assert_ne!(
                language.id_for_node_kind(kind, is_named),
                0,
                "{kind:?} isn't a node kind in this grammar"
            );
        }
    }
}

/// The position of the newline that ends a statement finishing at
/// `offset`.
///
/// This covers the newline character itself, just past the end of
/// the line's content, so adding or removing a newline terminator
/// still has a position to report. If something else comes first
/// (e.g. a comment), return an empty position at `offset`.
fn newline_position(src: &str, nl_pos: &LinePositions, offset: usize) -> Vec<SingleLineSpan> {
    let rest = &src[offset..];
    let newline_offset = offset + rest.len() - rest.trim_start_matches([' ', '\t', '\r']).len();
    if !src[newline_offset..].starts_with('\n') {
        return nl_pos.from_region(offset, offset);
    }

    let mut position = nl_pos.from_region(newline_offset, newline_offset);
    for span in &mut position {
        span.end_col += 1;
    }
    position
}
