//! Undoing the filters of a stream without trusting it: a few kilobytes of a hostile file can
//! unpack into gigabytes, and a damaged stream gives only a part of its content.

use std::io::Write;

use flate2::write::ZlibEncoder;
use flate2::{Compression, Decompress, FlushDecompress, Status};
use qpdf::{
    QPdfDictionary, QPdfObject, QPdfObjectLike, QPdfObjectType, QPdfStream, StreamDecodeLevel,
};

use crate::document;

/// The names of the filters of a stream, in the order in which they are applied to read it.
pub fn filters(dictionary: &QPdfDictionary) -> Option<Vec<String>> {
    let Some(filter) = dictionary.get("/Filter") else {
        return Some(Vec::new());
    };
    let name =
        |object: QPdfObject| (object.get_type() == QPdfObjectType::Name).then(|| object.as_name());
    match document::array(filter.clone()) {
        Some(array) => array.iter().map(name).collect(),
        None => Some(vec![name(filter)?]),
    }
}

/// Whether the filtered bytes are still to be combined with their neighbours.
pub fn has_predictor(dictionary: &QPdfDictionary) -> bool {
    let predicts = |object: QPdfObject| {
        document::dict(object)
            .and_then(|parameters| parameters.get("/Predictor"))
            .and_then(document::number)
            .is_some_and(|predictor| predictor > 1.0)
    };
    dictionary.get("/DecodeParms").is_some_and(|parameters| {
        match document::array(parameters.clone()) {
            Some(array) => array.iter().any(predicts),
            None => predicts(parameters),
        }
    })
}

/// The lossless filters that [`unfiltered`] can undo.
pub fn supported(filters: &[String]) -> bool {
    let names: Vec<&str> = filters.iter().map(String::as_str).collect();
    matches!(
        names[..],
        [] | ["/FlateDecode"] | ["/ASCII85Decode"] | ["/ASCII85Decode", "/FlateDecode"]
    )
}

/// The content of a stream with its filters undone, but not its predictor. `None` when it is
/// longer than `limit`, damaged or cut short, or uses filters other than Flate and ASCII85,
/// whose output cannot be bounded here.
pub fn unfiltered(stream: &QPdfStream, limit: usize) -> Option<Vec<u8>> {
    let filters = filters(&stream.get_dictionary())?;
    if !supported(&filters) {
        return None;
    }
    let mut data = stream.get_data(StreamDecodeLevel::None).ok()?.to_vec();
    for name in &filters {
        data = match name.as_str() {
            "/FlateDecode" => inflate(&data, limit)?,
            _ => ascii85(&data, limit)?,
        };
    }
    (data.len() <= limit).then_some(data)
}

/// The whole zlib stream, which must reach its end and pass its check.
pub fn inflate(data: &[u8], limit: usize) -> Option<Vec<u8>> {
    let mut inflater = Decompress::new(true);
    let mut out = Vec::with_capacity(data.len().saturating_mul(2).clamp(64, limit.max(64)));
    loop {
        if out.len() == out.capacity() {
            if out.len() > limit {
                return None;
            }
            out.reserve(out.len().min(limit + 1 - out.len()).max(64));
        }
        let (read, written) = (inflater.total_in(), inflater.total_out());
        let status = inflater
            .decompress_vec(&data[read as usize..], &mut out, FlushDecompress::None)
            .ok()?;
        if status == Status::StreamEnd {
            return (out.len() <= limit).then_some(out);
        }
        // No progress: the data ends before the stream does.
        if inflater.total_in() == read && inflater.total_out() == written {
            return None;
        }
    }
}

/// A whole zlib stream compressed again, holding only a small part of its content at a time.
/// `None` when the result is not smaller, when the stream is damaged or cut short, or when it
/// unpacks into more than `limit`.
pub fn redeflate(data: &[u8], limit: u64) -> Option<Vec<u8>> {
    let mut inflater = Decompress::new(true);
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::new(8));
    let mut chunk = vec![0; 64 * 1024];
    loop {
        let (read, written) = (inflater.total_in(), inflater.total_out());
        let status = inflater
            .decompress(&data[read as usize..], &mut chunk, FlushDecompress::None)
            .ok()?;
        let length = (inflater.total_out() - written) as usize;
        encoder.write_all(&chunk[..length]).ok()?;
        if inflater.total_out() > limit || encoder.get_ref().len() >= data.len() {
            return None;
        }
        if status == Status::StreamEnd {
            break;
        }
        // No progress: the data ends before the stream does.
        if inflater.total_in() == read && length == 0 {
            return None;
        }
    }
    let again = encoder.finish().ok()?;
    (again.len() < data.len()).then_some(again)
}

pub fn deflate(data: &[u8]) -> Option<Vec<u8>> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::new(8));
    encoder.write_all(data).ok()?;
    encoder.finish().ok()
}

fn ascii85(data: &[u8], limit: usize) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut group = [84_u8; 5];
    let mut length = 0;
    let mut bytes = data
        .iter()
        .copied()
        .filter(|byte| !byte.is_ascii_whitespace());
    loop {
        match bytes.next()? {
            b'z' if length == 0 => out.extend([0; 4]),
            digit @ b'!'..=b'u' => {
                group[length] = digit - b'!';
                length += 1;
            }
            b'~' => break,
            _ => return None,
        }
        if length == 5 {
            out.extend(word(group)?);
            group = [84; 5];
            length = 0;
        }
        if out.len() > limit {
            return None;
        }
    }
    // A last group of n digits gives n - 1 bytes.
    match length {
        0 => {}
        1 => return None,
        _ => out.extend(&word(group)?[..length - 1]),
    }
    Some(out)
}

fn word(digits: [u8; 5]) -> Option<[u8; 4]> {
    let value = digits
        .iter()
        .fold(0_u64, |value, &digit| value * 85 + u64::from(digit));
    u32::try_from(value).ok().map(u32::to_be_bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_whole_stream_within_the_limit_is_inflated() {
        let data: Vec<u8> = (0..100_000_u32).map(|n| (n % 7) as u8).collect();
        let packed = deflate(&data).unwrap();
        assert_eq!(inflate(&packed, data.len()), Some(data.clone()));
        assert_eq!(inflate(&packed, data.len() - 1), None);
        assert_eq!(inflate(&packed, 10), None);
        for cut in [0, 1, packed.len() / 2, packed.len() - 1] {
            assert_eq!(inflate(&packed[..cut], data.len()), None, "{cut}");
        }
        let mut broken = packed.clone();
        // The check at the end no longer matches.
        *broken.last_mut().unwrap() ^= 1;
        assert_eq!(inflate(&broken, data.len()), None);
        assert_eq!(inflate(&deflate(b"").unwrap(), 0), Some(Vec::new()));
    }

    #[test]
    fn a_stream_is_compressed_again_only_when_whole_and_smaller() {
        let data: Vec<u8> = (0..1_000_000_u32).map(|n| (n % 1000 / 3) as u8).collect();
        let mut weak = ZlibEncoder::new(Vec::new(), Compression::new(0));
        weak.write_all(&data).unwrap();
        let weak = weak.finish().unwrap();
        let limit = data.len() as u64;
        let again = redeflate(&weak, limit).unwrap();
        assert!(again.len() < weak.len() / 10);
        assert_eq!(inflate(&again, data.len()), Some(data));
        assert_eq!(redeflate(&weak, limit - 1), None);
        assert_eq!(redeflate(&weak[..weak.len() - 1], limit), None);
        // Nothing to gain.
        assert_eq!(redeflate(&again, limit), None);
    }

    #[test]
    fn ascii85_is_read_to_its_end() {
        assert_eq!(ascii85(b"9jqo^ BlbD-~>", 100).unwrap(), b"Man is d");
        // A last group that is shorter.
        assert_eq!(ascii85(b"9jqo^Bl~>", 100).unwrap(), b"Man i");
        assert_eq!(ascii85(b"z~>", 100).unwrap(), [0; 4]);
        for bad in [&b"9jqo^"[..], b"v~>", b"9~>", b"uuuuu~>"] {
            assert_eq!(ascii85(bad, 100), None, "{bad:?}");
        }
        assert_eq!(ascii85(b"zzz~>", 8), None);
    }
}
