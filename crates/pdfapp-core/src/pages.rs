//! Page numbers written by people, turned into 0-based indexes.

use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

use crate::error::{ErrorCode, PdfError};

/// One page of the result, taken from one of the input files.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PageRef {
    /// 0-based index of the input file.
    pub source: u32,
    /// 0-based index of the page in that file.
    pub page: u32,
    /// Clockwise degrees added to the page's own rotation: 0, 90, 180 or 270.
    pub rotate: u16,
}

/// The pages in `1-3, 5, 8-`, 0-based, in the order written. A page written twice is there
/// twice. `8-` goes to the last page.
pub fn parse_ranges(text: &str, page_count: u32) -> Result<Vec<u32>, PdfError> {
    Ok(parse_groups(text, page_count)?
        .into_iter()
        .flatten()
        .collect())
}

/// Like [`parse_ranges`], but keeps apart what the commas separate.
pub fn parse_groups(text: &str, page_count: u32) -> Result<Vec<RangeInclusive<u32>>, PdfError> {
    parse(text)?
        .into_iter()
        .map(|part| {
            let last = part.last.unwrap_or(page_count.max(part.first));
            if last > page_count {
                let missing = if part.first > page_count {
                    part.first
                } else {
                    last
                };
                return Err(out_of_range(missing, page_count));
            }
            Ok(part.first - 1..=last - 1)
        })
        .collect()
}

/// Checks everything that can be checked before knowing how many pages there are.
pub fn check_ranges(text: &str) -> Result<(), PdfError> {
    parse(text).map(drop)
}

/// The error for a page the document does not have. `page` is 1-based.
pub fn out_of_range(page: u32, page_count: u32) -> PdfError {
    PdfError::new(
        ErrorCode::PageOutOfRange,
        format!("page {page} of {page_count}"),
    )
    .arg(page)
    .arg(page_count)
}

/// 1-based, as written.
struct Part {
    first: u32,
    /// `None` for an open interval such as `8-`.
    last: Option<u32>,
}

fn parse(text: &str) -> Result<Vec<Part>, PdfError> {
    text.split(',').map(|part| parse_part(part, text)).collect()
}

fn parse_part(part: &str, whole: &str) -> Result<Part, PdfError> {
    let part = part.trim();
    // Between two commas there is nothing to point at: show the whole text.
    let shown = if part.is_empty() { whole.trim() } else { part };
    let syntax = || {
        PdfError::new(
            ErrorCode::PageRangeSyntax,
            format!("not a page range: {shown:?}"),
        )
        .arg(shown)
    };
    let number = |digits: &str| -> Result<u32, PdfError> {
        let digits = digits.trim();
        // `parse` alone would also accept "+3".
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return Err(syntax());
        }
        match digits.parse() {
            Ok(0) => Err(PdfError::new(ErrorCode::PageRangeSyntax, "page 0").arg(shown)),
            // Too large for any document. It is reported like every other missing page.
            Err(_) => Ok(u32::MAX),
            Ok(number) => Ok(number),
        }
    };

    // Phones and word processors turn a hyphen into a dash.
    let Some((first, last)) = part.split_once(['-', '\u{2013}', '\u{2014}']) else {
        let page = number(part)?;
        return Ok(Part {
            first: page,
            last: Some(page),
        });
    };
    let first = number(first)?;
    if last.trim().is_empty() {
        return Ok(Part { first, last: None });
    }
    let last = number(last)?;
    if last < first {
        return Err(PdfError::new(
            ErrorCode::PageRangeReversed,
            format!("{first} comes after {last}"),
        )
        .arg(shown)
        .arg(format!("{last}-{first}")));
    }
    Ok(Part {
        first,
        last: Some(last),
    })
}

/// More pages than any real request: it stops `1-4000000000` from filling the memory.
const MAX_LISTED: usize = 1_000_000;

/// The list of pages for "organize" written as text: `1-3, 5r90, 2:1`.
///
/// Each element is `file:pages` followed by an optional `r90`, `r180` or `r270`. Without
/// `file:` it is the first file. Open intervals are not accepted, because the number of pages
/// is not known here.
pub fn parse_page_list(text: &str) -> Result<Vec<PageRef>, PdfError> {
    let mut pages = Vec::new();
    for element in text.split(',') {
        let shown = if element.trim().is_empty() {
            text.trim()
        } else {
            element.trim()
        };
        let syntax = || {
            PdfError::new(
                ErrorCode::PageRangeSyntax,
                format!("not a list of pages: {shown:?}"),
            )
            .arg(shown)
        };
        let (source, rest) = match element.split_once(':') {
            None => (1, element),
            Some((source, rest)) => (source.trim().parse::<u32>().map_err(|_| syntax())?, rest),
        };
        let (range, rotate) = match rest.split_once(['r', 'R']) {
            None => (rest, 0),
            Some((range, angle)) => match angle.trim() {
                "90" => (range, 90),
                "180" => (range, 180),
                "270" => (range, 270),
                _ => return Err(syntax()),
            },
        };
        let part = parse_part(range, element)?;
        let (Some(source), Some(last)) = (source.checked_sub(1), part.last) else {
            return Err(syntax());
        };
        if (last - part.first) as usize >= MAX_LISTED - pages.len().min(MAX_LISTED) {
            return Err(syntax());
        }
        pages.extend((part.first..=last).map(|page| PageRef {
            source,
            page: page - 1,
            rotate,
        }));
    }
    Ok(pages)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failure(text: &str) -> (ErrorCode, Vec<String>) {
        let error = parse_ranges(text, 12).unwrap_err();
        (error.code, error.args)
    }

    #[test]
    fn pages_keep_the_order_written() {
        assert_eq!(parse_ranges("1-3, 5, 8-", 9).unwrap(), [0, 1, 2, 4, 7, 8]);
        assert_eq!(parse_ranges("5,1-2,5", 9).unwrap(), [4, 0, 1, 4]);
        assert_eq!(parse_ranges(" 2 - 3 ", 9).unwrap(), [1, 2]);
        assert_eq!(parse_ranges("1-", 3).unwrap(), [0, 1, 2]);
        assert_eq!(parse_ranges("9-", 9).unwrap(), [8]);
        assert_eq!(parse_ranges("2\u{2013}3", 9).unwrap(), [1, 2]);
    }

    #[test]
    fn groups_follow_the_commas() {
        assert_eq!(parse_groups("1-3,5,8-", 9).unwrap(), [0..=2, 4..=4, 7..=8]);
    }

    #[test]
    fn a_wrong_range_says_which_part_is_wrong() {
        use ErrorCode::*;
        let args = |values: &[&str]| values.iter().map(|v| v.to_string()).collect::<Vec<_>>();
        assert_eq!(failure("1,8-3"), (PageRangeReversed, args(&["8-3", "3-8"])));
        assert_eq!(failure("1-999"), (PageOutOfRange, args(&["999", "12"])));
        assert_eq!(failure("13-"), (PageOutOfRange, args(&["13", "12"])));
        assert_eq!(failure("20-30"), (PageOutOfRange, args(&["20", "12"])));
        assert_eq!(failure("0"), (PageRangeSyntax, args(&["0"])));
        assert_eq!(failure("0-3"), (PageRangeSyntax, args(&["0-3"])));
        assert_eq!(failure("1,,2"), (PageRangeSyntax, args(&["1,,2"])));
        assert_eq!(failure(""), (PageRangeSyntax, args(&[""])));
        for text in [
            "-3", "a", "1-2-3", "+3", "1;2", "1,", "-", "1.5", "\u{0663}",
        ] {
            assert_eq!(failure(text).0, PageRangeSyntax, "{text}");
        }
        assert_eq!(failure("99999999999999999999").0, PageOutOfRange);
    }

    #[test]
    fn the_syntax_is_checked_without_a_document() {
        assert!(check_ranges("1-3, 5, 8-").is_ok());
        assert!(check_ranges("1-999999").is_ok());
        assert_eq!(
            check_ranges("8-3").unwrap_err().code,
            ErrorCode::PageRangeReversed
        );
    }

    #[test]
    fn no_page_exists_in_an_empty_document() {
        assert_eq!(
            parse_ranges("1-", 0).unwrap_err().code,
            ErrorCode::PageOutOfRange
        );
    }

    #[test]
    fn page_lists_name_files_and_rotations() {
        let page = |source, page, rotate| PageRef {
            source,
            page,
            rotate,
        };
        assert_eq!(
            parse_page_list("3, 1-2r90, 2:1").unwrap(),
            [page(0, 2, 0), page(0, 0, 90), page(0, 1, 90), page(1, 0, 0)]
        );
        for text in ["", "1,,2", "0:1", "1r45", "1r", "8-", "x:1", "1-4000000000"] {
            assert_eq!(
                parse_page_list(text).unwrap_err().code,
                ErrorCode::PageRangeSyntax,
                "{text}"
            );
        }
        assert_eq!(
            parse_page_list("3-1").unwrap_err().code,
            ErrorCode::PageRangeReversed
        );
    }
}
