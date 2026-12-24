//! Manipulate lines of text and groups of lines.

use std::borrow::Cow;
use std::ops::Sub;

use line_numbers::LineNumber;

pub(crate) fn format_line_num(line_num: LineNumber) -> String {
    format!("{} ", line_num.display())
}

pub(crate) fn format_line_num_padded(line_num: LineNumber, column_width: usize) -> String {
    format!(
        "{:width$} ",
        line_num.as_usize() + 1,
        width = column_width - 1
    )
}

/// Return the length of `s` in bytes.
///
/// This is a trivial wrapper to make it clear when we want bytes not
/// codepoints.
pub(crate) fn byte_len(s: &str) -> usize {
    s.len()
}

pub(crate) trait MaxLine {
    fn max_line(&self) -> LineNumber;
}

impl<S: AsRef<str>> MaxLine for S {
    fn max_line(&self) -> LineNumber {
        (self
            .as_ref()
            .trim_end() // Remove extra trailing whitespaces.
            .split('\n') // Split by `\n` to calculate lines.
            .count() as u32)
            .sub(1) // Sub 1 to make zero-indexed LineNumber
            .into()
    }
}

/// Split `s` on \n or \r\n. Always yields at least one item. Each line
/// does not include the trailing newline.
///
/// This differs from `str::lines`, which considers `""` to be zero
/// lines and `"foo\n"` to be one line.
pub(crate) fn split_on_newlines(s: &str) -> impl Iterator<Item = &str> {
    s.split('\n').map(|l| {
        if let Some(l) = l.strip_suffix('\r') {
            l
        } else {
            l
        }
    })
}

/// Normalize the newlines in `src` before we parse or diff it.
///
/// If `strip_cr` is set, remove every carriage return, so files with
/// CRLF line endings are treated the same as files with LF.
///
/// Then ensure `src` has a trailing newline, unless it's empty. This
/// is important when textually diffing files that don't have a
/// trailing newline, e.g. "foo\nbar\n" versus "foo". We want to
/// consider `foo` to be unchanged in this case.
///
/// Theoretically a tree-sitter parser could change its AST due to the
/// additional trailing newline, but it seems vanishingly unlikely.
pub(crate) fn normalize_newlines(src: &str, strip_cr: bool) -> Cow<'_, str> {
    let mut src = Cow::Borrowed(src);
    if strip_cr && src.contains('\r') {
        src.to_mut().retain(|c| c != '\r');
    }
    if !src.is_empty() && !src.ends_with('\n') {
        src.to_mut().push('\n');
    }
    src
}

pub(crate) fn is_all_whitespace(s: &str) -> bool {
    s.chars().all(|c| c.is_whitespace())
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn str_max_line() {
        let line: String = "foo\nbar".into();
        assert_eq!(line.max_line().0, 1);
    }

    #[test]
    fn empty_str_max_line() {
        let line: String = "".into();
        assert_eq!(line.max_line().0, 0);
    }

    #[test]
    fn str_max_line_trailing_newline() {
        let line: String = "foo\nbar\n".into();
        assert_eq!(line.max_line().0, 1);
    }

    #[test]
    fn str_max_line_extra_trailing_newline() {
        let line: String = "foo\nbar\n\n".into();
        assert_eq!(line.max_line().0, 1);
    }

    #[test]
    fn test_split_line_empty() {
        assert_eq!(split_on_newlines("").collect::<Vec<_>>(), vec![""]);
    }

    #[test]
    fn test_split_line_single() {
        assert_eq!(split_on_newlines("foo").collect::<Vec<_>>(), vec!["foo"]);
    }

    #[test]
    fn test_split_line_with_newline() {
        assert_eq!(
            split_on_newlines("foo\nbar").collect::<Vec<_>>(),
            vec!["foo", "bar"]
        );
    }

    #[test]
    fn test_split_line_with_crlf() {
        assert_eq!(
            split_on_newlines("foo\r\nbar").collect::<Vec<_>>(),
            vec!["foo", "bar"]
        );
    }

    #[test]
    fn test_split_line_with_trailing_newline() {
        assert_eq!(
            split_on_newlines("foo\nbar\n").collect::<Vec<_>>(),
            vec!["foo", "bar", ""]
        );
    }

    #[test]
    fn test_normalize_newlines_strips_cr() {
        assert_eq!(normalize_newlines("foo\r\nbar\r\n", true), "foo\nbar\n");
    }

    #[test]
    fn test_normalize_newlines_keeps_cr() {
        assert_eq!(
            normalize_newlines("foo\r\nbar\r\n", false),
            "foo\r\nbar\r\n"
        );
    }

    #[test]
    fn test_normalize_newlines_adds_trailing_newline() {
        assert_eq!(normalize_newlines("foo", true), "foo\n");
        assert_eq!(normalize_newlines("foo\r", true), "foo\n");
    }

    #[test]
    fn test_normalize_newlines_empty() {
        assert_eq!(normalize_newlines("", true), "");
        // Carriage returns are removed before checking for a trailing
        // newline, so this is empty too.
        assert_eq!(normalize_newlines("\r", true), "");
    }

    #[test]
    fn test_is_all_whitespace() {
        assert!(is_all_whitespace(" \n\t"));
    }
}
