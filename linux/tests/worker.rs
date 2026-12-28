//! The app's own folder has the worker and, beside it, PDFium: `tools/check.sh build` puts them
//! there, the way a package does.

use std::path::Path;

use pdfapp_core::{Engine, EngineConfig, InputFile};

/// A page of 200 x 100 points with nothing on it. PDFium rebuilds the missing table of objects.
const PAGE: &str = "%PDF-1.4
1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj
2 0 obj << /Type /Pages /Kids [3 0 R] /Count 1 >> endobj
3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] >> endobj
trailer << /Root 1 0 R >>
%%EOF
";

#[test]
fn the_worker_beside_the_app_draws_a_page() {
    let folder = Path::new(env!("CARGO_BIN_EXE_pdfapp"))
        .parent()
        .expect("a program is in a folder");
    let engine = Engine::new(EngineConfig::new(folder.join("pdfapp-worker")))
        .expect("the worker is beside the app: run tools/check.sh build");
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("page.pdf");
    std::fs::write(&path, PAGE).unwrap();

    let bitmap = engine.render(&InputFile::new(path), 0, 100).unwrap();

    assert_eq!((bitmap.width, bitmap.height), (100, 50));
}
