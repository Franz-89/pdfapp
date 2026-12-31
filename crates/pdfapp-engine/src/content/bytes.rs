//! The bytes of a stream, within a limit: a few kilobytes can be written so that they become many
//! gigabytes.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Mutex, MutexGuard};

use qpdf::{QPdfObject, QPdfObjectLike, QPdfObjectType, QPdfStream, StreamDecodeLevel};
use qpdf_sys::{qpdf_param_e, qpdf_result_e_qpdf_r_ok};

use crate::assemble::object::name;
use crate::document::array;

/// No content, font or map that a person edits comes near.
pub const MOST: usize = 64 << 20;

/// All that is taken out of a file to read a page. The same few bytes can be referred to thousands of
/// times: each time they are used counts.
const MOST_FOR_PAGE: usize = 256 << 20;

/// What taking a stream out costs at least, whatever comes out.
const STREAM: usize = 4 << 10;

/// How much can still be read of a page. All the clones are the same one.
#[derive(Clone)]
pub struct Budget(Rc<Cell<usize>>);

impl Default for Budget {
    fn default() -> Budget {
        Budget(Rc::new(Cell::new(MOST_FOR_PAGE)))
    }
}

impl Budget {
    /// `false` when there is not so much left, now and from now on.
    pub fn spend(&self, bytes: usize) -> bool {
        let left = self.0.get().checked_sub(bytes);
        self.0.set(left.unwrap_or(0));
        left.is_some()
    }
}

/// qpdf has no limit for LZW, where each byte can become some thousands.
const MOST_LZW: i64 = 512 << 10;

/// `None` for what is not a stream, is broken, is longer than `most`, or is more than what is left to
/// spend.
pub fn decoded(object: QPdfObject, most: usize, budget: &Budget) -> Option<Vec<u8>> {
    if object.get_type() != QPdfObjectType::Stream {
        return None;
    }
    let stream = QPdfStream::from(object);
    let filters = filters(&stream);
    let is_lzw = |filter: &String| ["/LZWDecode", "/LZW"].contains(&filter.as_str());
    if filters.iter().any(is_lzw) && raw_length(&stream) > MOST_LZW {
        return None;
    }
    // What comes out of these can be as much as the limit. Before another filter nobody sees it, and
    // hardly any program writes them so.
    let grows = |filter: &&String| {
        let growing = ["/FlateDecode", "/Fl", "/RunLengthDecode", "/RL"];
        growing.contains(&filter.as_str()) || is_lzw(filter)
    };
    let hidden = filters.iter().rev().skip(1).filter(grows).count();
    if !budget.spend(hidden.saturating_mul(MOST).saturating_add(STREAM)) {
        return None;
    }
    let most = most.min(MOST);
    let _limits = Limits::set(most as u32);
    // Not the formats of images, which no content is written in.
    let data = stream.get_data(StreamDecodeLevel::Specialized).ok()?;
    let bytes: &[u8] = data.as_ref();
    (bytes.len() <= most && budget.spend(bytes.len())).then(|| bytes.to_vec())
}

fn raw_length(stream: &QPdfStream) -> i64 {
    let length = stream.get_dictionary().get("/Length");
    let length = length.and_then(crate::document::number);
    length.map_or(i64::MAX, |length| length as i64)
}

fn filters(stream: &QPdfStream) -> Vec<String> {
    let Some(filter) = stream.get_dictionary().get("/Filter") else {
        return Vec::new();
    };
    match array(filter.clone()) {
        Some(all) => all.iter().filter_map(|filter| name(&filter)).collect(),
        None => name(&filter).into_iter().collect(),
    }
}

/// Held while the limits of qpdf are changed. A worker has one thread: this is for the tests, where
/// whoever takes a stream out in another way must hold it too.
pub(crate) fn alone() -> MutexGuard<'static, ()> {
    static ALONE: Mutex<()> = Mutex::new(());
    ALONE.lock().unwrap_or_else(|error| error.into_inner())
}

/// Limits of qpdf, which has them for the whole process: they go back as they were, or the tools
/// would not read large images.
struct Limits {
    before: [(qpdf_param_e, u32); 4],
    /// Two threads would take the limits of each other for those of before.
    _alone: MutexGuard<'static, ()>,
}

impl Limits {
    fn set(most: u32) -> Limits {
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
                qpdf_sys::qpdf_global_set_uint32(limit, most);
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
            let limits = Limits::set(MOST as u32);
            for (limit, before) in limits.before {
                let mut now = 0;
                // SAFETY: as above.
                unsafe { qpdf_sys::qpdf_global_get_uint32(limit, &mut now) };
                assert_eq!(now, MOST as u32);
                assert_ne!(before, MOST as u32);
            }
        }
    }
}
