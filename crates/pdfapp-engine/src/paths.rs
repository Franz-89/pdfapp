//! Paths for qpdf, which on Windows takes less than the disk does.

use std::borrow::Cow;
use std::path::Path;

/// The path as qpdf can open it, or `None` when it cannot: on Windows a name may not be a text,
/// and qpdf takes only texts. Then the document goes through the memory.
pub(crate) fn for_qpdf(path: &Path) -> Option<Cow<'_, Path>> {
    if !cfg!(windows) {
        return Some(path.into());
    }
    // Whole, and without `..`: in a path that says that it is long they would be names.
    let whole = std::path::absolute(path).ok();
    let whole = whole.as_deref().unwrap_or(path).to_str()?;
    Some(long(whole).map_or(path.into(), |long| Cow::Owned(long.into())))
}

/// `path` must be whole. More than 260 characters are taken only when the path says so at its start. The standard
/// library does it by itself, qpdf does not.
fn long(path: &str) -> Option<String> {
    // Names are added after it, such as for a new file.
    const SHORT: usize = 240;
    const LONG: &str = r"\\?\";
    let units = path.encode_utf16().count();
    if units < SHORT || path.starts_with(LONG) {
        return None;
    }
    // What says that it is long is then taken as it is.
    let path = path.replace('/', r"\");
    match path.strip_prefix(r"\\") {
        Some(share) => Some(format!(r"{LONG}UNC\{share}")),
        None if path.as_bytes().get(1) == Some(&b':') => Some(format!("{LONG}{path}")),
        None => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_long_paths_change() {
        let name = "x".repeat(250);
        assert_eq!(long(r"C:\a.pdf"), None);
        let disk = format!(r"C:\{name}\a.pdf");
        assert_eq!(long(&disk), Some(format!(r"\\?\{disk}")));
        let slashes = format!("C:/{name}/a.pdf");
        assert_eq!(long(&slashes), Some(format!(r"\\?\{disk}")));
        let share = long(&format!(r"\\server\share\{name}"));
        assert_eq!(share, Some(format!(r"\\?\UNC\server\share\{name}")));
        assert_eq!(long(&format!(r"\\?\{disk}")), None);
        assert_eq!(long(&name), None, "it is not whole");
    }
}
