//! The rows. Rust first: the pack every common tool is tried on first.

use super::{Install, Language, Program, Roots, Server};

/// What a row has when it has nothing above rung 0.
const TEXT: Language = Language {
    id: "",
    name: "",
    extensions: &[],
    file_names: &[],
    grammar: None,
    line_comment: None,
    block_comment: None,
    auto_pairs: true,
    servers: &[],
    toolchain: None,
    adapter: None,
    test_runner: None,
    build_tool: None,
    manifests: &[],
    run_types: &[],
};

/// Every language WEEP knows.
pub static LANGUAGES: &[Language] = &[
    Language {
        id: "rust",
        name: "Rust",
        extensions: &["rs"],
        grammar: Some("rust"),
        line_comment: Some("// "),
        block_comment: Some(("/*", "*/")),
        servers: &["rust-analyzer"],
        toolchain: Some("rust"),
        adapter: Some("lldb-dap"),
        test_runner: Some("libtest"),
        build_tool: Some("cargo"),
        manifests: &["Cargo.toml"],
        run_types: &["cargo"],
        ..TEXT
    },
    Language {
        id: "json",
        name: "JSON",
        extensions: &["json"],
        grammar: Some("json"),
        ..TEXT
    },
    Language {
        id: "jsonc",
        name: "JSON",
        extensions: &["jsonc"],
        grammar: Some("json"),
        ..TEXT
    },
    Language {
        id: "toml",
        name: "TOML",
        extensions: &["toml"],
        grammar: Some("toml"),
        line_comment: Some("# "),
        ..TEXT
    },
    Language {
        id: "markdown",
        name: "Markdown",
        extensions: &["md", "markdown"],
        grammar: Some("markdown"),
        block_comment: Some(("<!--", "-->")),
        ..TEXT
    },
];

/// Every language server WEEP knows.
pub static SERVERS: &[Server] = &[Server {
    id: "rust-analyzer",
    name: "rust-analyzer",
    programs: &[Program {
        name: "rust-analyzer",
        args: &[],
    }],
    root_markers: &["Cargo.toml", "rust-project.json"],
    // One for the workspace: it finds the Cargo workspaces below the root
    // itself, and the linter, the Cargo tool and the toolchain choice are
    // the workspace's.
    roots: Roots::Workspace,
    // Fleet's own keys.
    settings: "rust-analyzer",
    section: "rust-analyzer",
    init_from_settings: true,
    toolchain: Some("rust"),
    rust_analyzer: true,
    install: Some(Install {
        line: "rustup component add rust-analyzer",
        into_folder: None,
    }),
}];
