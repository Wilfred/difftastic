//! Convert a tree-sitter tree into difftastic syntax nodes.

use line_numbers::LinePositions;
use tree_sitter as ts;
use typed_arena::Arena;

use super::{HighlightedNodeIds, ParseErrors, SubTrees, TreeSitterConfig};
use crate::parse::syntax::{AtomKind, StringKind, Syntax};

/// Language-specific adjustments to how we convert a tree-sitter
/// tree, for anything that the settings in `TreeSitterConfig` can't
/// express.
pub(super) trait Quirks: Sync {
    /// How to convert each child of the node at `cursor`, in order. An
    /// empty `Vec` keeps every child.
    ///
    /// The cursor can also look at the node's siblings, which is much
    /// faster than `ts::Node::next_sibling`.
    fn edit_children<'a>(
        &self,
        converter: &Converter<'a, '_>,
        cursor: &ts::TreeCursor<'_>,
    ) -> Vec<ChildEdit<'a>>;
}

/// How to convert a child node, see `Quirks::edit_children`.
#[derive(Clone, Copy, Default)]
pub(super) enum ChildEdit<'a> {
    /// Convert the child as usual.
    #[default]
    Keep,
    /// Leave the child out.
    Skip,
    /// Convert the child as usual, then add this syntax node after it.
    FollowedBy(&'a Syntax<'a>),
}

/// Converts a tree-sitter tree into difftastic syntax nodes.
pub(super) struct Converter<'a, 's> {
    pub(super) arena: &'a Arena<Syntax<'a>>,
    pub(super) src: &'s str,
    pub(super) nl_pos: &'s LinePositions,
    config: &'s TreeSitterConfig,
    highlights: &'s HighlightedNodeIds,
    subtrees: &'s SubTrees,
    ignore_comments: bool,
    errors: ParseErrors,
}

impl<'a, 's> Converter<'a, 's> {
    pub(super) fn new(
        arena: &'a Arena<Syntax<'a>>,
        src: &'s str,
        nl_pos: &'s LinePositions,
        config: &'s TreeSitterConfig,
        highlights: &'s HighlightedNodeIds,
        subtrees: &'s SubTrees,
        ignore_comments: bool,
    ) -> Self {
        Self {
            arena,
            src,
            nl_pos,
            config,
            highlights,
            subtrees,
            ignore_comments,
            errors: ParseErrors::default(),
        }
    }

    /// Convert the tree whose root is at `cursor`, returning the
    /// syntax nodes and any parse errors found.
    pub(super) fn convert(
        mut self,
        cursor: &mut ts::TreeCursor,
    ) -> (Vec<&'a Syntax<'a>>, ParseErrors) {
        let root_node = cursor.node();
        if root_node.is_error() {
            self.errors.record(&root_node);
        }

        let edits = self.edit_children(cursor);

        // The tree always has a single root, whereas we want nodes for
        // each top level syntax item.
        cursor.goto_first_child();

        let mut nodes = vec![];
        let mut node_i = 0;
        loop {
            let edit = edits.get(node_i).copied().unwrap_or_default();
            self.convert_child(cursor, edit, &mut nodes);

            if !cursor.goto_next_sibling() {
                break;
            }
            node_i += 1;
        }

        (nodes, self.errors)
    }

    /// How to convert each child of the node at `cursor`.
    fn edit_children(&self, cursor: &ts::TreeCursor) -> Vec<ChildEdit<'a>> {
        match self.config.quirks {
            Some(quirks) => quirks.edit_children(self, cursor),
            None => vec![],
        }
    }

    /// Convert the tree-sitter node at `cursor` as `edit` says, adding
    /// the resulting syntax nodes to `nodes`.
    fn convert_child(
        &mut self,
        cursor: &mut ts::TreeCursor,
        edit: ChildEdit<'a>,
        nodes: &mut Vec<&'a Syntax<'a>>,
    ) {
        match edit {
            ChildEdit::Keep => nodes.extend(self.syntax(cursor)),
            ChildEdit::Skip => {}
            ChildEdit::FollowedBy(next) => {
                nodes.extend(self.syntax(cursor));
                nodes.push(next);
            }
        }
    }

    /// Convert the tree-sitter node at `cursor` to a difftastic syntax
    /// node.
    fn syntax(&mut self, cursor: &mut ts::TreeCursor) -> Option<&'a Syntax<'a>> {
        let node = cursor.node();

        // See if we should go into a sub-document instead (e.g. embedded JavaScript in HTML).
        if let Some((subtree, subconfig, subhighlights)) = self.subtrees.get(&node.id()) {
            let no_subtrees = SubTrees::default();
            let mut sub_converter = Converter {
                config: subconfig,
                highlights: subhighlights,
                subtrees: &no_subtrees,
                ..*self
            };
            let syntax = sub_converter.syntax(&mut subtree.walk());
            self.errors = sub_converter.errors;
            return syntax;
        }

        if node.is_error() {
            self.errors.record(&node);
        }

        if self.config.atom_nodes.contains(node.kind())
            || self.highlights.comment_ids.contains(&node.id())
        {
            // Treat nodes like string literals as atoms, regardless
            // of whether they have children.
            //
            // Also, if this node is highlighted as a comment, treat it as
            // an atom unconditionally.
            self.atom(cursor)
        } else if self.highlights.keyword_ids.contains(&node.id()) && node.child_count() == 1 {
            // If this list has a single child, and the list itself (not
            // the child) is marked as a keyword, treat it as an atom with
            // keyword highlighting.
            self.atom(cursor)
        } else if node.child_count() > 0 {
            Some(self.list(cursor))
        } else {
            self.atom(cursor)
        }
    }

    /// Convert the tree-sitter node at `cursor` to a difftastic list
    /// node.
    fn list(&mut self, cursor: &mut ts::TreeCursor) -> &'a Syntax<'a> {
        let src = self.src;
        let nl_pos = self.nl_pos;
        let list_root_node = cursor.node();

        // We may not have an enclosing delimiter for this list. Use "" as
        // the delimiter text and the start/end of this node as the
        // delimiter positions.
        let outer_open_content = "";
        let outer_open_position =
            nl_pos.from_region(list_root_node.start_byte(), list_root_node.start_byte());
        let outer_close_content = "";
        let outer_close_position =
            nl_pos.from_region(list_root_node.end_byte(), list_root_node.end_byte());

        // TODO: this should probably only allow the delimiters to be the
        // first and last child in the list.
        let (i, j) = match find_delim_positions(src, cursor, &self.config.delimiter_tokens) {
            Some((i, j)) => (i as isize, j as isize),
            None => (-1, list_root_node.child_count() as isize),
        };

        let mut inner_open_content = outer_open_content;
        let mut inner_open_position = outer_open_position.clone();
        let mut inner_close_content = outer_close_content;
        let mut inner_close_position = outer_close_position.clone();

        // Tree-sitter trees include the delimiter tokens, so `(x)` is
        // parsed as:
        //
        // "(" "x" ")"
        //
        // However, there's no guarantee that the first token is a
        // delimiter. For example, the C parser treats `foo[0]` as:
        //
        // "foo" "[" "0" "]"
        //
        // Store the syntax nodes before, between and after the
        // delimiters, so we can construct lists.
        let mut before_delim = vec![];
        let mut between_delim = vec![];
        let mut after_delim = vec![];

        let edits = self.edit_children(cursor);

        let mut node_i = 0;
        cursor.goto_first_child();
        loop {
            let node = cursor.node();
            if node_i == i {
                inner_open_content = &src[node.start_byte()..node.end_byte()];
                inner_open_position = nl_pos.from_region(node.start_byte(), node.end_byte());
            } else if node_i == j {
                inner_close_content = &src[node.start_byte()..node.end_byte()];
                inner_close_position = nl_pos.from_region(node.start_byte(), node.end_byte());
            } else {
                let siblings = if node_i < i {
                    &mut before_delim
                } else if node_i < j {
                    &mut between_delim
                } else {
                    &mut after_delim
                };

                let edit = edits.get(node_i as usize).copied().unwrap_or_default();
                self.convert_child(cursor, edit, siblings);
            }

            if !cursor.goto_next_sibling() {
                break;
            }
            node_i += 1;
        }
        cursor.goto_parent();

        if can_ignore_last_child(self.config, &list_root_node, &between_delim) {
            if let Some(Syntax::Atom {
                position, content, ..
            }) = between_delim.pop()
            {
                let position = position.clone();
                let new_last_child =
                    Syntax::new_atom(self.arena, position, content.clone(), AtomKind::CanIgnore);
                between_delim.push(new_last_child);
            }
        }

        let inner_list = Syntax::new_list(
            self.arena,
            inner_open_content,
            inner_open_position,
            between_delim,
            inner_close_content,
            inner_close_position,
        );

        if before_delim.is_empty() && after_delim.is_empty() {
            // The common case "(" "x" ")", so we don't need the outer list.
            inner_list
        } else {
            // Wrap the inner list in an additional list that includes the
            // syntax nodes before and after the delimiters.
            //
            // "foo" "[" "0" "]" // tree-sitter nodes
            //
            // (List "foo" (List "0")) // difftastic syntax nodes
            let mut children = before_delim;
            children.push(inner_list);
            children.append(&mut after_delim);

            Syntax::new_list(
                self.arena,
                outer_open_content,
                outer_open_position,
                children,
                outer_close_content,
                outer_close_position,
            )
        }
    }

    /// Convert the tree-sitter node at `cursor` to a difftastic atom.
    fn atom(&self, cursor: &ts::TreeCursor) -> Option<&'a Syntax<'a>> {
        let node = cursor.node();
        let position = self.nl_pos.from_region(node.start_byte(), node.end_byte());
        let mut content = &self.src[node.start_byte()..node.end_byte()];

        // The C and C++ grammars have a '\n' node with the
        // preprocessor. This isn't useful for difftastic, because it's
        // not visible, but leads us to highlight unchanged lines that
        // happen to have preceding newline node.
        //
        // Languages where a newline can end a statement handle those
        // newlines before we get here, see `NewlineTerminators`.
        if node.kind() == "\n" {
            return None;
        }

        // JSX trims whitespace at the beginning and end of text nodes.
        // TODO: match the exact trimming behaviour used in React.
        //
        // https://reactjs.org/blog/2014/02/20/react-v0.9.html#jsx-whitespace
        // https://github.com/facebook/react/pull/480
        if node.kind() == "jsx_text" {
            content = content.trim();
        }

        let highlights = self.highlights;
        let is_highlighted = highlights.keyword_ids.contains(&node.id())
            || highlights.string_ids.contains(&node.id())
            || highlights.type_ids.contains(&node.id());

        // tree-sitter says "extra nodes represent things like comments",
        // but occasionally grammars use extra nodes for things that
        // aren't comments.
        //
        // For example, the Ruby parser treats heredocs as extra, but
        // highlights them as a string. We'd rather treat them as a
        // string, so only consider extra nodes as comments if no other
        // highlighting is present.
        let is_extra_comment = !is_highlighted && node.is_extra();

        let highlight = if node.is_error() {
            AtomKind::TreeSitterError
        } else if node.kind() == "comment"
            || highlights.comment_ids.contains(&node.id())
            || is_extra_comment
        {
            // Most parsers use 'comment' as their comment node name, but
            // also use syntax highlighting to catch other comment nodes.

            if self.ignore_comments {
                return None;
            }

            AtomKind::Comment
        } else if highlights.keyword_ids.contains(&node.id()) {
            AtomKind::Keyword
        } else if highlights.string_ids.contains(&node.id()) {
            AtomKind::String(StringKind::StringLiteral)
        } else if highlights.type_ids.contains(&node.id()) {
            AtomKind::Type
        } else if node.kind() == "CharData" || node.kind() == "text" || node.kind() == "shell_text"
        {
            AtomKind::String(StringKind::Text)
        } else {
            AtomKind::Normal
        };

        Some(Syntax::new_atom(
            self.arena,
            position,
            content.to_owned(),
            highlight,
        ))
    }
}

/// Does `node` match the ignorable trailing tokens configuration for
/// this language?
fn can_ignore_last_child(
    config: &TreeSitterConfig,
    node: &ts::Node<'_>,
    children: &[&Syntax<'_>],
) -> bool {
    for (node_kind, token_str) in &config.ignore_trailing_tokens {
        if node.kind() != *node_kind {
            continue;
        }

        if let Some(Syntax::Atom { content, .. }) = children.last() {
            if content == token_str {
                return true;
            }
        }
    }

    false
}

fn child_tokens<'a>(src: &'a str, cursor: &mut ts::TreeCursor) -> Vec<Option<&'a str>> {
    let mut tokens = vec![];

    cursor.goto_first_child();
    loop {
        let node = cursor.node();

        // We're only interested in tree-sitter nodes that are plain tokens,
        // not lists or comments.
        if node.child_count() > 1 || node.is_extra() {
            tokens.push(None);
        } else {
            tokens.push(Some(&src[node.start_byte()..node.end_byte()]));
        }

        if !cursor.goto_next_sibling() {
            break;
        }
    }
    cursor.goto_parent();

    tokens
}

/// Are any of the children of the node at `cursor` delimiters? Return
/// their indexes if so.
fn find_delim_positions(
    src: &str,
    cursor: &mut ts::TreeCursor,
    lang_delims: &[(&str, &str)],
) -> Option<(usize, usize)> {
    let tokens = child_tokens(src, cursor);

    for (i, token) in tokens.iter().enumerate() {
        for (open_delim, close_delim) in lang_delims {
            if *token == Some(open_delim) {
                for (j, token) in tokens.iter().skip(i + 1).enumerate() {
                    if *token == Some(close_delim) {
                        return Some((i, i + 1 + j));
                    }
                }
            }
        }
    }

    None
}
