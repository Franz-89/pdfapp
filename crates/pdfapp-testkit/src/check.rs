use std::path::Path;

use qpdf::{
    EncryptionParams, EncryptionParamsR4, EncryptionParamsR6, PrintPermission, QPdf, QPdfArray,
    QPdfDictionary, QPdfObjectLike, QPdfObjectType, QPdfScalar, QPdfStream, StreamDecodeLevel,
};

/// What an encrypted document allows to whoever has only the user password.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permissions {
    All,
    /// No printing, copying or changing.
    None,
}

/// Protects a PDF with AES-256. An empty user password gives a document that opens freely but
/// has restrictions.
pub fn encrypt(pdf: &[u8], user: &str, owner: &str, permissions: Permissions) -> Vec<u8> {
    let allow = permissions == Permissions::All;
    let params = EncryptionParamsR6 {
        user_password: user.into(),
        owner_password: owner.into(),
        allow_accessibility: true,
        allow_extract: allow,
        allow_assemble: allow,
        allow_annotate_and_form: allow,
        allow_form_filling: allow,
        allow_modify_other: allow,
        allow_print: if allow {
            PrintPermission::Full
        } else {
            PrintPermission::None
        },
        encrypt_metadata: true,
    };
    QPdf::read_from_memory(pdf)
        .expect("the source is valid")
        .writer()
        .encryption_params(EncryptionParams::R6(params))
        .write_to_memory()
        .expect("the source can be encrypted")
}

/// The older encryptions, which take the password as bytes and not as UTF-8.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Legacy {
    Rc4,
    Aes128,
}

/// Protects a PDF as older programs do: `user` and `owner` are written byte by byte, for
/// example in Latin-1. All is allowed.
pub fn encrypt_legacy(pdf: &[u8], user: &[u8], owner: &[u8], kind: Legacy) -> Vec<u8> {
    // SAFETY: the `qpdf` crate asks for `String`, but only copies their bytes into a C string.
    // Nothing reads them as UTF-8.
    let (user_password, owner_password) = unsafe {
        (
            String::from_utf8_unchecked(user.to_vec()),
            String::from_utf8_unchecked(owner.to_vec()),
        )
    };
    let params = EncryptionParamsR4 {
        user_password,
        owner_password,
        allow_accessibility: true,
        allow_extract: true,
        allow_assemble: true,
        allow_annotate_and_form: true,
        allow_form_filling: true,
        allow_modify_other: true,
        allow_print: PrintPermission::Full,
        encrypt_metadata: true,
        use_aes: kind == Legacy::Aes128,
    };
    QPdf::read_from_memory(pdf)
        .expect("the source is valid")
        .writer()
        .encryption_params(EncryptionParams::R4(params))
        .write_to_memory()
        .expect("the source can be encrypted")
}

/// Opens a result, which must exist and must not need a different password.
#[track_caller]
pub fn open(path: &Path, password: Option<&str>) -> QPdf {
    let pdf = match password {
        Some(password) => QPdf::read_encrypted(path, password),
        None => QPdf::read(path),
    };
    match pdf {
        Ok(pdf) => pdf,
        Err(error) => panic!("{}: {error}", path.display()),
    }
}

/// Checks the structure of a result with qpdf. Every tool must pass it.
#[track_caller]
pub fn check(path: &Path, password: Option<&str>) {
    let pdf = open(path, password);
    if let Err(error) = pdf.check_pdf() {
        panic!("{}: {error}", path.display());
    }
    assert!(!pdf.more_warnings(), "{} has warnings", path.display());
}

/// The labels of the pages, in order (see [`Page::new`](crate::Page::new)).
#[track_caller]
pub fn labels(path: &Path, password: Option<&str>) -> Vec<String> {
    let pdf = open(path, password);
    let pages = pdf.get_pages().expect("the pages can be read");
    pages
        .iter()
        .map(|page| {
            let content = content(page);
            let text = String::from_utf8_lossy(&content);
            let label = text
                .split_once('(')
                .and_then(|(_, rest)| rest.split_once(')'));
            label.map(|(label, _)| label.to_owned()).unwrap_or_default()
        })
        .collect()
}

fn content(page: &QPdfDictionary) -> Vec<u8> {
    let Some(contents) = page.get("/Contents") else {
        return Vec::new();
    };
    let streams = if contents.get_type() == QPdfObjectType::Array {
        QPdfArray::from(contents).iter().collect()
    } else {
        vec![contents]
    };
    let mut all = Vec::new();
    for stream in streams {
        let data = QPdfStream::from(stream)
            .get_data(StreamDecodeLevel::Generalized)
            .expect("the content can be decoded");
        all.extend_from_slice(&data);
        all.push(b'\n');
    }
    all
}

/// The rotation of each page, as written in the page itself or in its parents.
#[track_caller]
pub fn rotations(path: &Path, password: Option<&str>) -> Vec<i32> {
    let pdf = open(path, password);
    let pages = pdf.get_pages().expect("the pages can be read");
    pages
        .into_iter()
        .map(|page| {
            let mut node = Some(page);
            while let Some(current) = node {
                if let Some(rotate) = current.get("/Rotate") {
                    return QPdfScalar::from(rotate).as_i32();
                }
                node = current.get("/Parent").map(QPdfDictionary::from);
            }
            0
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Page, PdfBuilder, numbered};

    fn saved(bytes: &[u8], name: &str) -> std::path::PathBuf {
        let name = format!("pdfapp-testkit-{}-{name}.pdf", std::process::id());
        let path = std::env::temp_dir().join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn written_pages_can_be_read_back() {
        let mut builder = PdfBuilder::new()
            .numbered(2)
            .page(
                Page::new("last")
                    .no_size()
                    .entry("/Resources << /XObject << >> >>"),
            )
            .inherited("/Rotate 90 /MediaBox [0 0 100 200]")
            .page(Page::new("own").rotate(180));
        let info = builder.object("<< /Title (Test) >>");
        let path = saved(
            &builder.trailer(&format!("/Info {info} 0 R")).build(),
            "pages",
        );
        check(&path, None);
        assert_eq!(labels(&path, None), ["1", "2", "last", "own"]);
        assert_eq!(rotations(&path, None), [90, 90, 90, 180]);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn protected_documents_need_their_password() {
        let bytes = encrypt(&numbered(1), "user", "owner", Permissions::All);
        let path = saved(&bytes, "protected");
        assert!(QPdf::read(&path).is_err());
        check(&path, Some("user"));
        assert_eq!(labels(&path, Some("owner")), ["1"]);
        std::fs::remove_file(path).unwrap();
    }
}
