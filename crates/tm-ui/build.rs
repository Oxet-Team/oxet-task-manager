include!("../program_info.rs");

fn main() {
    println!("cargo:rerun-if-changed=../program_info.rs");
    println!("cargo:rerun-if-changed=app.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let icon = std::fs::canonicalize("app.ico").unwrap();
        // The resource compiler does not know the `\\?\` form of a path.
        let icon = icon
            .to_string_lossy()
            .replace(r"\\?\", "")
            .replace('\\', "/");
        let icon = format!("1 ICON \"{icon}\"");
        let script = program_info("Oxet Task Manager", "oxet-task-manager.exe", &icon);
        // GPUI embeds its own Windows manifest (DPI awareness and common
        // controls). Leave it out here to avoid CVT1100.
        embed_resource::compile(script, embed_resource::NONE);
    }
}
