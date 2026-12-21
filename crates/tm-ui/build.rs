fn main() {
    println!("cargo:rerun-if-changed=app.rc");
    println!("cargo:rerun-if-changed=app.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // GPUI embeds its own Windows manifest (DPI awareness and common
        // controls). Embed only the application icon to avoid CVT1100.
        embed_resource::compile("app.rc", embed_resource::NONE);
    }
}
