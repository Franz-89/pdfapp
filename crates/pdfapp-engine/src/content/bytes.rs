//! The bytes of a stream, within a limit: a few kilobytes can be written so that they become many
//! gigabytes.

use std::sync::{Mutex, MutexGuard};

use qpdf::{QPdfObject, QPdfObjectLike, QPdfObjectType, QPdfStream, StreamDecodeLevel};
use qpdf_sys::{qpdf_param_e, qpdf_result_e_qpdf_r_ok};

use crate::assemble::object::name;
use crate::document::array;

/// No content, font or map that a person edits comes near.
const MOST: u32 = 64 << 20;

/// qpdf has no limit for LZW, where each byte can become some thousands.
const MOST_LZW: i64 = 512 << 10;

/// `None` for what is not a stream, is broken or is too long.
pub fn decoded(object: QPdfObject) -> Option<Vec<u8>> {
    if object.get_type() != QPdfObjectType::Stream {
        return None;
    }
    let stream = QPdfStream::from(object);
    if is_lzw(&stream) && raw_length(&stream) > MOST_LZW {
        return None;
    }
    let _limits = Limits::set();
    // Not the formats of images, which no content is written in.
    let data = stream.get_data(StreamDecodeLevel::Specialized).ok()?;
    let bytes: &[u8] = data.as_ref();
    (bytes.len() <= MOST as usize).then(|| bytes.to_vec())
}

fn raw_length(stream: &QPdfStream) -> i64 {
    let length = stream.get_dictionary().get("/Length");
    let length = length.and_then(crate::document::number);
    length.map_or(i64::MAX, |length| length as i64)
}

fn is_lzw(stream: &QPdfStream) -> bool {
    let is = |filter: &QPdfObject| matches!(name(filter).as_deref(), Some("/LZWDecode" | "/LZW"));
    let Some(filter) = stream.get_dictionary().get("/Filter") else {
        return false;
    };
    is(&filter) || array(filter).is_some_and(|all| all.iter().any(|filter| is(&filter)))
}

/// Two threads would take the limits of each other for those of before. A worker has one; a test that
/// reads a stream without [`decoded`] needs this, or it can fail when another one changes them.
pub(crate) fn alone() -> MutexGuard<'static, ()> {
    static ALONE: Mutex<()> = Mutex::new(());
    ALONE.lock().unwrap_or_else(|error| error.into_inner())
}

/// Limits of qpdf, which has them for the whole process: they go back as they were, or the tools
/// would not read large images.
struct Limits {
    before: [(qpdf_param_e, u32); 4],
    _alone: MutexGuard<'static, ()>,
}

impl Limits {
    fn set() -> Limits {
        let alone = alone();
        let limits = [
            qpdf_sys::qpdf_param_e_qpdf_p_flate_max_memory,
            qpdf_sys::qpdf_param_e_qpdf_p_png_max_memory,
            qpdf_sys::qpdf_param_e_qpdf_p_tiff_max_memory,
            qpdf_sys::qpdf_param_e_qpdf_p_run_length_max_memory,
        ];
        let before = limits.map(|limit| {
            let mut before = 0;
            // SAFETY: the pointer is to a number that lives until the end of the call.
            unsafe {
                let read = qpdf_sys::qpdf_global_get_uint32(limit, &mut before);
                debug_assert_eq!(read, qpdf_result_e_qpdf_r_ok);
                qpdf_sys::qpdf_global_set_uint32(limit, MOST);
            }
            (limit, before)
        });
        Limits {
            before,
            _alone: alone,
        }
    }
}

impl Drop for Limits {
    fn drop(&mut self) {
        for (limit, before) in self.before {
            // SAFETY: it only takes two numbers.
            unsafe { qpdf_sys::qpdf_global_set_uint32(limit, before) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_limits_are_only_for_a_moment() {
        for _ in 0..2 {
            let limits = Limits::set();
            for (limit, before) in limits.before {
                let mut now = 0;
                // SAFETY: as above.
                unsafe { qpdf_sys::qpdf_global_get_uint32(limit, &mut now) };
                assert_eq!(now, MOST);
                assert_ne!(before, MOST);
            }
        }
    }
}
