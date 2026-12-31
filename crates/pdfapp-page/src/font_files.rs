//! Where the files of the included fonts are: inside the program, or beside it.
//!
//! A package with several programs that write text, or with one for two processors, would have the
//! same 4.4 MB in each. It is built with [`VARIABLE_BESIDE`] in the environment and has them once, in
//! a folder. All other builds, those of the tests too, have them inside.

use std::env;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// `PDFAPP_FONTS_BESIDE=1 cargo build` leaves the fonts out of the programs.
const IS_BESIDE: bool = option_env!("PDFAPP_FONTS_BESIDE").is_some();

/// The folder of the fonts, before every other place.
const FOLDER_VARIABLE: &str = "PDFAPP_FONTS_DIR";

pub(crate) struct FontFile {
    /// As it is inside the file, too.
    pub name: &'static str,
    /// Of the file in the release: see [`sum`].
    size: usize,
    sum: u64,
    /// Empty when it is beside the program.
    inside: &'static [u8],
    found: OnceLock<Result<&'static [u8], FontUnavailable>>,
}

macro_rules! font {
    ($name:literal, $size:literal, $sum:literal) => {
        FontFile {
            name: $name,
            size: $size,
            sum: $sum,
            inside: if IS_BESIDE {
                &[]
            } else {
                include_bytes!(concat!("../fonts/", $name, ".ttf"))
            },
            found: OnceLock::new(),
        }
    };
}

/// In the order of `FontId::index`.
pub(crate) static FILES: [FontFile; 12] = [
    font!("LiberationSans-Regular", 410712, 0x14e7_ac28_27ae_23e8),
    font!("LiberationSans-Bold", 414456, 0xe219_3338_0d5d_fa4e),
    font!("LiberationSans-Italic", 415816, 0xa2f0_1c64_8ed7_ab31),
    font!("LiberationSans-BoldItalic", 408996, 0x6e30_479d_e763_dc87),
    font!("LiberationSerif-Regular", 393576, 0xd335_4aa8_61f8_7f53),
    font!("LiberationSerif-Bold", 370096, 0xa77a_50fb_c4e6_0497),
    font!("LiberationSerif-Italic", 375632, 0x5bf1_00e2_6de7_6943),
    font!("LiberationSerif-BoldItalic", 376772, 0x4c5e_1579_8098_8a39),
    font!("LiberationMono-Regular", 319508, 0x8cd0_d658_1d81_be90),
    font!("LiberationMono-Bold", 307996, 0xd12f_e3fc_4c69_17cb),
    font!("LiberationMono-Italic", 281536, 0xed9c_2797_63cb_6493),
    font!("LiberationMono-BoldItalic", 284068, 0xe65e_3070_184e_ad48),
];

/// The file of an included font is not where the program has it, or is not that of the release. The
/// words are for developers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontUnavailable(String);

impl fmt::Display for FontUnavailable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for FontUnavailable {}

impl FontFile {
    /// Read and checked the first time, when it is beside the program. It stays in memory.
    pub fn bytes(&'static self) -> Result<&'static [u8], FontUnavailable> {
        if !IS_BESIDE {
            return Ok(self.inside);
        }
        let found = self.found.get_or_init(|| {
            let bytes = self.read(&folders())?;
            Ok(Box::leak(bytes.into_boxed_slice()))
        });
        found.clone()
    }

    /// The first with this name. If that is another file, there is no looking further: something is
    /// wrong with the program.
    fn read(&self, folders: &[PathBuf]) -> Result<Vec<u8>, FontUnavailable> {
        let name = format!("{}.ttf", self.name);
        let path = folders.iter().map(|folder| folder.join(&name));
        let Some(path) = path.into_iter().find(|path| path.is_file()) else {
            return Err(FontUnavailable(format!("no {name} in {folders:?}")));
        };
        let wrong = |why: &str| FontUnavailable(format!("{}: {why}", path.display()));
        // Before reading it: a wrong one may be of any size.
        let size = fs::metadata(&path).map_err(|error| wrong(&error.to_string()))?;
        if size.len() != self.size as u64 {
            return Err(wrong("not the file of the release"));
        }
        let bytes = fs::read(&path).map_err(|error| wrong(&error.to_string()))?;
        if bytes.len() != self.size || sum(&bytes) != self.sum {
            return Err(wrong("not the file of the release"));
        }
        Ok(bytes)
    }
}

/// FNV-1a. It is there for a damaged file, or one of another release; whoever can put a false font in
/// the package can change the program as well.
fn sum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |sum, &byte| {
        (sum ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
    })
}

fn folders() -> Vec<PathBuf> {
    let named = env::var_os(FOLDER_VARIABLE).map(PathBuf::from);
    let program = env::current_exe().and_then(|program| program.canonicalize());
    let beside = program
        .ok()
        .and_then(|program| Some(places(program.parent()?)));
    named
        .into_iter()
        .chain(beside.into_iter().flatten())
        .collect()
}

/// Where a package has the fonts, from the folder of its programs.
fn places(programs: &Path) -> [PathBuf; 2] {
    // The second is inside a Mac app.
    [programs.join("fonts"), programs.join("../Resources/Fonts")]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("fonts")
    }

    #[test]
    fn every_file_of_the_release_is_accepted() {
        for file in &FILES {
            let bytes = file.read(&[release()]).unwrap();
            assert_eq!(bytes, file.bytes().unwrap(), "{}", file.name);
        }
    }

    #[test]
    fn a_file_that_is_missing_or_changed_is_refused_and_named() {
        let folder = tempfile::tempdir().unwrap();
        let folders = [folder.path().to_owned(), release()];
        let [file, other, ..] = &FILES;
        let path = folder.path().join(format!("{}.ttf", file.name));
        let refused = |folders: &[PathBuf]| {
            let error = file.read(folders).unwrap_err().to_string();
            assert!(error.contains(file.name), "{error}");
        };

        refused(&folders[..1]);
        assert!(file.read(&folders).is_ok(), "it is in the second folder");

        // From here on the right one in the second folder does not count.
        let good = fs::read(release().join(format!("{}.ttf", file.name))).unwrap();
        let another = fs::read(release().join(format!("{}.ttf", other.name))).unwrap();
        let mut changed = good.clone();
        changed[good.len() / 2] ^= 1;
        let longer = [good.as_slice(), &[0]].concat();
        for wrong in [&another, &changed, &longer, &good[..100].to_vec(), &vec![]] {
            fs::write(&path, wrong).unwrap();
            refused(&folders);
        }
        fs::write(&path, &good).unwrap();
        assert!(file.read(&folders).is_ok());
    }

    #[test]
    fn a_package_has_them_beside_its_programs_or_in_the_resources_of_the_mac_app() {
        let package = tempfile::tempdir().unwrap();
        let programs = package.path().join("Contents/MacOS");
        fs::create_dir_all(&programs).unwrap();
        let file = &FILES[0];
        for folder in ["Contents/Resources/Fonts", "Contents/MacOS/fonts"] {
            let folder = package.path().join(folder);
            fs::create_dir_all(&folder).unwrap();
            let name = format!("{}.ttf", file.name);
            fs::copy(release().join(&name), folder.join(&name)).unwrap();
            assert!(file.read(&places(&programs)).is_ok(), "{folder:?}");
            fs::remove_dir_all(&folder).unwrap();
        }
    }
}
