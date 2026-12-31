use std::collections::BTreeMap;

use line_numbers::LineNumber;
use serde::ser::SerializeStruct;
use serde::{Serialize, Serializer};

use crate::display::context::{all_matched_lines_filled, opposite_positions};
use crate::display::hunks::{matched_lines_indexes_for_hunk, matched_pos_to_hunks, merge_adjacent};
use crate::display::side_by_side::lines_with_novel;
use crate::hash::DftHashMap;
use crate::lines::MaxLine;
use crate::parse::syntax::{self, MatchedPos, StringKind};
use crate::summary::{DiffResult, FileContent, FileFormat};

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Status {
    Unchanged,
    Changed,
    Created,
    Deleted,
}

#[derive(Debug)]
struct File<'f> {
    language: &'f FileFormat,
    path: &'f str,
    aligned_lines: Vec<(Option<u32>, Option<u32>)>,
    chunks: Vec<Vec<Line<'f>>>,
    status: Status,
}

impl<'f> File<'f> {
    fn with_sections(
        language: &'f FileFormat,
        path: &'f str,
        aligned_lines: Vec<(Option<u32>, Option<u32>)>,
        chunks: Vec<Vec<Line<'f>>>,
    ) -> Self {
        File {
            language,
            path,
            aligned_lines,
            chunks,
            status: Status::Changed,
        }
    }

    fn with_status(language: &'f FileFormat, path: &'f str, status: Status) -> Self {
        File {
            language,
            path,
            aligned_lines: Vec::new(),
            chunks: Vec::new(),
            status,
        }
    }
}

impl<'f> From<&'f DiffResult> for File<'f> {
    fn from(summary: &'f DiffResult) -> Self {
        match (&summary.lhs_src, &summary.rhs_src) {
            (FileContent::Text(lhs_src), FileContent::Text(rhs_src)) => {
                // TODO: move into function as it effectively duplicates the hunk computation in main::diff_file_content.
                let opposite_to_lhs = opposite_positions(&summary.lhs_positions);
                let opposite_to_rhs = opposite_positions(&summary.rhs_positions);

                let hunks = matched_pos_to_hunks(&summary.lhs_positions, &summary.rhs_positions);
                let hunks = merge_adjacent(
                    &hunks,
                    &opposite_to_lhs,
                    &opposite_to_rhs,
                    lhs_src.max_line(),
                    rhs_src.max_line(),
                    0,
                );

                if hunks.is_empty() {
                    let status = match summary.missing_side {
                        Some(crate::constants::Side::Left) => Status::Created,
                        Some(crate::constants::Side::Right) => Status::Deleted,
                        None => Status::Unchanged,
                    };
                    return File::with_status(&summary.file_format, &summary.display_path, status);
                }

                if lhs_src.is_empty() {
                    return File::with_status(
                        &summary.file_format,
                        &summary.display_path,
                        Status::Created,
                    );
                }
                if rhs_src.is_empty() {
                    return File::with_status(
                        &summary.file_format,
                        &summary.display_path,
                        Status::Deleted,
                    );
                }

                let lhs_lines = lhs_src.split('\n').collect::<Vec<&str>>();
                let rhs_lines = rhs_src.split('\n').collect::<Vec<&str>>();

                let (lhs_lines_with_novel, rhs_lines_with_novel) =
                    lines_with_novel(&summary.lhs_positions, &summary.rhs_positions);
                let lhs_novel_by_line = novel_matches_by_line(&summary.lhs_positions);
                let rhs_novel_by_line = novel_matches_by_line(&summary.rhs_positions);

                let matched_lines = all_matched_lines_filled(
                    &summary.lhs_positions,
                    &summary.rhs_positions,
                    &lhs_lines,
                    &rhs_lines,
                );

                // Convert alignment to serializable format (Option<u32>, Option<u32>)
                let aligned_lines: Vec<(Option<u32>, Option<u32>)> = matched_lines
                    .iter()
                    .map(|(lhs, rhs)| (lhs.map(|l| l.0), rhs.map(|l| l.0)))
                    .collect();

                let mut matched_lines = &matched_lines[..];

                let mut chunks = Vec::with_capacity(hunks.len());
                for hunk in &hunks {
                    let mut lines = BTreeMap::new();

                    let (start_i, end_i) = matched_lines_indexes_for_hunk(matched_lines, hunk, 0);
                    let aligned_lines = &matched_lines[start_i..end_i];
                    matched_lines = &matched_lines[start_i..];

                    for (lhs_line_num, rhs_line_num) in aligned_lines {
                        if !lhs_lines_with_novel.contains(&lhs_line_num.unwrap_or(LineNumber(0)))
                            && !rhs_lines_with_novel
                                .contains(&rhs_line_num.unwrap_or(LineNumber(0)))
                        {
                            continue;
                        }

                        let line = lines
                            .entry((lhs_line_num.map(|l| l.0), rhs_line_num.map(|l| l.0)))
                            .or_insert_with(|| {
                                Line::new(lhs_line_num.map(|l| l.0), rhs_line_num.map(|l| l.0))
                            });

                        if let Some(line_num) = lhs_line_num {
                            add_changes_to_side(
                                line.lhs.as_mut().unwrap(),
                                *line_num,
                                &lhs_lines,
                                &lhs_novel_by_line,
                            );
                        }
                        if let Some(line_num) = rhs_line_num {
                            add_changes_to_side(
                                line.rhs.as_mut().unwrap(),
                                *line_num,
                                &rhs_lines,
                                &rhs_novel_by_line,
                            );
                        }
                    }

                    chunks.push(lines.into_values().collect());
                }

                File::with_sections(
                    &summary.file_format,
                    &summary.display_path,
                    aligned_lines,
                    chunks,
                )
            }
            (FileContent::Binary, FileContent::Binary) => {
                let status = match summary.missing_side {
                    Some(crate::constants::Side::Left) => Status::Created,
                    Some(crate::constants::Side::Right) => Status::Deleted,
                    None if summary.has_byte_changes.is_some() => Status::Changed,
                    None => Status::Unchanged,
                };
                File::with_status(&FileFormat::Binary, &summary.display_path, status)
            }
            (_, FileContent::Binary) | (FileContent::Binary, _) => {
                File::with_status(&FileFormat::Binary, &summary.display_path, Status::Changed)
            }
        }
    }
}

impl Serialize for File<'_> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        // Count fields: language, path, status are always present (3)
        // + aligned_lines if not empty (1)
        // + chunks if not empty (1)
        let field_count =
            3 + (!self.aligned_lines.is_empty()) as usize + (!self.chunks.is_empty()) as usize;

        let mut file = serializer.serialize_struct("File", field_count)?;

        if !self.aligned_lines.is_empty() {
            file.serialize_field("aligned_lines", &self.aligned_lines)?;
        }
        if !self.chunks.is_empty() {
            file.serialize_field("chunks", &self.chunks)?;
        }

        file.serialize_field("language", &format!("{}", self.language))?;
        file.serialize_field("path", &self.path)?;
        file.serialize_field("status", &self.status)?;

        file.end()
    }
}

#[derive(Debug, Serialize)]
struct Line<'l> {
    #[serde(skip_serializing_if = "Option::is_none")]
    lhs: Option<Side<'l>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rhs: Option<Side<'l>>,
}

impl<'l> Line<'l> {
    fn new(lhs_number: Option<u32>, rhs_number: Option<u32>) -> Self {
        Line {
            lhs: lhs_number.map(Side::new),
            rhs: rhs_number.map(Side::new),
        }
    }
}

#[derive(Debug, Serialize)]
struct Side<'s> {
    line_number: u32,
    changes: Vec<Change<'s>>,
}

impl<'s> Side<'s> {
    fn new(line_number: u32) -> Self {
        Side {
            line_number,
            changes: Vec::new(),
        }
    }
}

#[derive(Debug, Serialize)]
struct Change<'c> {
    start: u32,
    end: u32,
    content: &'c str,
    highlight: Highlight,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
// TODO: use syntax::TokenKind and syntax::AtomKind instead of this merged enum,
// blocked by https://github.com/serde-rs/serde/issues/1402
enum Highlight {
    Delimiter,
    Normal,
    String,
    Type,
    Comment,
    Keyword,
    TreeSitterError,
}

impl Highlight {
    fn from_match(kind: &syntax::MatchKind) -> Self {
        use syntax::{AtomKind, MatchKind, TokenKind};

        let highlight = match kind {
            MatchKind::Ignored { highlight, .. } => highlight,
            MatchKind::UnchangedToken { highlight, .. } => highlight,
            MatchKind::Novel { highlight, .. } => highlight,
            MatchKind::NovelWord { highlight, .. } => highlight,
            MatchKind::UnchangedPartOfNovelItem { highlight, .. } => highlight,
        };

        match highlight {
            TokenKind::Delimiter => Self::Delimiter,
            TokenKind::Atom(atom) => match atom {
                AtomKind::String(StringKind::StringLiteral) => Self::String,
                AtomKind::String(StringKind::Text) => Self::Normal,
                AtomKind::Keyword => Self::Keyword,
                AtomKind::Comment => Self::Comment,
                AtomKind::Type => Self::Type,
                AtomKind::Normal => Self::Normal,
                AtomKind::CanIgnore => Self::Normal,
                AtomKind::TreeSitterError => Self::TreeSitterError,
            },
        }
    }
}

pub(crate) fn print_directory(diffs: Vec<DiffResult>, print_unchanged: bool) {
    let files = diffs
        .iter()
        .map(File::from)
        .filter(|f| print_unchanged || f.status != Status::Unchanged)
        .collect::<Vec<File>>();
    println!(
        "{}",
        serde_json::to_string(&files).expect("failed to serialize files")
    );
}

pub(crate) fn print(diff: &DiffResult) {
    let file = File::from(diff);
    println!(
        "{}",
        serde_json::to_string(&file).expect("failed to serialize file")
    )
}

fn add_changes_to_side<'s>(
    side: &mut Side<'s>,
    line_num: LineNumber,
    src_lines: &[&'s str],
    novel_by_line: &DftHashMap<LineNumber, Vec<&MatchedPos>>,
) {
    let src_line = src_lines[line_num.0 as usize];

    let Some(matches) = novel_by_line.get(&line_num) else {
        return;
    };
    for m in matches {
        side.changes.push(Change {
            start: m.pos.start_col,
            end: m.pos.end_col,
            content: &src_line[(m.pos.start_col as usize)..(m.pos.end_col as usize)],
            highlight: Highlight::from_match(&m.kind),
        })
    }
}

/// The novel positions on each line, in their order in `matches`.
fn novel_matches_by_line(matches: &[MatchedPos]) -> DftHashMap<LineNumber, Vec<&MatchedPos>> {
    let mut by_line: DftHashMap<LineNumber, Vec<&MatchedPos>> = DftHashMap::default();
    for m in matches.iter().filter(|m| m.kind.is_novel()) {
        by_line.entry(m.pos.line).or_default().push(m);
    }
    by_line
}

#[cfg(test)]
mod tests {
    use line_numbers::SingleLineSpan;
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::parse::syntax::{MatchKind, TokenKind};

    #[test]
    fn test_novel_matches_by_line() {
        let highlight = TokenKind::Delimiter;
        let pos = |line: u32, start_col| SingleLineSpan {
            line: line.into(),
            start_col,
            end_col: start_col + 1,
        };
        let novel = |line, start_col| MatchedPos {
            kind: MatchKind::Novel { highlight },
            pos: pos(line, start_col),
        };
        let unchanged = |line, start_col| MatchedPos {
            kind: MatchKind::UnchangedToken {
                highlight,
                self_pos: vec![pos(line, start_col)],
                opposite_pos: vec![pos(line, start_col)],
            },
            pos: pos(line, start_col),
        };

        let matches = [
            novel(1, 0),
            unchanged(1, 2),
            novel(1, 4),
            unchanged(2, 0),
            novel(3, 0),
            novel(1, 6),
        ];
        let by_line = novel_matches_by_line(&matches);

        assert_eq!(by_line.len(), 2);
        assert_eq!(
            by_line[&LineNumber(1)],
            vec![&matches[0], &matches[2], &matches[5]]
        );
        assert_eq!(by_line[&LineNumber(3)], vec![&matches[4]]);
    }
}
