fn main() {
    // The testing backend and the MCP server find elements through debug info in the generated
    // code (ADR 0012). Release builds leave it out.
    let debug_info = std::env::var("PROFILE").as_deref() != Ok("release")
        || std::env::var_os("CARGO_FEATURE_MCP").is_some();
    let config = slint_build::CompilerConfiguration::new().with_debug_info(debug_info);
    slint_build::compile_with_config("ui/main.slint", config).expect("Slint UI compiles");
}
