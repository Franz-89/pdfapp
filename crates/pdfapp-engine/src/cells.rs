//! The pixels of pages kept drawn, up to a limit in bytes.

use std::collections::HashMap;
use std::ffi::c_int;

use pdfapp_core::Layer;

/// The side of a cell, in pixels.
pub(crate) const CELL: u32 = 512;

/// What the cells may hold. Whoever looks at pages keeps the pictures it has: these only serve
/// requests that overlap, such as the next strip while scrolling, so a screen or two of pages
/// is plenty. The layers of annotations are mostly of one colour, which takes nothing.
pub const CACHED_CELLS: usize = 64 << 20;

/// What an entry weighs besides its pixels, so that their number is bounded too.
const ENTRY: usize = 4096;

/// A cell of a layer of a page of a document at a size in pixels.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct CellKey {
    pub document: u64,
    pub page: u32,
    pub layer: Layer,
    pub size: (c_int, c_int),
    pub column: u32,
    pub row: u32,
}

pub(crate) enum Cell {
    /// Every pixel the same, as most cells of the annotations are.
    Flat([u8; 4]),
    Pixels(Vec<u8>),
}

impl Cell {
    /// A cell made of these rows.
    pub(crate) fn cut<'a>(rows: impl Iterator<Item = &'a [u8]> + Clone) -> Cell {
        let first = rows
            .clone()
            .next()
            .and_then(|row| row.first_chunk::<4>().copied())
            .unwrap_or_default();
        let flat = rows
            .clone()
            .all(|row| row.as_chunks::<4>().0.iter().all(|pixel| *pixel == first));
        if flat {
            Cell::Flat(first)
        } else {
            Cell::Pixels(rows.flatten().copied().collect())
        }
    }

    /// Fills `out` with the pixels from the byte `from` on.
    pub(crate) fn copy(&self, from: usize, out: &mut [u8]) {
        match self {
            Cell::Flat(pixel) => {
                for part in out.as_chunks_mut::<4>().0 {
                    *part = *pixel;
                }
            }
            Cell::Pixels(pixels) => out.copy_from_slice(&pixels[from..from + out.len()]),
        }
    }

    fn weight(&self) -> usize {
        ENTRY
            + match self {
                Cell::Flat(_) => 0,
                Cell::Pixels(pixels) => pixels.len(),
            }
    }
}

struct Kept {
    cell: Cell,
    /// Drawn with others but not asked for yet: the first to go.
    spare: bool,
    used: u64,
}

#[derive(Default)]
pub(crate) struct Cells {
    kept: HashMap<CellKey, Kept>,
    bytes: usize,
    tick: u64,
}

impl Cells {
    pub(crate) fn has(&self, key: &CellKey) -> bool {
        self.kept.contains_key(key)
    }

    /// A kept cell, which counts as used now.
    pub(crate) fn get(&mut self, key: &CellKey) -> Option<&Cell> {
        self.tick += 1;
        let kept = self.kept.get_mut(key)?;
        kept.spare = false;
        kept.used = self.tick;
        Some(&kept.cell)
    }

    /// Call [`Cells::trim`] once what was asked for is taken.
    pub(crate) fn insert(&mut self, key: CellKey, cell: Cell, spare: bool) {
        self.tick += 1;
        self.bytes += cell.weight();
        let kept = Kept {
            cell,
            spare,
            used: self.tick,
        };
        if let Some(old) = self.kept.insert(key, kept) {
            self.bytes -= old.cell.weight();
        }
    }

    /// Drops the spares, then what was used longest ago, until within the limit.
    pub(crate) fn trim(&mut self) {
        if self.bytes <= CACHED_CELLS {
            return;
        }
        let mut oldest: Vec<(bool, u64, CellKey)> = self
            .kept
            .iter()
            .map(|(key, kept)| (!kept.spare, kept.used, *key))
            .collect();
        oldest.sort_unstable_by_key(|&(wanted, used, _)| (wanted, used));
        for (_, _, key) in oldest {
            if self.bytes <= CACHED_CELLS {
                break;
            }
            self.remove(&key);
        }
    }

    fn remove(&mut self, key: &CellKey) {
        if let Some(old) = self.kept.remove(key) {
            self.bytes -= old.cell.weight();
        }
    }

    pub(crate) fn forget(&mut self, document: u64) {
        let gone: Vec<CellKey> = self
            .kept
            .keys()
            .filter(|key| key.document == document)
            .copied()
            .collect();
        for key in gone {
            self.remove(&key);
        }
    }

    pub(crate) fn bytes(&self) -> usize {
        self.bytes
    }
}
