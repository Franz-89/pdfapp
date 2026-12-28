//! The libraries a Windows program asks for when it starts, read from the file itself.
//!
//! What we give out has to start on a Windows 10 that has nothing else installed. The machines
//! that build have the Visual C++ runtime, so only the file can tell.

/// Runtimes that do not come with Windows. The universal C runtime does.
const NOT_IN_WINDOWS: &[&str] = &[
    "vcruntime",
    "msvcp",
    "concrt",
    "vcomp",
    "libstdc++",
    "libgcc",
];

/// Fails when the program needs a library that Windows may not have.
pub fn check(file: &[u8]) -> Result<Vec<String>, String> {
    let names = imports(file).ok_or("not a Windows program")?;
    let missing: Vec<&str> = names
        .iter()
        .map(String::as_str)
        .filter(|name| {
            let name = name.to_ascii_lowercase();
            NOT_IN_WINDOWS.iter().any(|start| name.starts_with(start))
        })
        .collect();
    if missing.is_empty() {
        Ok(names)
    } else {
        Err(format!(
            "needs {}, which Windows may not have",
            missing.join(", ")
        ))
    }
}

/// The names in the two tables of imports: those loaded at the start and those loaded later.
fn imports(file: &[u8]) -> Option<Vec<String>> {
    let short = |at: usize| Some(u16::from_le_bytes(file.get(at..at + 2)?.try_into().ok()?));
    let long = |at: usize| Some(u32::from_le_bytes(file.get(at..at + 4)?.try_into().ok()?));
    if file.get(..2)? != b"MZ" {
        return None;
    }
    let header = long(0x3C)? as usize;
    if file.get(header..header + 4)? != b"PE\0\0" {
        return None;
    }
    let sections = usize::from(short(header + 6)?);
    let optional = header + 24;
    // The list of tables comes later in a 64-bit program.
    let tables = optional
        + match short(optional)? {
            0x10B => 96,
            0x20B => 112,
            _ => return None,
        };
    let first_section = optional + usize::from(short(header + 20)?);
    // Where in the file is what will be at this address in memory.
    let place = |address: u32| {
        (0..sections).find_map(|index| {
            let section = first_section + index * 40;
            let start = long(section + 12)?;
            let size = long(section + 16)?.max(long(section + 8)?);
            let inside = address.checked_sub(start).filter(|inside| *inside < size)?;
            Some((long(section + 20)? + inside) as usize)
        })
    };
    let mut names = Vec::new();
    // The number of the table, the size of one entry, and where the name is in the entry.
    for (table, size, name_at) in [(1, 20, 12), (13, 32, 4)] {
        let address = long(tables + table * 8)?;
        if address == 0 {
            continue;
        }
        let mut entry = place(address)?;
        loop {
            let name = long(entry + name_at)?;
            if name == 0 {
                break;
            }
            let text = file.get(place(name)?..)?;
            let end = text.iter().position(|byte| *byte == 0)?;
            names.push(String::from_utf8_lossy(&text[..end]).into_owned());
            entry += size;
        }
    }
    Some(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A program with one section and these libraries in its table of imports.
    fn program(names: &[&str]) -> Vec<u8> {
        const HEADER: usize = 0x40;
        const OPTIONAL: usize = HEADER + 24;
        const OPTIONAL_SIZE: usize = 112 + 16 * 8;
        const SECTION: usize = OPTIONAL + OPTIONAL_SIZE;
        const DATA: usize = 0x200;
        const ADDRESS: u32 = 0x1000;
        let mut file = vec![0; DATA + 0x400];
        let mut put = |at: usize, bytes: &[u8]| file[at..at + bytes.len()].copy_from_slice(bytes);
        put(0, b"MZ");
        put(0x3C, &(HEADER as u32).to_le_bytes());
        put(HEADER, b"PE\0\0");
        put(HEADER + 6, &1u16.to_le_bytes());
        put(HEADER + 20, &(OPTIONAL_SIZE as u16).to_le_bytes());
        put(OPTIONAL, &0x20Bu16.to_le_bytes());
        put(OPTIONAL + 112 + 8, &ADDRESS.to_le_bytes());
        put(SECTION + 8, &0x400u32.to_le_bytes());
        put(SECTION + 12, &ADDRESS.to_le_bytes());
        put(SECTION + 16, &0x400u32.to_le_bytes());
        put(SECTION + 20, &(DATA as u32).to_le_bytes());
        for (index, name) in names.iter().enumerate() {
            let text = 0x200 + index * 0x20;
            put(
                DATA + index * 20 + 12,
                &(ADDRESS + text as u32).to_le_bytes(),
            );
            put(DATA + text, name.as_bytes());
        }
        file
    }

    #[test]
    fn what_windows_has_is_accepted_and_the_rest_refused() {
        let good = ["KERNEL32.dll", "api-ms-win-crt-heap-l1-1-0.dll"];
        assert_eq!(check(&program(&good)), Ok(good.map(String::from).to_vec()));
        let error = check(&program(&["KERNEL32.dll", "VCRUNTIME140.dll"])).unwrap_err();
        assert!(error.contains("VCRUNTIME140.dll"), "{error}");
        assert!(check(b"not a program").is_err());
    }
}
