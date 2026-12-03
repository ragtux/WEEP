//! The rows. Rust first: the pack every common tool is tried on first.

use super::{Install, Language, Package, Program, Roots, Section, Server};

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
        id: "typescript",
        name: "TypeScript",
        extensions: &["ts", "mts", "cts"],
        grammar: Some("typescript"),
        ..WEB
    },
    Language {
        id: "typescriptreact",
        name: "TypeScript JSX",
        extensions: &["tsx"],
        grammar: Some("tsx"),
        ..WEB
    },
    Language {
        id: "javascript",
        name: "JavaScript",
        extensions: &["js", "mjs", "cjs"],
        grammar: Some("javascript"),
        ..WEB
    },
    Language {
        id: "javascriptreact",
        name: "JavaScript JSX",
        extensions: &["jsx"],
        grammar: Some("javascript"),
        ..WEB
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

/// What the four web languages share: the comment marks, a type server
/// and a linter on every file (M11's proof, the web pack's first step).
const WEB: Language = Language {
    line_comment: Some("// "),
    block_comment: Some(("/*", "*/")),
    servers: &["typescript", "eslint"],
    ..TEXT
};

/// Every language server WEEP knows.
pub static SERVERS: &[Server] = &[
    RUST_ANALYZER,
    // A TypeScript server, for JavaScript too. vtsls first (it wraps the
    // TypeScript extension's own server and reads its settings), else
    // typescript-language-server; both run the project's own TypeScript
    // when it has one. The web pack settles the choice per project.
    Server {
        id: "typescript",
        name: "TypeScript",
        programs: &[
            Program {
                name: "vtsls",
                args: &["--stdio"],
            },
            Program {
                name: "typescript-language-server",
                args: &["--stdio"],
            },
        ],
        root_markers: &["tsconfig.json", "jsconfig.json", "package.json"],
        // One for the workspace: it finds each file's `tsconfig.json`.
        roots: Roots::Workspace,
        settings: "weep.vtsls",
        section: "vtsls",
        more_sections: &[
            Section {
                settings: "weep.typescript",
                section: "typescript",
            },
            Section {
                settings: "weep.javascript",
                section: "javascript",
            },
        ],
        defaults: "",
        init_from_settings: false,
        toolchain: None,
        rust_analyzer: false,
        install: Some(Install {
            line: "npm install -g @vtsls/language-server typescript",
            into_folder: Some(Package {
                manager: "npm",
                packages: &["@vtsls/language-server", "typescript"],
            }),
        }),
    },
    // ESLint's server (the VS Code extension's, as `vscode-langservers-extracted`
    // ships it). It lints with the project's own `eslint` package and says
    // nothing where there is none.
    Server {
        id: "eslint",
        name: "ESLint",
        programs: &[Program {
            name: "vscode-eslint-language-server",
            args: &["--stdio"],
        }],
        root_markers: &[
            "eslint.config.js",
            "eslint.config.mjs",
            "eslint.config.cjs",
            "eslint.config.ts",
            ".eslintrc.json",
            ".eslintrc.js",
            ".eslintrc.cjs",
            "package.json",
        ],
        roots: Roots::Workspace,
        settings: "weep.eslint",
        // It asks for its settings without a section, per file.
        section: "",
        more_sections: &[],
        // The server reads every one of these without a fallback (the VS
        // Code extension always sends them): its own defaults, but for
        // `workingDirectory`, where "auto" finds the folder of the file's
        // configuration without being told the workspace's.
        defaults: r#"{
            "validate": "on",
            "useESLintClass": false,
            "useFlatConfig": null,
            "experimental": {"useFlatConfig": false},
            "codeActionOnSave": {"enable": false, "mode": "all"},
            "format": false,
            "quiet": false,
            "onIgnoredFiles": "off",
            "options": {},
            "rulesCustomizations": [],
            "run": "onType",
            "problems": {"shortenToSingleLine": false},
            "nodePath": null,
            "workingDirectory": {"mode": "auto"},
            "codeAction": {
                "disableRuleComment": {"enable": true, "location": "separateLine"},
                "showDocumentation": {"enable": true}
            }
        }"#,
        init_from_settings: false,
        toolchain: None,
        rust_analyzer: false,
        install: Some(Install {
            line: "npm install -g vscode-langservers-extracted",
            into_folder: Some(Package {
                manager: "npm",
                packages: &["vscode-langservers-extracted"],
            }),
        }),
    },
];

const RUST_ANALYZER: Server = Server {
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
    more_sections: &[],
    defaults: "",
    init_from_settings: true,
    toolchain: Some("rust"),
    rust_analyzer: true,
    install: Some(Install {
        line: "rustup component add rust-analyzer",
        into_folder: None,
    }),
};
