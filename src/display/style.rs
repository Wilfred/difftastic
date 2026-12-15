//! Apply colours and styling to strings.

use std::cmp::{max, min};

use line_numbers::{LineNumber, SingleLineSpan};
use owo_colors::{OwoColorize, Style};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::constants::Side;
use crate::hash::DftHashMap;
use crate::hunk_context::{
    signature_diff, signature_segments, HunkContext, SignatureChange, SignatureSegment,
};
use crate::lines::{byte_len, split_on_newlines};
use crate::options::DisplayOptions;
use crate::parse::syntax::{AtomKind, MatchKind, MatchedPos, StringKind, TokenKind};
use crate::summary::FileFormat;

#[derive(Clone, Copy, Debug)]
pub(crate) enum BackgroundColor {
    Dark,
    Light,
}

impl BackgroundColor {
    pub(crate) fn is_dark(self) -> bool {
        matches!(self, Self::Dark)
    }
}

/// Find the largest byte offset in `s` that gives the longest
/// starting substring whose display width does not exceed `width`.
///
/// If `s` contains full-width Unicode characters, or emoji, or tabs,
/// its display width may be less than `width`.
fn byte_offset_for_width(s: &str, width: usize, tab_width: usize) -> usize {
    let mut current_offset = 0;
    let mut current_width = 0;

    for (offset, ch) in s.char_indices() {
        current_offset = offset;

        let char_width = if ch == '\t' {
            tab_width
        } else {
            ch.width().unwrap_or(0)
        };
        current_width += char_width;

        if current_width > width {
            break;
        }
    }

    current_offset
}

fn substring_by_byte(s: &str, start: usize, end: usize) -> &str {
    &s[start..end]
}

fn substring_by_byte_replace_tabs(s: &str, start: usize, end: usize, tab_width: usize) -> String {
    let s = s[start..end].to_string();
    s.replace('\t', &" ".repeat(tab_width))
}

pub(crate) fn width_respecting_tabs(s: &str, tab_width: usize) -> usize {
    let display_width = s.width();

    let tab_count = s.matches('\t').count();
    // "\t".width() is 1 on 0.1.13 and 0.2.x of unicode-width, but
    // "\t".width() is 0 on <=0.1.12 and 0.1.14 of unicode-width. Be
    // defensive against both cases.
    let tab_display_width_extra = tab_count * (tab_width - "\t".width());

    display_width + tab_display_width_extra
}

/// Split a string into parts whose display length does not
/// exceed `max_width`.
///
/// If any part has a display width less than `max_width`, also
/// specify the number of spaces required to pad the part to reach the
/// desired width.
///
/// ```
/// split_string_by_width("fooba", 3, TAB_WIDTH) // vec![("foo", 0), ("ba", 1)]
/// ```
fn split_string_by_width(s: &str, max_width: usize, tab_width: usize) -> Vec<(&str, usize)> {
    let mut parts: Vec<(&str, usize)> = vec![];
    let mut s = s;

    // Optimisation: width_respecting_tabs() walks the whole string,
    // which is slow when we have files with massive lines.
    //
    // A single character (grapheme) in UTF-8 can be 1, 2, 3 or 4
    // bytes. A character's display width can be 0 (control
    // characters), 1 (the typical case), 2 (e.g. fullwidth characters
    // in Chinese, Japanese and Korean) or 4 (the default width for
    // tabs in difftastic).
    //
    // Ignoring control characters, this means an n-byte UTF-8 string
    // has a display width of at least n/4 characters. Check that case
    // first, because it's a cheap conservative calculation.
    while s.len() / 4 > max_width || width_respecting_tabs(s, tab_width) > max_width {
        let offset = byte_offset_for_width(s, max_width, tab_width);

        let part = substring_by_byte(s, 0, offset);
        s = substring_by_byte(s, offset, s.len());

        let part_width = width_respecting_tabs(part, tab_width);
        let padding = if part_width < max_width {
            max_width - part_width
        } else {
            0
        };
        parts.push((part, padding));
    }

    if parts.is_empty() || !s.is_empty() {
        parts.push((s, max_width - width_respecting_tabs(s, tab_width)));
    }

    parts
}

/// Return a copy of `src` with all the tab characters replaced by
/// `tab_width` strings.
pub(crate) fn replace_tabs(src: &str, tab_width: usize) -> String {
    let tab_as_spaces = " ".repeat(tab_width);
    src.replace('\t', &tab_as_spaces)
}

/// Split `line` (from the source code) into multiple lines of
/// `max_len` (i.e. word wrapping), and apply `styles` to each part
/// according to its original position in `line`.
pub(crate) fn split_and_apply(
    line: &str,
    max_len: usize,
    tab_width: usize,
    styles: &[(SingleLineSpan, Style)],
    side: Side,
) -> Vec<String> {
    assert!(
        max_len > 0,
        "Splitting lines into pieces of length 0 will never terminate"
    );
    assert!(
        max_len > tab_width,
        "Parts must be big enough to hold at least one tab (max_len = {} tab_width = {})",
        max_len,
        tab_width
    );

    if styles.is_empty() && !line.trim().is_empty() {
        return split_string_by_width(line, max_len, tab_width)
            .into_iter()
            .map(|(part, pad)| {
                let part = replace_tabs(part, tab_width);

                let mut parts = String::with_capacity(part.len() + pad);
                parts.push_str(&part);

                if matches!(side, Side::Left) {
                    parts.push_str(&" ".repeat(pad));
                }
                parts
            })
            .collect();
    }

    let mut styled_parts = vec![];
    let mut part_start = 0;

    for (line_part, pad) in split_string_by_width(line, max_len, tab_width) {
        let mut res = String::with_capacity(line_part.len() + pad);
        let mut prev_style_end = 0;
        for (span, style) in styles {
            let start_col = span.start_col as usize;
            let end_col = span.end_col as usize;

            // The remaining spans are beyond the end of this line_part.
            if start_col >= part_start + byte_len(line_part) {
                break;
            }

            // If there's an unstyled gap before the next span.
            if start_col > part_start && prev_style_end < start_col {
                // Then append that text without styling.
                let unstyled_start = max(prev_style_end, part_start);
                res.push_str(&substring_by_byte_replace_tabs(
                    line_part,
                    unstyled_start - part_start,
                    start_col - part_start,
                    tab_width,
                ));
            }

            // Apply style to the substring in this span.
            if end_col > part_start {
                let span_s = substring_by_byte_replace_tabs(
                    line_part,
                    max(0, span.start_col as isize - part_start as isize) as usize,
                    min(byte_len(line_part), end_col - part_start),
                    tab_width,
                );
                res.push_str(&span_s.style(*style).to_string());
            }
            prev_style_end = end_col;
        }

        // Ensure that prev_style_end is at least at the start of this
        // line_part.
        if prev_style_end < part_start {
            prev_style_end = part_start;
        }

        // Unstyled text after the last span.
        if prev_style_end < part_start + byte_len(line_part) {
            let span_s = &substring_by_byte_replace_tabs(
                line_part,
                prev_style_end - part_start,
                byte_len(line_part),
                tab_width,
            );
            res.push_str(span_s);
        }

        if matches!(side, Side::Left) {
            res.push_str(&" ".repeat(pad));
        }

        styled_parts.push(res);
        part_start += byte_len(line_part);
    }

    styled_parts
}

/// Return a copy of `line` with styles applied to all the spans
/// specified.
fn apply_line(line: &str, styles: &[(SingleLineSpan, Style)]) -> String {
    let line_bytes = byte_len(line);
    let mut styled_line = String::with_capacity(line.len());
    let mut i = 0;
    for (span, style) in styles {
        let start_col = span.start_col as usize;
        let end_col = span.end_col as usize;

        // The remaining spans are beyond the end of this line. This
        // occurs when we truncate the line to fit on the display.
        if start_col >= line_bytes {
            break;
        }

        // Unstyled text before the next span.
        if i < start_col {
            styled_line.push_str(substring_by_byte(line, i, start_col));
        }

        // Apply style to the substring in this span.
        let span_s = substring_by_byte(line, start_col, min(line_bytes, end_col));
        styled_line.push_str(&span_s.style(*style).to_string());
        i = end_col;
    }

    // Unstyled text after the last span.
    if i < line_bytes {
        let span_s = substring_by_byte(line, i, line_bytes);
        styled_line.push_str(span_s);
    }
    styled_line
}

fn group_by_line(
    ranges: &[(SingleLineSpan, Style)],
) -> DftHashMap<LineNumber, Vec<(SingleLineSpan, Style)>> {
    let mut ranges_by_line: DftHashMap<_, Vec<_>> = DftHashMap::default();
    for range in ranges {
        if let Some(matching_ranges) = ranges_by_line.get_mut(&range.0.line) {
            (*matching_ranges).push(*range);
        } else {
            ranges_by_line.insert(range.0.line, vec![*range]);
        }
    }

    ranges_by_line
}

/// Apply the `Style`s to the spans specified. Return a vec of the
/// styled strings, including trailing newlines.
///
/// Tolerant against lines in `s` being shorter than the spans.
fn style_lines(lines: &[&str], styles: &[(SingleLineSpan, Style)]) -> Vec<String> {
    let mut ranges_by_line = group_by_line(styles);

    let mut styled_lines = Vec::with_capacity(lines.len());
    for (i, line) in lines.iter().enumerate() {
        let mut styled_line = String::with_capacity(line.len());
        let ranges = ranges_by_line
            .remove::<LineNumber>(&(i as u32).into())
            .unwrap_or_default();

        styled_line.push_str(&apply_line(line, &ranges));
        styled_line.push('\n');
        styled_lines.push(styled_line);
    }
    styled_lines
}

pub(crate) fn novel_style(style: Style, side: Side, background: BackgroundColor) -> Style {
    if background.is_dark() {
        match side {
            Side::Left => style.bright_red(),
            Side::Right => style.bright_green(),
        }
    } else {
        match side {
            Side::Left => style.red(),
            Side::Right => style.green(),
        }
    }
}

/// Merge spans where the end of one span matches the start of the
/// next span.
///
/// This reduces the number of ANSI character codes in the
/// output. This is negligible for performance, but makes regression
/// testing easier for difftastic.
///
/// The file compare.expected contains hashes of the output, so it
/// considers `<green>ab</green>` to be distinct from
/// `<green>a</green><green>b</green>`. Merging the spans normalises
/// the output to `<green>ab</green>`.
fn merge_adjacent(items: &[(SingleLineSpan, Style)]) -> Vec<(SingleLineSpan, Style)> {
    let mut merged: Vec<(SingleLineSpan, Style)> = vec![];
    let mut prev_item: Option<(SingleLineSpan, Style)> = None;

    for (span, style) in items.iter().copied() {
        match prev_item.take() {
            Some((mut prev_span, prev_style)) => {
                if prev_style == style
                    && prev_span.line == span.line
                    && prev_span.end_col == span.start_col
                {
                    prev_span.end_col = span.end_col;
                    prev_item = Some((prev_span, style));
                } else {
                    merged.push((prev_span, prev_style));
                    prev_item = Some((span, style));
                }
            }
            None => {
                prev_item = Some((span, style));
            }
        }
    }

    if let Some(last_item) = prev_item {
        merged.push(last_item);
    }

    merged
}

pub(crate) fn color_positions(
    side: Side,
    background: BackgroundColor,
    syntax_highlight: bool,
    file_format: &FileFormat,
    mps: &[MatchedPos],
) -> Vec<(SingleLineSpan, Style)> {
    let mut styles = vec![];
    for mp in mps {
        let mut style = Style::new();
        match mp.kind {
            MatchKind::UnchangedToken { highlight, .. } | MatchKind::Ignored { highlight } => {
                if syntax_highlight {
                    if let TokenKind::Atom(atom_kind) = highlight {
                        match atom_kind {
                            AtomKind::String(StringKind::StringLiteral) => {
                                style = if background.is_dark() {
                                    style.bright_magenta()
                                } else {
                                    style.magenta()
                                };
                            }
                            AtomKind::String(StringKind::Text) => {}
                            AtomKind::Comment => {
                                style = style.italic();
                                style = if background.is_dark() {
                                    style.bright_blue()
                                } else {
                                    style.blue()
                                };
                            }
                            AtomKind::Keyword | AtomKind::Type => {
                                style = style.bold();
                            }
                            AtomKind::TreeSitterError => style = style.purple(),
                            AtomKind::Normal | AtomKind::CanIgnore => {}
                        }
                    }
                }
            }
            MatchKind::Novel { highlight, .. } => {
                style = novel_style(style, side, background);
                if syntax_highlight
                    && matches!(
                        highlight,
                        TokenKind::Delimiter
                            | TokenKind::Atom(AtomKind::Keyword)
                            | TokenKind::Atom(AtomKind::Type)
                    )
                {
                    style = style.bold();
                }
                if matches!(highlight, TokenKind::Atom(AtomKind::Comment)) {
                    style = style.italic();
                }
            }
            MatchKind::NovelWord { highlight } => {
                style = novel_style(style, side, background).bold();

                // Underline novel words inside comments in code, but
                // don't apply it to every single line in plaintext.
                if matches!(file_format, FileFormat::SupportedLanguage(_)) {
                    style = style.underline();
                }

                if syntax_highlight && matches!(highlight, TokenKind::Atom(AtomKind::Comment)) {
                    style = style.italic();
                }
            }
            MatchKind::UnchangedPartOfNovelItem { highlight, .. } => {
                style = novel_style(style, side, background);
                if syntax_highlight && matches!(highlight, TokenKind::Atom(AtomKind::Comment)) {
                    style = style.italic();
                }
            }
        };
        styles.push((mp.pos, style));
    }

    merge_adjacent(&styles)
}

pub(crate) fn apply_colors(
    s: &str,
    side: Side,
    syntax_highlight: bool,
    file_format: &FileFormat,
    background: BackgroundColor,
    mps: &[MatchedPos],
) -> Vec<String> {
    let styles = color_positions(side, background, syntax_highlight, file_format, mps);
    let lines = split_on_newlines(s).collect::<Vec<_>>();
    style_lines(&lines, &styles)
}

fn apply_header_color(
    s: &str,
    use_color: bool,
    background: BackgroundColor,
    hunk_num: usize,
) -> String {
    if use_color {
        if hunk_num != 1 {
            s.to_owned()
        } else if background.is_dark() {
            s.bright_yellow().to_string()
        } else {
            s.yellow().to_string()
        }
        .bold()
        .to_string()
    } else {
        s.to_owned()
    }
}

/// Style `s` as a warning and write to stderr.
pub(crate) fn print_warning(s: &str, display_options: &DisplayOptions) {
    let prefix = if display_options.use_color {
        if display_options.background_color.is_dark() {
            "warning: ".bright_yellow().to_string()
        } else {
            "warning: ".yellow().to_string()
        }
        .bold()
        .to_string()
    } else {
        "warning: ".to_owned()
    };

    eprint!("{}", prefix);
    eprint!("{}\n\n", s);
}

/// Style `s` as an error and write to stderr.
pub(crate) fn print_error(s: &str, use_color: bool) {
    // TODO: this is inconsistent with print_warning regarding
    // arguments and trailing whitespace.
    let prefix = if use_color {
        "error: ".red().bold().to_string()
    } else {
        "error: ".to_owned()
    };

    eprintln!("{}{}", prefix, s);
}

pub(crate) fn apply_line_number_color(
    s: &str,
    is_novel: bool,
    side: Side,
    display_options: &DisplayOptions,
) -> String {
    if display_options.use_color {
        let mut style = Style::new();

        // The goal here is to choose a style for line numbers that is
        // visually distinct from content.
        if is_novel {
            // For changed lines, show the line number as red/green
            // and bold. This works well for syntactic diffs, where
            // most content is not bold.
            style = novel_style(style, side, display_options.background_color).bold();
        } else {
            // For unchanged lines, dim the line numbers so it's
            // clearly separate from the content.
            style = style.dimmed()
        }

        s.style(style).to_string()
    } else {
        s.to_owned()
    }
}

/// Truncate the aligned signature to the display width, keeping its
/// beginning.
fn truncate_signature(
    segments: &[SignatureSegment],
    max_width: usize,
    tab_width: usize,
) -> Vec<SignatureSegment> {
    let mut truncated = Vec::new();
    let mut remaining = max_width;
    for segment in segments {
        let width = width_respecting_tabs(&segment.text, tab_width);
        if width <= remaining {
            truncated.push(segment.clone());
            remaining -= width;
        } else {
            let end = byte_offset_for_width(&segment.text, remaining, tab_width);
            if end > 0 {
                truncated.push(SignatureSegment {
                    text: segment.text[..end].to_string(),
                    change: segment.change,
                });
            }
            break;
        }
    }
    truncated
}

/// Render the aligned signature with the removed tokens red, the added
/// tokens green and the unchanged parts dimmed.
fn style_signature(segments: &[SignatureSegment]) -> String {
    let mut styled = String::new();
    for segment in segments {
        styled.push_str(&match segment.change {
            SignatureChange::Equal => segment.text.clone().dimmed().to_string(),
            SignatureChange::Removed => segment.text.clone().red().to_string(),
            SignatureChange::Added => segment.text.clone().green().to_string(),
        });
    }
    styled
}

pub(crate) fn header(
    display_path: &str,
    extra_info: Option<&String>,
    hunk_num: usize,
    hunk_total: usize,
    file_format: &FileFormat,
    context: Option<&HunkContext>,
    display_options: &DisplayOptions,
) -> String {
    let divider = if hunk_total == 1 {
        "".to_owned()
    } else {
        format!("{}/{} --- ", hunk_num, hunk_total)
    };

    let display_path_pretty = apply_header_color(
        display_path,
        display_options.use_color,
        display_options.background_color,
        hunk_num,
    );

    // Show the function or type that contains the hunk instead of the
    // language name. When the two sides define different signatures, show
    // the signature with the removed tokens red and the added tokens green;
    // without colours, show the compact differing parts. The signature is
    // always drawn from its beginning and truncated to the display width, as
    // far as the path itself allows, even when the change falls past the
    // truncation.
    let tab_width = display_options.tab_width;
    let prefix_width =
        width_respecting_tabs(display_path, tab_width) + " --- ".len() + divider.len();
    let context_width = display_options
        .terminal_width
        .saturating_sub(prefix_width + 1);
    let fit = |context: &str| {
        if width_respecting_tabs(context, tab_width) <= context_width {
            context.to_string()
        } else {
            let end = byte_offset_for_width(context, context_width, tab_width);
            context[..end].to_string()
        }
    };
    let trailer = match context {
        Some(HunkContext::Changed { lhs, rhs }) if display_options.use_color => {
            let segments = signature_segments(lhs, rhs);
            let segments = truncate_signature(&segments, context_width, tab_width);
            format!(
                "{}{}",
                format!(" --- {}", divider).dimmed(),
                style_signature(&segments)
            )
        }
        _ => {
            let suffix = match context {
                Some(HunkContext::Same(context)) => fit(context),
                Some(HunkContext::Changed { lhs, rhs }) => {
                    let diff = signature_diff(lhs, rhs);
                    if width_respecting_tabs(&diff, tab_width) <= context_width {
                        diff
                    } else {
                        fit(rhs)
                    }
                }
                None => file_format.to_string(),
            };
            let mut trailer = format!(" --- {}{}", divider, suffix);
            if display_options.use_color {
                trailer = trailer.dimmed().to_string();
            }
            trailer
        }
    };

    match extra_info {
        Some(extra_info) if hunk_num == 1 => {
            let mut extra_info = extra_info.clone();
            if display_options.use_color {
                extra_info = extra_info.dimmed().to_string();
            }

            format!("{}{}\n{}", display_path_pretty, trailer, extra_info)
        }
        _ => {
            format!("{}{}", display_path_pretty, trailer)
        }
    }
}

#[cfg(test)]
mod tests {
    const TAB_WIDTH: usize = 2;

    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn split_string_simple() {
        assert_eq!(
            split_string_by_width("fooba", 3, TAB_WIDTH),
            vec![("foo", 0), ("ba", 1)]
        );
    }

    /// Widths must match the columns occupied once tabs are expanded,
    /// otherwise side-by-side display pads the left column wrongly.
    #[test]
    fn test_width_respecting_tabs() {
        for tab_width in [1, 2, 4, 8] {
            for s in ["", "x", "\t", "\tx", "\t\tx", "x\ty\tz", "\t一个\t"] {
                assert_eq!(
                    width_respecting_tabs(s, tab_width),
                    replace_tabs(s, tab_width).width(),
                    "width of {:?} with tab width {}",
                    s,
                    tab_width
                );
            }
        }
    }

    #[test]
    fn header_context_fits_display_width() {
        let display_options = DisplayOptions {
            terminal_width: 40,
            ..DisplayOptions::default()
        };
        let context = HunkContext::Same(
            "def 这是一个非常长的中文函数名称(参数一, 参数二, 参数三):".to_string(),
        );
        let header = header(
            "old.py",
            None,
            1,
            1,
            &FileFormat::PlainText,
            Some(&context),
            &display_options,
        );
        assert!(header.width() <= display_options.terminal_width);
    }

    #[test]
    fn header_path_reserves_display_width() {
        let display_options = DisplayOptions {
            terminal_width: 60,
            ..DisplayOptions::default()
        };
        let path = "一个汉字两列宽的路径名称";
        let context = HunkContext::Same("fn foo_bar_baz_qux()".to_string());
        let header = header(
            path,
            None,
            1,
            1,
            &FileFormat::PlainText,
            Some(&context),
            &display_options,
        );
        assert!(header.ends_with("fn foo_bar_baz_qux()"));
    }

    #[test]
    fn header_shows_changed_signature_diff() {
        let display_options = DisplayOptions {
            terminal_width: 80,
            ..DisplayOptions::default()
        };
        let context = HunkContext::Changed {
            lhs: "int foo(int x)".to_string(),
            rhs: "int bar(int x)".to_string(),
        };
        let header = header(
            "old.c",
            None,
            1,
            1,
            &FileFormat::PlainText,
            Some(&context),
            &display_options,
        );
        assert!(header.ends_with("foo -> bar"));
    }

    #[test]
    fn header_truncates_a_long_compact_diff_to_the_new_signature() {
        let display_options = DisplayOptions {
            terminal_width: 40,
            ..DisplayOptions::default()
        };
        let context = HunkContext::Changed {
            lhs: "int foo_with_a_very_long_name_one(x)".to_string(),
            rhs: "int bar_with_a_very_long_name_two(x)".to_string(),
        };
        let header = header(
            "old.c",
            None,
            1,
            1,
            &FileFormat::PlainText,
            Some(&context),
            &display_options,
        );
        // The compact diff does not fit, so the new signature is fitted to
        // the width and the old name is dropped.
        assert!(!header.contains("foo_with"));
        assert!(header.contains("bar_with_a"));
    }

    fn strip_ansi(src: &str) -> String {
        let mut out = String::new();
        let mut chars = src.chars().peekable();
        while let Some(ch) = chars.next() {
            if ch == '\u{1b}' && chars.peek() == Some(&'[') {
                chars.next();
                for ch in chars.by_ref() {
                    if ch.is_ascii_alphabetic() {
                        break;
                    }
                }
            } else {
                out.push(ch);
            }
        }
        out
    }

    #[test]
    fn header_colors_changed_signature_parts() {
        let display_options = DisplayOptions {
            terminal_width: 80,
            use_color: true,
            ..DisplayOptions::default()
        };
        let context = HunkContext::Changed {
            lhs: "int foo(int x)".to_string(),
            rhs: "int bar(int x)".to_string(),
        };
        let header = header(
            "old.c",
            None,
            1,
            1,
            &FileFormat::PlainText,
            Some(&context),
            &display_options,
        );
        assert!(header.contains("\u{1b}[31m"));
        assert!(header.contains("\u{1b}[32m"));
        assert_eq!(strip_ansi(&header), "old.c --- int foo bar(int x)");
    }

    #[test]
    fn header_truncates_colored_signature_to_width() {
        let display_options = DisplayOptions {
            terminal_width: 30,
            use_color: true,
            ..DisplayOptions::default()
        };
        let context = HunkContext::Changed {
            lhs: "int very_long_function_name(int first_parameter)".to_string(),
            rhs: "int other_long_function_name(int first_parameter)".to_string(),
        };
        let header = header(
            "old.c",
            None,
            1,
            1,
            &FileFormat::PlainText,
            Some(&context),
            &display_options,
        );
        assert!(strip_ansi(&header).width() <= display_options.terminal_width);
    }

    #[test]
    fn header_keeps_the_beginning_of_a_long_signature() {
        let display_options = DisplayOptions {
            terminal_width: 40,
            use_color: true,
            ..DisplayOptions::default()
        };
        let context = HunkContext::Changed {
            lhs: "fn long_signature(alpha: i32, beta: i32, gamma: i32, delta: i32)".to_string(),
            rhs: "fn long_signature(alpha: i32, beta: i32, gamma: i32, delta: i64)".to_string(),
        };
        let header = header(
            "old.c",
            None,
            1,
            1,
            &FileFormat::PlainText,
            Some(&context),
            &display_options,
        );
        let visible = strip_ansi(&header);
        assert!(visible.starts_with("old.c --- fn long_signature("));
        assert!(!visible.contains('…'));
        assert!(visible.width() <= display_options.terminal_width);
    }

    #[test]
    fn header_changed_signature_falls_back_to_new_signature() {
        let display_options = DisplayOptions {
            terminal_width: 20,
            ..DisplayOptions::default()
        };
        let context = HunkContext::Changed {
            lhs: "short()".to_string(),
            rhs: "much_longer_signature(int a, int b)".to_string(),
        };
        let header = header(
            "old.c",
            None,
            1,
            1,
            &FileFormat::PlainText,
            Some(&context),
            &display_options,
        );
        assert!(header.width() <= display_options.terminal_width);
        assert!(!header.contains(" -> "));
    }

    #[test]
    fn split_string_unicode() {
        assert_eq!(
            split_string_by_width("ab📦def", 4, TAB_WIDTH),
            vec![("ab📦", 0), ("def", 1)]
        );
    }

    #[test]
    fn test_combining_char() {
        assert_eq!(
            split_string_by_width("aabbcc\u{300}x", 6, TAB_WIDTH),
            vec![("aabbcc\u{300}", 0), ("x", 5)],
        );
    }

    #[test]
    fn split_string_cjk() {
        assert_eq!(
            split_string_by_width("一个汉字两列宽", 8, TAB_WIDTH),
            vec![("一个汉字", 0), ("两列宽", 2)]
        );
    }

    #[test]
    fn split_string_cjk2() {
        assert_eq!(
            split_string_by_width("你好啊", 5, TAB_WIDTH),
            vec![("你好", 1), ("啊", 3)]
        );
    }

    #[test]
    fn test_split_and_apply() {
        let res = split_and_apply(
            "foo",
            3,
            TAB_WIDTH,
            &[(
                SingleLineSpan {
                    line: 0.into(),
                    start_col: 0,
                    end_col: 3,
                },
                Style::new(),
            )],
            Side::Left,
        );
        assert_eq!(res, vec!["foo"])
    }

    #[test]
    fn test_split_and_apply_trailing_text() {
        let res = split_and_apply(
            "foobar",
            6,
            TAB_WIDTH,
            &[(
                SingleLineSpan {
                    line: 0.into(),
                    start_col: 0,
                    end_col: 3,
                },
                Style::new(),
            )],
            Side::Left,
        );
        assert_eq!(res, vec!["foobar"])
    }

    #[test]
    fn test_split_and_apply_gap_between_styles_on_wrap_boundary() {
        let res = split_and_apply(
            "foobar",
            3,
            TAB_WIDTH,
            &[
                (
                    SingleLineSpan {
                        line: 0.into(),
                        start_col: 0,
                        end_col: 2,
                    },
                    Style::new(),
                ),
                (
                    SingleLineSpan {
                        line: 0.into(),
                        start_col: 4,
                        end_col: 6,
                    },
                    Style::new(),
                ),
            ],
            Side::Left,
        );
        assert_eq!(res, vec!["foo", "bar"])
    }

    #[test]
    fn test_split_and_apply_trailing_text_newline() {
        let res = split_and_apply(
            "foobar      ",
            6,
            TAB_WIDTH,
            &[(
                SingleLineSpan {
                    line: 0.into(),
                    start_col: 0,
                    end_col: 3,
                },
                Style::new(),
            )],
            Side::Left,
        );
        assert_eq!(res, vec!["foobar", "      "])
    }
}
