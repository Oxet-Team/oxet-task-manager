//! Windows, and Oxet itself, show the name and publisher in the program file.

#![cfg(windows)]

fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

/// A text from the version information of a program file.
fn info(file: &[u8], key: &str) -> Option<String> {
    let key = utf16(&format!("{key}\0"));
    let start = file.windows(key.len()).position(|part| part == key)? + key.len();
    let units = file[start..].as_chunks::<2>().0.iter();
    let value: Vec<u16> = units
        .map(|unit| u16::from_le_bytes(*unit))
        .skip_while(|unit| *unit == 0)
        .take_while(|unit| *unit != 0)
        .collect();
    String::from_utf16(&value).ok()
}

#[test]
fn the_program_file_says_what_it_is() {
    let file = std::fs::read(env!("CARGO_BIN_EXE_oxet-priority-helper")).unwrap();
    let text = |key| info(&file, key);
    assert_eq!(
        text("FileDescription").as_deref(),
        Some("Oxet Priority Helper")
    );
    assert_eq!(text("CompanyName").as_deref(), Some("Oxet Team"));
    assert_eq!(text("ProductName").as_deref(), Some("Oxet Task Manager"));
    assert_eq!(
        text("OriginalFilename").as_deref(),
        Some("oxet-priority-helper.exe")
    );
    for key in ["FileVersion", "ProductVersion"] {
        assert_eq!(text(key).as_deref(), Some(env!("CARGO_PKG_VERSION")));
    }
}
