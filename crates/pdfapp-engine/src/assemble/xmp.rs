//! The metadata of the document, written in XML.

/// Removes the statement that the document is PDF/A, which is not checked for the result.
/// `None` when it cannot be removed.
pub fn without_pdfa(xmp: &[u8]) -> Option<Vec<u8>> {
    const PREFIX: &[u8] = b"pdfaid:";
    let mut text = xmp.to_vec();
    let mut from = 0;
    while let Some(found) = find(&text[from..], PREFIX) {
        let start = from + found;
        let name_len = text[start..]
            .iter()
            .position(|&byte| byte.is_ascii_whitespace() || b"=/><".contains(&byte))?;
        let name = text[start..start + name_len].to_vec();
        let after = start + name_len;
        let (begin, end) = match text[..start].last()? {
            // <pdfaid:part>1</pdfaid:part>
            b'<' => {
                let tag_end = after + find(&text[after..], b">")?;
                let end = if text[tag_end - 1] == b'/' {
                    tag_end + 1
                } else {
                    let close = [b"</", name.as_slice(), b">"].concat();
                    tag_end + find(&text[tag_end..], &close)? + close.len()
                };
                (start - 1, end)
            }
            // pdfaid:part="1"
            byte if byte.is_ascii_whitespace() => {
                let open = after + text[after..].iter().position(|b| b"\"'".contains(b))?;
                let close = text[open + 1..].iter().position(|&b| b == text[open])?;
                (start, open + close + 2)
            }
            // The description of the prefix itself, or a text about it.
            _ => {
                from = after;
                continue;
            }
        };
        text.drain(begin..end);
        from = begin;
    }
    find(&text, b"pdfaid:part").is_none().then_some(text)
}

fn find(text: &[u8], what: &[u8]) -> Option<usize> {
    text.windows(what.len()).position(|bytes| bytes == what)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn check(before: &str, after: &str) {
        let result = without_pdfa(before.as_bytes()).unwrap();
        assert_eq!(String::from_utf8(result).unwrap(), after);
    }

    #[test]
    fn the_statement_is_removed_in_both_forms() {
        check(
            "<a><pdfaid:part>1</pdfaid:part><pdfaid:conformance>B</pdfaid:conformance><b/></a>",
            "<a><b/></a>",
        );
        check(
            "<a xmlns:pdfaid=\"x\" pdfaid:part=\"2\" pdfaid:conformance='B' c=\"d\"/>",
            "<a xmlns:pdfaid=\"x\"   c=\"d\"/>",
        );
        check("<a><pdfaid:part/></a>", "<a></a>");
        check("<a>nothing</a>", "<a>nothing</a>");
    }

    #[test]
    fn a_broken_text_is_refused() {
        assert_eq!(without_pdfa(b"<a><pdfaid:part>1"), None);
        assert_eq!(without_pdfa(b"<a pdfaid:part=\"1"), None);
    }
}
