//! Puts the manifest and the icon in the program: without the first Windows gives old controls
//! and a blurred window.

use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=app.manifest");
    println!("cargo:rerun-if-changed=app.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let folder = std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo");
    println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg-bins=/MANIFESTUAC:NO");
    println!("cargo:rustc-link-arg-bins=/MANIFESTINPUT:{folder}/app.manifest");

    let icon = std::fs::read(Path::new(&folder).join("app.ico")).expect("made by tools/icon.py");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("set by cargo")).join("app.res");
    std::fs::write(&out, resources(&icon)).expect("the folder of cargo can be written");
    println!("cargo:rustc-link-arg-bins={}", out.display());
}

/// What the linker takes from the resource compiler, which this way is not needed. The icon of
/// the program is number 1.
fn resources(icon: &[u8]) -> Vec<u8> {
    const ICON: u16 = 3;
    const ICON_GROUP: u16 = 14;
    const ENTRY: usize = 16;
    let number = |at: usize| u32::from_le_bytes(icon[at..at + 4].try_into().unwrap()) as usize;
    let count = usize::from(icon[4]);

    // The first one is empty: it says that the file is of the 32-bit kind.
    let mut file = resource(0, 0, &[]);
    // In the group the place of each image in the file becomes its number.
    let mut group = icon[..6].to_vec();
    for index in 0..count {
        let entry = 6 + index * ENTRY;
        let (size, start) = (number(entry + 8), number(entry + 12));
        let id = index as u16 + 1;
        file.extend(resource(ICON, id, &icon[start..start + size]));
        group.extend(&icon[entry..entry + 12]);
        group.extend(id.to_le_bytes());
    }
    file.extend(resource(ICON_GROUP, 1, &group));
    file
}

fn resource(kind: u16, name: u16, data: &[u8]) -> Vec<u8> {
    const HEADER: u32 = 32;
    /// Says that a number follows, and not a name.
    const NUMBER: u16 = 0xFFFF;
    /// Can be moved and shared, as the resource compiler writes.
    const FLAGS: u16 = 0x1030;
    let mut bytes = Vec::new();
    bytes.extend((data.len() as u32).to_le_bytes());
    bytes.extend(HEADER.to_le_bytes());
    for part in [NUMBER, kind, NUMBER, name] {
        bytes.extend(part.to_le_bytes());
    }
    bytes.extend(0u32.to_le_bytes());
    bytes.extend(if kind == 0 { 0 } else { FLAGS }.to_le_bytes());
    // No language, version nor characteristics.
    bytes.extend([0; 10]);
    bytes.extend(data);
    bytes.resize(bytes.len().next_multiple_of(4), 0);
    bytes
}
