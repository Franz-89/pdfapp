//! What the Flatpak says of the app agrees with the code. The name is provisional: whoever changes
//! it in the code is told here which files still hold the old one.

use std::fs;
use std::path::Path;

use pdfapp_core::APP_NAME;
use pdfapp_linux::APP_ID;

fn read(path: &str) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("linux is inside the repository");
    fs::read_to_string(root.join(path)).unwrap_or_else(|error| panic!("{path}: {error}"))
}

fn has_lines(path: &str, lines: &[String]) {
    let text = read(path);
    for line in lines {
        let is_there = text.lines().any(|found| found.trim() == line);
        assert!(is_there, "{path} has no line `{line}`");
    }
}

#[test]
fn the_files_of_the_package_have_the_name_and_the_identifier_of_the_code() {
    has_lines(
        &format!("linux/flatpak/{APP_ID}.yml"),
        &[format!("app-id: {APP_ID}"), format!("command: {APP_NAME}")],
    );
    has_lines(
        &format!("linux/data/{APP_ID}.desktop"),
        &[
            format!("Name={APP_NAME}"),
            format!("Icon={APP_ID}"),
            format!("Exec={APP_NAME} %F"),
        ],
    );
    has_lines(
        &format!("linux/data/{APP_ID}.metainfo.xml"),
        &[
            format!("<id>{APP_ID}</id>"),
            format!("<name>{APP_NAME}</name>"),
            format!("<binary>{APP_NAME}</binary>"),
            format!("<launchable type=\"desktop-id\">{APP_ID}.desktop</launchable>"),
        ],
    );
    has_lines(
        &format!("linux/data/{APP_ID}.service"),
        &[
            format!("Name={APP_ID}"),
            format!("Exec=/app/bin/{APP_NAME} --gapplication-service"),
        ],
    );
    for icon in [
        format!("linux/data/icons/scalable/apps/{APP_ID}.svg"),
        format!("linux/data/icons/symbolic/apps/{APP_ID}-symbolic.svg"),
    ] {
        read(&icon);
    }
}

#[test]
fn the_package_installs_the_programs_under_the_names_of_the_code() {
    has_lines(
        &format!("linux/flatpak/{APP_ID}.yml"),
        &[
            format!("- install -Dm755 linux/target/release/{APP_NAME} /app/bin/{APP_NAME}"),
            format!("- install -Dm755 target/release/{APP_NAME} /app/bin/{APP_NAME}-cli"),
            format!("- install -Dm755 target/release/{APP_NAME}-worker /app/bin/{APP_NAME}-worker"),
        ],
    );
    has_lines(
        ".github/workflows/flatpak.yml",
        &[format!("manifest-path: linux/flatpak/{APP_ID}.yml")],
    );
}

#[test]
fn the_package_has_the_pdfium_of_the_other_builds() {
    let manifest = read(&format!("linux/flatpak/{APP_ID}.yml"));
    let pinned = read("xtask/src/pdfium.rs");
    // The text between the quotes after `key`, in `text`.
    let quoted = |text: &str, key: &str| {
        let after = text.split_once(key).unwrap_or_else(|| panic!("no {key}")).1;
        after.split('"').nth(1).expect("a string").to_owned()
    };
    let release = quoted(&pinned, "const RELEASE").replace('/', "%2F");
    for arch in ["x86_64", "aarch64"] {
        let wanted = format!("os: \"linux\",\n        arch: Some(\"{arch}\")");
        let archive = pinned.split_once(&wanted).expect("an archive for Linux").1;
        let file = quoted(archive, "file:");
        let sha256 = quoted(archive, "sha256:");
        let source = format!(
            "only-arches: [{arch}]\n        url: https://github.com/bblanchon/pdfium-binaries/releases/download/{release}/{file}\n        sha256: {sha256}\n"
        );
        assert!(manifest.contains(&source), "the manifest has no\n{source}");
    }
}
