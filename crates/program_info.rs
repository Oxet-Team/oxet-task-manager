use std::path::{Path, PathBuf};

/// Write the resource script with the name, publisher and version that Windows
/// shows for a program file. Included by the build scripts of both programs.
fn program_info(description: &str, file_name: &str, more: &str) -> PathBuf {
    let version = env!("CARGO_PKG_VERSION");
    let numbers = ["MAJOR", "MINOR", "PATCH"]
        .map(|part| std::env::var(format!("CARGO_PKG_VERSION_{part}")).unwrap());
    let numbers = numbers.join(",");
    let script = format!(
        r#"{more}
1 VERSIONINFO
FILEVERSION {numbers},0
PRODUCTVERSION {numbers},0
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "Oxet Team"
      VALUE "FileDescription", "{description}"
      VALUE "FileVersion", "{version}"
      VALUE "OriginalFilename", "{file_name}"
      VALUE "ProductName", "Oxet Task Manager"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    );
    let path = Path::new(&std::env::var_os("OUT_DIR").unwrap()).join("program.rc");
    std::fs::write(&path, script).unwrap();
    path
}
