//! A lower bound on the cost of the remaining route, for A* search.
//!
//! A [`Vertex`] is a position on each side plus a stack of the
//! delimiters we have entered. If we ignore the stack, only the pair
//! of positions is left, and that is a plain grid:
//!
//! ```text
//!     A   B
//!   o---o---o
//! X |   |   |
//!   o---o---o
//! B |   | \ |
//!   o---o---o <- GOAL
//! ```
//!
//! We can solve the grid exactly, working backwards from the goal.
//!
//! This is a lower bound for the real graph. Every edge in the real
//! graph is also an edge in the grid, at the same cost or less, and
//! popping delimiters doesn't change the position. Ignoring the stack
//! only adds routes, so it can only make the goal closer.
//!
//! Matching whole subtrees is cheap and covers a long distance, which
//! defeats estimates based on distance. In the grid it's just another
//! edge.

use std::cmp::min;

use crate::diff::graph::{looks_like_punctuation, Edge, Vertex};
use crate::parse::syntax::{AtomKind, Syntax, SyntaxId};

/// The largest grid we will build. Each cell is a `u32`, so this is
/// 240 MB.
const MAX_CELLS: usize = 60_000_000;

/// The nodes on one side in the order they occur in the source, along
/// with the position after each node and its descendants.
struct Side<'s> {
    nodes: Vec<(&'s Syntax<'s>, usize)>,
    first_id: u32,
}

impl<'s> Side<'s> {
    fn new(first: Option<&'s Syntax<'s>>) -> Self {
        fn add<'s>(node: &'s Syntax<'s>, nodes: &mut Vec<(&'s Syntax<'s>, usize)>) {
            let position = nodes.len();
            nodes.push((node, 0));
            if let Syntax::List { children, .. } = node {
                for child in children {
                    add(child, nodes);
                }
            }
            nodes[position].1 = nodes.len();
        }

        let mut nodes = vec![];
        for node in std::iter::successors(first, |node| node.next_sibling()) {
            add(node, &mut nodes);
        }

        Self {
            nodes,
            first_id: first.map_or(0, |node| node.id().get()),
        }
    }

    /// Syntax IDs are assigned in source order, so we can convert an
    /// ID to a position by subtracting the first ID.
    fn index(&self, id: SyntaxId) -> Option<usize> {
        let index = id.get().checked_sub(self.first_id)? as usize;
        (index < self.nodes.len()).then_some(index)
    }

    /// The position of `node`. If there are no nodes left in the
    /// current list, this is the position after the list.
    fn position(&self, node: Option<&Syntax>, parent_id: Option<SyntaxId>) -> usize {
        match node {
            Some(node) => self.index(node.id()),
            None => parent_id
                .and_then(|id| self.index(id))
                .map(|index| self.nodes[index].1),
        }
        .unwrap_or(self.nodes.len())
    }
}

/// The cost of the best route to the goal from every pair of
/// positions, ignoring the delimiter stack.
pub(crate) struct LowerBound<'s> {
    lhs: Side<'s>,
    rhs: Side<'s>,
    costs: Vec<u32>,
}

impl<'s> LowerBound<'s> {
    /// Returns `None` if the grid would be too large.
    pub(crate) fn new(
        lhs_syntax: Option<&'s Syntax<'s>>,
        rhs_syntax: Option<&'s Syntax<'s>>,
    ) -> Option<Self> {
        let lhs = Side::new(lhs_syntax);
        let rhs = Side::new(rhs_syntax);

        let novel_cost = Edge::NovelAtomLHS {}.cost();
        let width = rhs.nodes.len() + 1;
        let num_cells = (lhs.nodes.len() + 1).checked_mul(width)?;
        if num_cells > MAX_CELLS {
            return None;
        }

        // The last row and column have nodes on one side only, so
        // everything left is novel.
        let mut costs = vec![0; num_cells];
        for j in 0..rhs.nodes.len() {
            costs[lhs.nodes.len() * width + j] = novel_cost * (rhs.nodes.len() - j) as u32;
        }

        for (i, (lhs_node, lhs_end)) in lhs.nodes.iter().enumerate().rev() {
            let (rows, rows_below) = costs.split_at_mut((i + 1) * width);
            let row = &mut rows[i * width..];
            let next_row = &rows_below[..width];
            let end_row = &rows_below[(lhs_end - i - 1) * width..][..width];

            row[width - 1] = novel_cost * (lhs.nodes.len() - i) as u32;

            for (j, (rhs_node, rhs_end)) in rhs.nodes.iter().enumerate().rev() {
                let mut cost = novel_cost + min(next_row[j], row[j + 1]);
                if lhs_node == rhs_node {
                    cost = min(cost, unchanged_cost(lhs_node, rhs_node) + end_row[*rhs_end]);
                }
                if let Some(edge_cost) = enter_or_replace_cost(lhs_node, rhs_node) {
                    cost = min(cost, edge_cost + next_row[j + 1]);
                }
                row[j] = cost;
            }
        }

        Some(Self { lhs, rhs, costs })
    }

    pub(crate) fn get(&self, v: &Vertex) -> u32 {
        let i = self.lhs.position(v.lhs_syntax, v.lhs_parent_id);
        let j = self.rhs.position(v.rhs_syntax, v.rhs_parent_id);
        self.costs[i * (self.rhs.nodes.len() + 1) + j]
    }
}

fn depth_difference(lhs: &Syntax, rhs: &Syntax) -> u32 {
    lhs.num_ancestors().abs_diff(rhs.num_ancestors())
}

fn unchanged_cost(lhs: &Syntax, rhs: &Syntax) -> u32 {
    Edge::UnchangedNode {
        depth_difference: depth_difference(lhs, rhs),
        probably_punctuation: looks_like_punctuation(lhs),
    }
    .cost()
}

/// The cost of moving forward by one position on both sides.
fn enter_or_replace_cost(lhs: &Syntax, rhs: &Syntax) -> Option<u32> {
    match (lhs, rhs) {
        (
            Syntax::List {
                open_content: lhs_open,
                close_content: lhs_close,
                ..
            },
            Syntax::List {
                open_content: rhs_open,
                close_content: rhs_close,
                ..
            },
        ) if lhs_open == rhs_open && lhs_close == rhs_close => Some(
            Edge::EnterUnchangedDelimiter {
                depth_difference: depth_difference(lhs, rhs),
            }
            .cost(),
        ),
        // Assume that replaced text is as similar as possible, as
        // calculating the similarity is slow.
        (
            Syntax::Atom {
                kind: AtomKind::Comment,
                ..
            },
            Syntax::Atom {
                kind: AtomKind::Comment,
                ..
            },
        )
        | (
            Syntax::Atom {
                kind: AtomKind::String(_),
                ..
            },
            Syntax::Atom {
                kind: AtomKind::String(_),
                ..
            },
        ) => Some(
            Edge::ReplacedString {
                levenshtein_pct: 100,
            }
            .cost(),
        ),
        _ => None,
    }
}
