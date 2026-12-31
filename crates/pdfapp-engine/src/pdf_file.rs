//! The file that PDFium reads.

use std::fs::File;
use std::io::{Read, Result, Seek, SeekFrom};

/// PDFium believes the number of pages that a file says, and counts them only if there is none.
const COUNT: &[u8] = b"/Count";

/// How far a byte of [`COUNT`] can be from the others.
const AROUND: u64 = COUNT.len() as u64 - 1;

/// A file as it is, or without the numbers of pages that it says: a wrong one does not need a
/// corrected copy of the whole document in memory.
pub struct PdfFile {
    file: File,
    /// Reads `/count` in place of `/Count`, a name that means nothing.
    hides_count: bool,
}

impl PdfFile {
    pub fn new(file: File, hides_count: bool) -> PdfFile {
        PdfFile { file, hides_count }
    }
}

impl Read for PdfFile {
    fn read(&mut self, buffer: &mut [u8]) -> Result<usize> {
        if !self.hides_count {
            return self.file.read(buffer);
        }
        let start = self.file.stream_position()?;
        let read = self.file.read(buffer)?;
        // The name can be cut by the end of what is asked.
        let before = start.min(AROUND);
        self.file.seek(SeekFrom::Start(start - before))?;
        let mut whole = Vec::new();
        let wanted = before + read as u64 + AROUND;
        (&mut self.file).take(wanted).read_to_end(&mut whole)?;
        self.file.seek(SeekFrom::Start(start + read as u64))?;
        for at in 0..whole.len().saturating_sub(COUNT.len() - 1) {
            if whole[at..].starts_with(COUNT)
                && let Some(capital) = (at + 1).checked_sub(before as usize)
                && capital < read
            {
                buffer[capital] = b'c';
            }
        }
        Ok(read)
    }
}

impl Seek for PdfFile {
    fn seek(&mut self, to: SeekFrom) -> Result<u64> {
        self.file.seek(to)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_count_is_read_wherever_the_reading_is_cut() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.pdf");
        let text = b"/Count 3 /Kids /Counted /Coun /Count";
        std::fs::write(&path, text).unwrap();
        let open = |hides_count| PdfFile::new(File::open(&path).unwrap(), hides_count);
        for size in 1..=text.len() {
            let mut read = Vec::new();
            let mut file = open(true);
            let mut part = vec![0; size];
            loop {
                let count = file.read(&mut part).unwrap();
                if count == 0 {
                    break;
                }
                read.extend_from_slice(&part[..count]);
            }
            assert_eq!(read, b"/count 3 /Kids /counted /Coun /count", "{size}");
        }
        let mut file = open(true);
        file.seek(SeekFrom::Start(1)).unwrap();
        let mut part = [0; 3];
        file.read_exact(&mut part).unwrap();
        assert_eq!(&part, b"cou");

        let mut whole = Vec::new();
        open(false).read_to_end(&mut whole).unwrap();
        assert_eq!(whole, text);
    }
}
