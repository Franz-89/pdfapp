//! Downloads the prebuilt PDFium library.
//!
//! The version and the hash of each archive are fixed here: to change version, change both.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use sha2::{Digest, Sha256};

const RELEASE: &str = "chromium/8230";
const BASE_URL: &str = "https://github.com/bblanchon/pdfium-binaries/releases/download";

struct Archive {
    os: &'static str,
    /// `None` when one archive serves every architecture of the system.
    arch: Option<&'static str>,
    file: &'static str,
    sha256: &'static str,
    /// Where the library is inside the archive.
    library: &'static str,
    library_sha256: &'static str,
}

const ARCHIVES: &[Archive] = &[
    Archive {
        os: "macos",
        arch: None,
        file: "pdfium-mac-univ.tgz",
        sha256: "e22a14f8bc8e4f735d1884f003d080da5bb61a1af7d23b6a899f9951a6a8dec0",
        library: "lib/libpdfium.dylib",
        library_sha256: "f3ea692bddbf214df1ca8ed57fda5f83dcce7785701e5c4d4caf9d36dc5e528a",
    },
    Archive {
        os: "windows",
        arch: Some("x86_64"),
        file: "pdfium-win-x64.tgz",
        sha256: "87e9e231c61305fb571cd18e2fa19f9d95a2f3604bd2214a82153da9bfaebdfa",
        library: "bin/pdfium.dll",
        library_sha256: "1e87882fd4e480fc1ced12d6fb5c1b39f0d920f00a228832422cc8bbc128cb8f",
    },
    Archive {
        os: "windows",
        arch: Some("aarch64"),
        file: "pdfium-win-arm64.tgz",
        sha256: "30d2aa5c8f29a75bb3cb4c722c41231b4c81eb0712125f1fc36a19d08e6d5fe9",
        library: "bin/pdfium.dll",
        library_sha256: "e21ee49ce64907a8235ae7b26f16b6c8c9a0b2dd48f152c8059ce6bb6acb636b",
    },
    Archive {
        os: "linux",
        arch: Some("x86_64"),
        file: "pdfium-linux-x64.tgz",
        sha256: "c6574db9540041abed514ec5ab51a764a281b9c36bee764b81397ac39ead63a8",
        library: "lib/libpdfium.so",
        library_sha256: "340067b494c56e33cd99e952cb0f35e34b66e2bc5a92681b877ea3a54162c931",
    },
    Archive {
        os: "linux",
        arch: Some("aarch64"),
        file: "pdfium-linux-arm64.tgz",
        sha256: "2aa7b6864f8640a3d529ccbb9658c57c43a95eb311e0e6eafcf663dd44ae5842",
        library: "lib/libpdfium.so",
        library_sha256: "c85910b59a09720fa57cc292917fd6582901d17f62372f6a2ebc82eb09513b2e",
    },
];

fn archive_for(os: &str, arch: &str) -> Option<&'static Archive> {
    ARCHIVES
        .iter()
        .find(|archive| archive.os == os && archive.arch.is_none_or(|wanted| wanted == arch))
}

/// Puts the library, its version and the license texts in `vendor/pdfium`. Does nothing when
/// the right version is already there.
pub fn fetch() -> Result<(), String> {
    let (os, arch) = (std::env::consts::OS, std::env::consts::ARCH);
    let archive =
        archive_for(os, arch).ok_or_else(|| format!("no PDFium archive for {os} on {arch}"))?;

    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask is inside the repository");
    let vendor = root.join("vendor");
    let dest = vendor.join("pdfium");
    let library = dest.join(Path::new(archive.library).file_name().expect("a file"));
    let stamp = dest.join("VERSION");
    let version = format!("{RELEASE} {}", archive.sha256);
    if is_installed(archive, &library, &stamp, &version) {
        println!("PDFium {RELEASE} is already in {}", dest.display());
        return Ok(());
    }

    let work = vendor.join(format!("pdfium-{}.tmp", std::process::id()));
    let result = download_and_unpack(archive, &work)
        .and_then(|unpacked| install(&unpacked, archive, &dest, &stamp, &version));
    let _ = fs::remove_dir_all(&work);
    result?;
    println!("PDFium {RELEASE} is in {}", dest.display());
    Ok(())
}

/// Looks at the library itself, not only at the note beside it: the folder may come from a
/// cache, and the workers run what is in it.
fn is_installed(archive: &Archive, library: &Path, stamp: &Path, version: &str) -> bool {
    fs::read_to_string(stamp).is_ok_and(|text| text.trim() == version)
        && fs::read(library).is_ok_and(|bytes| sha256_hex(&bytes) == archive.library_sha256)
}

fn download_and_unpack(archive: &Archive, work: &Path) -> Result<PathBuf, String> {
    let unpacked = work.join("unpacked");
    fs::create_dir_all(&unpacked).map_err(|e| format!("{}: {e}", unpacked.display()))?;

    // curl and tar come with macOS, Windows 10 and later, and practically every Linux.
    let url = format!(
        "{BASE_URL}/{}/{}",
        RELEASE.replace('/', "%2F"),
        archive.file
    );
    run(Command::new("curl").current_dir(work).args([
        "--fail",
        "--location",
        "--silent",
        "--show-error",
        "--retry",
        "3",
        "--output",
        archive.file,
        &url,
    ]))?;

    let bytes = fs::read(work.join(archive.file)).map_err(|e| e.to_string())?;
    let actual = sha256_hex(&bytes);
    if actual != archive.sha256 {
        return Err(format!(
            "{} has SHA-256 {actual}, expected {}",
            archive.file, archive.sha256
        ));
    }

    // Relative paths only: the tar of Git for Windows takes `C:` for the name of a host.
    run(Command::new("tar")
        .current_dir(&unpacked)
        .args(["-xzf", &format!("../{}", archive.file)]))?;
    Ok(unpacked)
}

fn install(
    unpacked: &Path,
    archive: &Archive,
    dest: &Path,
    stamp: &Path,
    version: &str,
) -> Result<(), String> {
    let context = |e: std::io::Error| format!("{}: {e}", dest.display());
    if dest.exists() {
        fs::remove_dir_all(dest).map_err(context)?;
    }
    fs::create_dir_all(dest).map_err(context)?;
    let library = unpacked.join(archive.library);
    let actual = sha256_hex(&fs::read(&library).map_err(context)?);
    if actual != archive.library_sha256 {
        return Err(format!(
            "{} has SHA-256 {actual}, expected {}",
            archive.library, archive.library_sha256
        ));
    }
    let name = library.file_name().expect("the library is a file");
    fs::copy(&library, dest.join(name)).map_err(context)?;
    // The app ships these texts together with the library.
    fs::copy(unpacked.join("LICENSE"), dest.join("LICENSE")).map_err(context)?;
    let licenses = unpacked.join("licenses");
    if licenses.is_dir() {
        fs::rename(&licenses, dest.join("licenses")).map_err(context)?;
    }
    fs::write(stamp, version).map_err(context)
}

fn run(command: &mut Command) -> Result<(), String> {
    let program = command.get_program().to_string_lossy().into_owned();
    match command.status() {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(format!("{program} failed: {status}")),
        Err(error) => Err(format!("cannot run {program}: {error}")),
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_like_everyone_else() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn every_supported_system_has_an_archive() {
        for (os, arch, file) in [
            ("macos", "aarch64", "pdfium-mac-univ.tgz"),
            ("macos", "x86_64", "pdfium-mac-univ.tgz"),
            ("windows", "x86_64", "pdfium-win-x64.tgz"),
            ("linux", "x86_64", "pdfium-linux-x64.tgz"),
        ] {
            assert_eq!(archive_for(os, arch).map(|a| a.file), Some(file));
        }
        assert!(archive_for("linux", "riscv64").is_none());
        for archive in ARCHIVES {
            assert_eq!(archive.sha256.len(), 64);
            assert_eq!(archive.library_sha256.len(), 64);
        }
    }

    #[test]
    fn a_library_that_was_changed_is_not_trusted() {
        let folder = std::env::temp_dir().join(format!("pdfapp-xtask-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let (library, stamp) = (folder.join("library"), folder.join("VERSION"));
        let archive = Archive {
            os: "",
            arch: None,
            file: "",
            sha256: "",
            library: "",
            // Of "abc".
            library_sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        };
        let installed = || is_installed(&archive, &library, &stamp, "1");
        fs::write(&stamp, "1").unwrap();
        assert!(!installed(), "there is no library");
        fs::write(&library, "abc").unwrap();
        assert!(installed());
        fs::write(&library, "abd").unwrap();
        assert!(!installed(), "the library was changed");
        fs::write(&library, "abc").unwrap();
        fs::write(&stamp, "2").unwrap();
        assert!(!installed(), "it is another version");
        fs::remove_dir_all(folder).unwrap();
    }
}
