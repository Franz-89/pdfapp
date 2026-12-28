//! Where the program that opens the PDFs is.

use std::ffi::OsString;
use std::path::PathBuf;

use pdfapp_core::{EngineConfig, PdfError};

/// Another worker than the one beside the app, while developing.
pub const VARIABLE: &str = "PDFAPP_WORKER";

/// The worker named by the value of [`VARIABLE`], if it names one.
pub fn named(value: Option<OsString>) -> Option<PathBuf> {
    value.filter(|path| !path.is_empty()).map(PathBuf::from)
}

/// The engine with the worker beside the app, or with the one `named` by [`VARIABLE`]. PDFium is
/// found by the worker, beside itself.
pub fn config(named: Option<OsString>) -> Result<EngineConfig, PdfError> {
    match self::named(named) {
        Some(path) => Ok(EngineConfig::new(path)),
        None => EngineConfig::beside_this_program(),
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::path::Path;

    use super::*;

    #[test]
    fn the_worker_is_beside_the_program() {
        let config = config(None).unwrap();
        let here = std::env::current_exe().unwrap().canonicalize().unwrap();
        assert_eq!(config.worker, here.with_file_name("pdfapp-worker"));
    }

    #[test]
    fn the_environment_can_name_another_one() {
        let config = config(Some(OsString::from("/elsewhere/worker"))).unwrap();
        assert_eq!(config.worker, Path::new("/elsewhere/worker"));
    }

    #[test]
    fn an_empty_variable_is_not_a_worker() {
        let beside = config(None).unwrap().worker;
        assert_eq!(config(Some(OsString::new())).unwrap().worker, beside);
    }
}
