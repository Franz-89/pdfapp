//! Things worth telling about a file that was processed without errors.

use serde::{Deserialize, Serialize};

use crate::texts::{self, Lang};

/// Something the person should know about the result. It is not an error.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "code", content = "count", rename_all = "kebab-case")]
pub enum Notice {
    /// Compressing would not make the file smaller, so no file was written.
    AlreadySmall,
    /// The original is damaged. What could be read is in the result; some may be missing.
    OriginalDamaged,
    /// Fonts of a damaged original are gone: text may be missing or look different.
    FontsLost,
    /// The document was signed, and its signature is no longer valid in the result.
    SignatureInvalidated,
    /// The document was PDF/A, and the result is not guaranteed to be.
    PdfaLost,
    /// The accessibility tags did not survive.
    TagsLost,
    /// The form was also described in XFA, which only Adobe programs use. That is gone.
    XfaRemoved,
    /// At least one source had a password, the result has none.
    PasswordRemoved,
    /// The document had only restrictions (printing, copying), now removed.
    RestrictionsRemoved,
    /// Form fields with the same name were renamed.
    FieldsRenamed(u32),
    /// Links and bookmarks to pages that are not in the result were removed.
    LinksRemoved(u32),
    /// Fields that were calculated from others, whose names have changed, and now only keep
    /// their value.
    CalculationsRemoved(u32),
    /// Files attached to the document that are not in the result.
    AttachmentsRemoved(u32),
    /// The document was damaged; this many pages were recovered.
    PagesRecovered(u32),
    /// Images that could not be extracted, or compressed.
    ImagesSkipped(u32),
    /// This many pages were too large to be drawn at the resolution asked for.
    ResolutionReduced(u32),
    /// The document has accessibility tags, which stay, and none for what was added.
    AddedNotDescribed,
    /// This many of the objects added are under a form field or an annotation, which hides a
    /// part of them.
    ObjectsCovered(u32),
    /// This many of the objects added are wholly out of their page.
    ObjectsOffPage(u32),
    /// This many of the texts added go out of their page.
    TextsCut(u32),
    /// This many of the pictures deleted or replaced are still in the file: something else uses
    /// them, or it cannot be proved that nothing does.
    PicturesStay(u32),
    /// On this many pages a reader does not find what was added exactly where it was put. It may be
    /// the reader that measures it in its own way.
    AddedUncertain(u32),
}

impl Notice {
    /// One of each, for the tests that check the texts.
    pub const SAMPLES: &'static [Notice] = &[
        Notice::AlreadySmall,
        Notice::OriginalDamaged,
        Notice::FontsLost,
        Notice::SignatureInvalidated,
        Notice::PdfaLost,
        Notice::TagsLost,
        Notice::XfaRemoved,
        Notice::PasswordRemoved,
        Notice::RestrictionsRemoved,
        Notice::FieldsRenamed(2),
        Notice::LinksRemoved(2),
        Notice::CalculationsRemoved(2),
        Notice::AttachmentsRemoved(2),
        Notice::PagesRecovered(2),
        Notice::ImagesSkipped(2),
        Notice::ResolutionReduced(2),
        Notice::AddedNotDescribed,
        Notice::ObjectsCovered(2),
        Notice::ObjectsOffPage(2),
        Notice::TextsCut(2),
        Notice::PicturesStay(2),
        Notice::AddedUncertain(2),
    ];

    /// The stable name, used in `--json` and as the key of the message.
    pub const fn code(&self) -> &'static str {
        match self {
            Notice::AlreadySmall => "already-small",
            Notice::OriginalDamaged => "original-damaged",
            Notice::FontsLost => "fonts-lost",
            Notice::SignatureInvalidated => "signature-invalidated",
            Notice::PdfaLost => "pdfa-lost",
            Notice::TagsLost => "tags-lost",
            Notice::XfaRemoved => "xfa-removed",
            Notice::PasswordRemoved => "password-removed",
            Notice::RestrictionsRemoved => "restrictions-removed",
            Notice::FieldsRenamed(_) => "fields-renamed",
            Notice::LinksRemoved(_) => "links-removed",
            Notice::CalculationsRemoved(_) => "calculations-removed",
            Notice::AttachmentsRemoved(_) => "attachments-removed",
            Notice::PagesRecovered(_) => "pages-recovered",
            Notice::ImagesSkipped(_) => "images-skipped",
            Notice::ResolutionReduced(_) => "resolution-reduced",
            Notice::AddedNotDescribed => "added-not-described",
            Notice::ObjectsCovered(_) => "objects-covered",
            Notice::ObjectsOffPage(_) => "objects-off-page",
            Notice::TextsCut(_) => "texts-cut",
            Notice::PicturesStay(_) => "pictures-stay",
            Notice::AddedUncertain(_) => "added-uncertain",
        }
    }

    pub const fn count(&self) -> Option<u32> {
        match self {
            Notice::FieldsRenamed(n)
            | Notice::LinksRemoved(n)
            | Notice::CalculationsRemoved(n)
            | Notice::AttachmentsRemoved(n)
            | Notice::PagesRecovered(n)
            | Notice::ImagesSkipped(n)
            | Notice::ResolutionReduced(n)
            | Notice::ObjectsCovered(n)
            | Notice::ObjectsOffPage(n)
            | Notice::TextsCut(n)
            | Notice::PicturesStay(n)
            | Notice::AddedUncertain(n) => Some(*n),
            _ => None,
        }
    }

    /// Adds a notice to a list, summing the count when the same kind is already there: the
    /// pages of one file may be shared among several workers.
    pub fn merge_into(self, notices: &mut Vec<Notice>) {
        let Some(found) = notices.iter_mut().find(|n| n.code() == self.code()) else {
            notices.push(self);
            return;
        };
        match (found, self) {
            (Notice::FieldsRenamed(sum), Notice::FieldsRenamed(n))
            | (Notice::LinksRemoved(sum), Notice::LinksRemoved(n))
            | (Notice::CalculationsRemoved(sum), Notice::CalculationsRemoved(n))
            | (Notice::AttachmentsRemoved(sum), Notice::AttachmentsRemoved(n))
            | (Notice::PagesRecovered(sum), Notice::PagesRecovered(n))
            | (Notice::ImagesSkipped(sum), Notice::ImagesSkipped(n))
            | (Notice::ResolutionReduced(sum), Notice::ResolutionReduced(n))
            | (Notice::ObjectsCovered(sum), Notice::ObjectsCovered(n))
            | (Notice::ObjectsOffPage(sum), Notice::ObjectsOffPage(n))
            | (Notice::TextsCut(sum), Notice::TextsCut(n))
            | (Notice::PicturesStay(sum), Notice::PicturesStay(n))
            | (Notice::AddedUncertain(sum), Notice::AddedUncertain(n)) => {
                *sum = sum.saturating_add(n);
            }
            _ => {}
        }
    }

    /// What to tell people.
    pub fn message(&self, lang: Lang) -> String {
        texts::notice(lang, self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_names_survive_json() {
        for notice in Notice::SAMPLES {
            let json = serde_json::to_value(notice).unwrap();
            assert_eq!(json["code"], notice.code());
            assert_eq!(&serde_json::from_value::<Notice>(json).unwrap(), notice);
        }
    }

    #[test]
    fn notices_of_the_same_kind_are_summed() {
        let mut notices = vec![Notice::PdfaLost];
        Notice::ImagesSkipped(2).merge_into(&mut notices);
        Notice::ImagesSkipped(3).merge_into(&mut notices);
        Notice::PdfaLost.merge_into(&mut notices);
        assert_eq!(notices, [Notice::PdfaLost, Notice::ImagesSkipped(5)]);
    }
}
