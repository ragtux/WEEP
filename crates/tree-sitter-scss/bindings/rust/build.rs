fn main() {
    let src_dir = std::path::Path::new("src");

    let mut c_config = cc::Build::new();
    // WEEP: MSVC's cl takes no GCC-style -W flag (D8021), so the warning is
    // silenced per compiler, as tree-sitter-less 1.0.0's build script does.
    if cfg!(target_env = "msvc") {
        c_config.flag("/wd4100");
    } else {
        c_config.flag("-Wno-unused-parameter");
    }
    c_config.std("c11").include(src_dir);

    let parser_path = src_dir.join("parser.c");
    c_config.file(&parser_path);
    println!("cargo:rerun-if-changed={}", parser_path.to_str().unwrap());

    let scanner_path = src_dir.join("scanner.c");
    c_config.file(&scanner_path);
    println!("cargo:rerun-if-changed={}", scanner_path.to_str().unwrap());

    c_config.compile("tree-sitter-scss");
}
