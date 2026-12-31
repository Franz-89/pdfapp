//! Rows of samples as a Flate stream with the PNG filters. They are compressed in blocks, all the
//! processors together: one by one, a photo of 30 million pixels takes seconds.

use flate2::{Compress, Compression, FlushCompress, Status};
use pdfapp_core::PdfError;
use rayon::prelude::*;

/// How much of an image goes in each block, unpacked. A block knows nothing of those before it, which
/// makes the result larger by less than a hundredth.
const BLOCK: usize = 1 << 20;

/// About so many blocks tell how small an image would become.
const SAMPLES: usize = 12;

/// What the time is spent for. The levels come from the table in `docs/bench.md`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Effort {
    /// It is unpacked at once, and thrown away.
    ToLook,
    /// It goes in a file.
    ToKeep,
}

/// The size of a row, and how its samples are.
#[derive(Clone, Copy)]
pub(super) struct Samples {
    /// Pixels in a row.
    pub width: u32,
    pub channels: u8,
    /// Bits of each.
    pub depth: u8,
    /// Numbers of colors, which have nothing to do with those beside them.
    pub are_indexes: bool,
}

impl Samples {
    pub fn row(self) -> usize {
        (self.width as usize * self.bits()).div_ceil(8)
    }

    fn bits(self) -> usize {
        usize::from(self.channels) * usize::from(self.depth)
    }

    /// The kinds of filter worth trying: with less than a byte for each sample they do harm.
    fn filters(self) -> &'static [u8] {
        if self.are_indexes || self.depth < 8 {
            &[0]
        } else {
            &[0, 1, 2, 3, 4]
        }
    }
}

pub(super) struct Plane {
    samples: Samples,
    level: Compression,
    /// The last row before the block that is being filled.
    above: Vec<u8>,
    filling: Vec<u8>,
    full: Vec<Block>,
    /// One block in so many is compressed, and the others are only counted.
    every: usize,
    count: usize,
    taken: usize,
    data: Vec<u8>,
    sum: u32,
}

struct Block {
    above: Vec<u8>,
    rows: Vec<u8>,
}

impl Plane {
    pub fn new(samples: Samples, effort: Effort) -> Plane {
        Plane {
            samples,
            level: Compression::new(match effort {
                Effort::ToLook => 2,
                Effort::ToKeep => 5,
            }),
            above: vec![0; samples.row()],
            filling: Vec::new(),
            full: Vec::new(),
            every: 1,
            count: 0,
            taken: 0,
            // The head of zlib: 32 KB of memory, the usual level.
            data: vec![0x78, 0x9c],
            sum: 1,
        }
    }

    /// Only to know how small these rows would become: see [`Plane::expected`]. A small image is
    /// compressed whole.
    pub fn sample(samples: Samples, height: u32) -> Plane {
        let blocks = (samples.row() * height as usize).div_ceil(BLOCK);
        Plane {
            every: (blocks / SAMPLES).max(1),
            ..Plane::new(samples, Effort::ToKeep)
        }
    }

    pub fn push(&mut self, row: &[u8]) -> Result<(), PdfError> {
        self.filling.extend_from_slice(row);
        if self.filling.len() < BLOCK {
            return Ok(());
        }
        self.end_block(row.to_vec());
        // Two for each processor, so that none waits for the slowest.
        if self.full.len() >= rayon::current_num_threads() * 2 {
            self.pack(false)?;
        }
        Ok(())
    }

    fn end_block(&mut self, last_row: Vec<u8>) {
        let above = std::mem::replace(&mut self.above, last_row);
        let rows = std::mem::take(&mut self.filling);
        if self.count.is_multiple_of(self.every) {
            self.taken += rows.len();
            self.full.push(Block { above, rows });
        }
        self.count += 1;
    }

    fn pack(&mut self, is_end: bool) -> Result<(), PdfError> {
        let (samples, level, last) = (self.samples, self.level, self.full.len());
        let packed: Vec<_> = std::mem::take(&mut self.full)
            .into_par_iter()
            .enumerate()
            .map(|(i, block)| {
                let filtered = block.filtered(samples);
                let data = deflate(&filtered, level, is_end && i + 1 == last)?;
                Ok((data, adler(&filtered), filtered.len()))
            })
            .collect::<Result<_, PdfError>>()?;
        for (data, sum, length) in packed {
            self.data.extend(data);
            self.sum = joined(self.sum, sum, length);
        }
        Ok(())
    }

    /// Whether some rows were left out.
    pub fn is_sample(&self) -> bool {
        self.every > 1
    }

    /// All that was pushed, as zlib data.
    pub fn finish(mut self) -> Result<Vec<u8>, PdfError> {
        debug_assert!(!self.is_sample());
        self.end_block(Vec::new());
        self.pack(true)?;
        self.data.extend(self.sum.to_be_bytes());
        Ok(self.data)
    }

    /// About how large all the rows would be, once they have all been pushed.
    pub fn expected(&mut self, height: u32) -> Result<usize, PdfError> {
        self.pack(false)?;
        let all = self.samples.row() as f64 * f64::from(height);
        Ok((self.data.len() as f64 * all / self.taken.max(1) as f64) as usize)
    }
}

impl Block {
    /// Each row with the filter that leaves the smallest numbers, as the PNG standard advises.
    fn filtered(&self, samples: Samples) -> Vec<u8> {
        let (row, step) = (samples.row(), samples.bits().div_ceil(8));
        let kinds = samples.filters();
        let mut all = Vec::with_capacity(self.rows.len() + self.rows.len() / row + 1);
        let (mut one, mut best) = (Vec::with_capacity(row), Vec::with_capacity(row));
        let mut above = self.above.as_slice();
        for current in self.rows.chunks_exact(row) {
            let mut least = (u64::MAX, 0);
            for &kind in kinds {
                filter(kind, current, above, step, &mut one);
                let size = one
                    .iter()
                    .map(|&b| u64::from((b as i8).unsigned_abs()))
                    .sum();
                if size < least.0 {
                    least = (size, kind);
                    std::mem::swap(&mut one, &mut best);
                }
            }
            all.push(least.1);
            all.extend_from_slice(&best);
            above = current;
        }
        all
    }
}

/// The filters of PNG, by their number. `step` is how far the same sample of the pixel before is.
fn filter(kind: u8, row: &[u8], above: &[u8], step: usize, out: &mut Vec<u8>) {
    out.clear();
    let step = step.min(row.len());
    // Before the first pixel there are zeros, and Paeth then takes what is above.
    let start = row[..step].iter().zip(above);
    out.extend(start.map(|(x, b)| match kind {
        2 | 4 => x.wrapping_sub(*b),
        3 => x.wrapping_sub(b / 2),
        _ => *x,
    }));
    let left = &row[..row.len() - step];
    let pairs = row[step..].iter().zip(left);
    let over = above[step..].iter().zip(above);
    match kind {
        1 => out.extend(pairs.map(|(x, a)| x.wrapping_sub(*a))),
        2 => out.extend(pairs.zip(over).map(|((x, _), (b, _))| x.wrapping_sub(*b))),
        3 => out.extend(
            pairs
                .zip(over)
                .map(|((x, a), (b, _))| x.wrapping_sub(a.midpoint(*b))),
        ),
        4 => out.extend(
            pairs
                .zip(over)
                .map(|((x, a), (b, c))| x.wrapping_sub(paeth(*a, *b, *c))),
        ),
        _ => out.extend_from_slice(&row[step..]),
    }
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let (left, above, corner) = (i16::from(a), i16::from(b), i16::from(c));
    let to_left = (above - corner).abs();
    let to_above = (left - corner).abs();
    let to_corner = (left + above - 2 * corner).abs();
    if to_left <= to_above && to_left <= to_corner {
        a
    } else if to_above <= to_corner {
        b
    } else {
        c
    }
}

/// A piece of a deflate stream, which ends at a whole byte: pieces can follow one another.
fn deflate(data: &[u8], level: Compression, is_last: bool) -> Result<Vec<u8>, PdfError> {
    let flush = if is_last {
        FlushCompress::Finish
    } else {
        FlushCompress::Sync
    };
    let mut state = Compress::new(level, false);
    let mut out = Vec::with_capacity(data.len() / 2 + 64);
    loop {
        let rest = &data[state.total_in() as usize..];
        let status = state
            .compress_vec(rest, &mut out, flush)
            .map_err(|error| PdfError::internal(format!("zlib: {error}")))?;
        let has_all = state.total_in() as usize == data.len() && out.len() < out.capacity();
        if status == Status::StreamEnd || (!is_last && has_all) {
            return Ok(out);
        }
        out.reserve(out.capacity().max(64));
    }
}

const ADLER: u32 = 65_521;

/// The checksum of zlib.
fn adler(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1_u32, 0_u32);
    // As many as can be added up before 32 bits are not enough.
    for part in data.chunks(5552) {
        for &byte in part {
            a += u32::from(byte);
            b += a;
        }
        a %= ADLER;
        b %= ADLER;
    }
    b << 16 | a
}

/// The checksum of two pieces in a row, from that of each and the length of the second.
fn joined(first: u32, second: u32, length: usize) -> u32 {
    let (a, b) = (first & 0xffff, first >> 16);
    let (c, d) = (second & 0xffff, second >> 16);
    let length = (length % ADLER as usize) as u32;
    let low = (a + c + ADLER - 1) % ADLER;
    let moved = u64::from(length) * u64::from(a + ADLER - 1) % u64::from(ADLER);
    let high = (b + d + moved as u32) % ADLER;
    high << 16 | low
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use flate2::read::ZlibDecoder;

    use super::*;

    /// Undoes the filters as a reader does.
    fn unfiltered(data: &[u8], samples: Samples) -> Vec<u8> {
        let mut bytes = Vec::new();
        // Checks the sum, too.
        ZlibDecoder::new(data).read_to_end(&mut bytes).unwrap();
        let (row, step) = (samples.row(), samples.bits().div_ceil(8));
        let mut above = vec![0; row];
        let mut all = Vec::new();
        for line in bytes.chunks_exact(row + 1) {
            let mut current = line[1..].to_vec();
            for i in 0..row {
                let left = if i < step { 0 } else { current[i - step] };
                let corner = if i < step { 0 } else { above[i - step] };
                let add = match line[0] {
                    0 => 0,
                    1 => left,
                    2 => above[i],
                    3 => ((u16::from(left) + u16::from(above[i])) / 2) as u8,
                    4 => paeth(left, above[i], corner),
                    kind => panic!("filter {kind}"),
                };
                current[i] = current[i].wrapping_add(add);
            }
            all.extend_from_slice(&current);
            above = current;
        }
        all
    }

    /// Rows that suit different filters, with some noise.
    fn rows(samples: Samples, height: usize) -> Vec<u8> {
        let mut seed = 1_u32;
        let row = samples.row();
        (0..row * height)
            .map(|i| {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                let (x, y) = (i % row, i / row);
                match y / 7 % 4 {
                    0 => (x / 3) as u8,
                    1 => y as u8,
                    2 => (x * 5 + y * 3) as u8 ^ (seed >> 30) as u8,
                    _ => (seed >> 24) as u8,
                }
            })
            .collect()
    }

    #[test]
    fn a_reader_finds_the_same_samples_whatever_the_size() {
        let of = |width, channels, depth, are_indexes| Samples {
            width,
            channels,
            depth,
            are_indexes,
        };
        for (samples, height) in [
            (of(1, 1, 1, false), 1),
            (of(13, 1, 2, true), 9),
            (of(1, 3, 8, false), 40),
            (of(700, 3, 8, false), 499),
            (of(1500, 3, 8, false), 1700),
            (of(900, 1, 16, false), 1200),
            // One row is more than a block.
            (of(1_100_000, 1, 8, false), 3),
        ] {
            for effort in [Effort::ToLook, Effort::ToKeep] {
                let pixels = rows(samples, height);
                let mut plane = Plane::new(samples, effort);
                for row in pixels.chunks_exact(samples.row()) {
                    plane.push(row).unwrap();
                }
                let data = plane.finish().unwrap();
                assert!(unfiltered(&data, samples) == pixels, "{}", samples.width);
            }
        }
    }

    #[test]
    fn a_sample_tells_about_how_large_the_whole_is() {
        let samples = Samples {
            width: 4000,
            channels: 3,
            depth: 8,
            are_indexes: false,
        };
        let height = 5000;
        let pixels = rows(samples, height);
        let mut whole = Plane::new(samples, Effort::ToKeep);
        let mut sample = Plane::sample(samples, height as u32);
        for row in pixels.chunks_exact(samples.row()) {
            whole.push(row).unwrap();
            sample.push(row).unwrap();
        }
        let expected = sample.expected(height as u32).unwrap() as f64;
        let size = whole.finish().unwrap().len() as f64;
        assert!((expected / size - 1.0).abs() < 0.03, "{expected} {size}");
        assert!(sample.is_sample());
    }
}
