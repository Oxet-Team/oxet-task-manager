include!("../program_info.rs");

fn main() {
    println!("cargo:rerun-if-changed=../program_info.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let name = "oxet-priority-helper";
        let script = program_info("Oxet Priority Helper", &format!("{name}.exe"), "");
        // Only for the program. Oxet also uses the library, and has its own.
        embed_resource::compile_for(script, [name], embed_resource::NONE);
    }
}
