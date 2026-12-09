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
    checker: None,
    adapter: None,
    test_runners: &[],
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
        checker: Some("flycheck"),
        adapter: Some("lldb-dap"),
        test_runners: &[("cargo", "libtest")],
        build_tool: Some("cargo"),
        manifests: &["Cargo.toml"],
        run_types: &["cargo"],
        ..TEXT
    },
    // The web pack (`docs/web/markup.md`): the JSON server on a JSON file
    // that is opened. `jsonc` is JSON with comments, which the server
    // takes by the id; the configuration files TypeScript reads with
    // comments are in it by name, under the names they usually have (a
    // file is in a language by its whole name or its extension, so one
    // named otherwise is plain JSON and its comments are errors).
    Language {
        id: "json",
        name: "JSON",
        extensions: &["json"],
        grammar: Some("json"),
        servers: &["json"],
        ..TEXT
    },
    Language {
        id: "jsonc",
        name: "JSON",
        extensions: &["jsonc"],
        file_names: &[
            "tsconfig.json",
            "jsconfig.json",
            "tsconfig.base.json",
            "tsconfig.app.json",
            "tsconfig.node.json",
            "tsconfig.build.json",
            "tsconfig.lib.json",
            "tsconfig.spec.json",
        ],
        grammar: Some("json"),
        line_comment: Some("// "),
        block_comment: Some(("/*", "*/")),
        servers: &["json"],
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
        name: "TypeScript React",
        extensions: &["tsx"],
        grammar: Some("tsx"),
        ..WEB
    },
    Language {
        id: "javascript",
        name: "JavaScript",
        extensions: &["js", "mjs", "cjs"],
        grammar: Some("javascript"),
        // The web pack's step 4 (`docs/web/package.md`): `package.json`
        // is the manifest of npm's kind of project, whichever package
        // manager the project uses, and Fleet's `npm` and `node` rows are
        // its run types. They hang on this one row of the four: a
        // `package.json` makes it present, and a row of these types shows
        // its file icon.
        build_tool: Some("npm"),
        manifests: &["package.json"],
        // The tests lane's types join them (`docs/web/tests.md`), and
        // the debug lane's (`docs/web/debug.md`): a run type is one
        // row's.
        run_types: &[
            "npm",
            "node",
            "nodeAttach",
            "browser",
            "vitest",
            "jest",
            "mocha",
        ],
        ..WEB
    },
    Language {
        id: "javascriptreact",
        name: "JavaScript React",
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
    // The databases pack's language (`docs/roadmap.md`): a script's
    // highlighting, folds and outline, for `.sql` files and the database
    // console. One grammar for every dialect; the console's connection,
    // not the file, says which database runs it. `.ddl` is a schema
    // script. No server, toolchain or adapter yet.
    Language {
        id: "sql",
        name: "SQL",
        extensions: &["sql", "ddl"],
        grammar: Some("sql"),
        line_comment: Some("-- "),
        block_comment: Some(("/*", "*/")),
        ..TEXT
    },
    // Tables as text: known by language so a result exported from the
    // database tools, or a file a query reads (DuckDB's `FROM 'x.csv'`), is
    // told from plain text. No grammar: the editor treats them as plain
    // text.
    Language {
        id: "csv",
        name: "CSV",
        extensions: &["csv"],
        ..TEXT
    },
    Language {
        id: "tsv",
        name: "TSV",
        extensions: &["tsv"],
        ..TEXT
    },
    // The web pack's markup (`docs/web/markup.md`): HTML, with the CSS of
    // a `<style>` and the JavaScript of a `<script>` inside it by their
    // own grammars (`weep-syntax`'s layers), and the three style sheet
    // languages one server reads.
    Language {
        id: "html",
        name: "HTML",
        extensions: &["html", "htm", "xhtml"],
        grammar: Some("html"),
        block_comment: Some(("<!--", "-->")),
        servers: &["html"],
        ..TEXT
    },
    Language {
        id: "css",
        name: "CSS",
        extensions: &["css"],
        grammar: Some("css"),
        block_comment: Some(("/*", "*/")),
        servers: &["css"],
        ..TEXT
    },
    Language {
        id: "scss",
        name: "SCSS",
        extensions: &["scss"],
        grammar: Some("scss"),
        line_comment: Some("// "),
        block_comment: Some(("/*", "*/")),
        servers: &["css"],
        ..TEXT
    },
    Language {
        id: "less",
        name: "Less",
        extensions: &["less"],
        grammar: Some("less"),
        line_comment: Some("// "),
        block_comment: Some(("/*", "*/")),
        servers: &["css"],
        ..TEXT
    },
];

/// What the four web languages share: the comment marks, a type server
/// and a linter on every file (M11's proof, the web pack's first step).
/// Their names are Fleet's, read off its status bar (`docs/fleet-probe.md`,
/// "M11"): "TypeScript React" for `.tsx`, "JavaScript React" for `.jsx`.
const WEB: Language = Language {
    line_comment: Some("// "),
    block_comment: Some(("/*", "*/")),
    servers: &["typescript", "eslint"],
    // The web pack's tests lane: Fleet's three test types, each its
    // runner's, and Fleet's `node` type, whose rows are Node's own test
    // runner's when they pass `--test`. On all four rows, so a test file
    // of any of them finds its runners; the types themselves are the
    // JavaScript row's (`run_types` there).
    test_runners: &[
        ("vitest", "vitest"),
        ("jest", "jest"),
        ("mocha", "mocha"),
        ("node", "node-test"),
    ],
    // The web pack's step 4: their tools run under the Node.js runtime
    // (`weep_toolchain::node`).
    toolchain: Some("node"),
    // Web pack, lane `debug`: vscode-js-debug, for Node and the browsers.
    adapter: Some("js-debug"),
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
        needs_marker: false,
        settings: "weep.vtsls",
        section: "vtsls",
        more_sections: &[
            // Left to itself the server fetches `@types` packages through
            // npm for what a file imports (automatic type acquisition).
            // WEEP downloads nothing unasked (rule 4 of admission), so it is
            // off until `weep.typescript.disableAutomaticTypeAcquisition`
            // is set to false; VS Code's key, which covers JavaScript too.
            Section {
                settings: "weep.typescript",
                section: "typescript",
                defaults: r#"{"disableAutomaticTypeAcquisition": true}"#,
            },
            Section {
                settings: "weep.javascript",
                section: "javascript",
                defaults: "",
            },
        ],
        defaults: "",
        init_from_settings: false,
        // The same for typescript-language-server, which reads it here.
        init_options: r#"{"disableAutomaticTypingAcquisition": true}"#,
        toolchain: None,
        rust_analyzer: false,
        install: Some(Install {
            line: "npm install -g @vtsls/language-server typescript",
            into_folder: Some(Package {
                manager: "npm",
                packages: &["@vtsls/language-server", "typescript"],
            }),
        }),
        push_settings: false,
        optional: false,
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
            "eslint.config.mts",
            "eslint.config.cts",
            ".eslintrc.json",
            ".eslintrc.js",
            ".eslintrc.cjs",
            ".eslintrc.yaml",
            ".eslintrc.yml",
            ".eslintrc",
        ],
        roots: Roots::Workspace,
        // Only in a project with an ESLint configuration.
        needs_marker: true,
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
        init_options: "",
        toolchain: None,
        rust_analyzer: false,
        install: Some(Install {
            line: "npm install -g vscode-langservers-extracted",
            into_folder: Some(Package {
                manager: "npm",
                packages: &["vscode-langservers-extracted"],
            }),
        }),
        push_settings: false,
        optional: false,
    },
    HTML_SERVER,
    CSS_SERVER,
    JSON_SERVER,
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
    needs_marker: false,
    // Fleet's own keys.
    settings: "rust-analyzer",
    section: "rust-analyzer",
    more_sections: &[],
    defaults: "",
    init_from_settings: true,
    init_options: "",
    toolchain: Some("rust"),
    rust_analyzer: true,
    install: Some(Install {
        line: "rustup component add rust-analyzer",
        into_folder: None,
    }),
    push_settings: false,
    optional: false,
};

/// The web pack's markup servers (`docs/web/markup.md`): the three VS
/// Code ships for HTML, CSS and JSON, which come in the package ESLint's
/// server does (`vscode-langservers-extracted`), so they share its folder
/// under WEEP's own ([`Server::install_folder`]). What the three share:
/// one a workspace, no marker, optional (a file of theirs is read well
/// without), no toolchain.
const MARKUP_SERVER: Server = Server {
    id: "",
    name: "",
    programs: &[],
    root_markers: &[],
    roots: Roots::Workspace,
    needs_marker: false,
    settings: "",
    section: "",
    more_sections: &[],
    defaults: "",
    init_from_settings: false,
    init_options: "",
    toolchain: None,
    rust_analyzer: false,
    install: Some(Install {
        line: "npm install -g vscode-langservers-extracted",
        into_folder: Some(Package {
            manager: "npm",
            packages: &["vscode-langservers-extracted"],
        }),
    }),
    push_settings: false,
    optional: true,
};

/// The HTML server. It reads a `<style>`'s CSS and a `<script>`'s
/// JavaScript itself (it carries a TypeScript of its own for that), asks
/// for the three sections per file and fails on one answered `null`, so
/// each is an object. `handledSchemas`: it reads `file:` paths itself and
/// asks the client for nothing else. `provideFormatter`: without it the
/// server waits for a client that registers formatting dynamically.
const HTML_SERVER: Server = Server {
    id: "html",
    name: "HTML",
    programs: &[Program {
        name: "vscode-html-language-server",
        args: &["--stdio"],
    }],
    settings: "weep.html",
    section: "html",
    more_sections: &[
        Section {
            settings: "weep.css",
            section: "css",
            defaults: "",
        },
        Section {
            settings: "weep.javascript",
            section: "javascript",
            defaults: "",
        },
    ],
    init_options: r#"{
        "provideFormatter": true,
        "embeddedLanguages": {"css": true, "javascript": true},
        "handledSchemas": ["file"]
    }"#,
    ..MARKUP_SERVER
};

/// The CSS server, for SCSS and Less too: a section per language, asked
/// for per file, an object each.
const CSS_SERVER: Server = Server {
    id: "css",
    name: "CSS",
    programs: &[Program {
        name: "vscode-css-language-server",
        args: &["--stdio"],
    }],
    settings: "weep.css",
    section: "css",
    more_sections: &[
        Section {
            settings: "weep.scss",
            section: "scss",
            defaults: "",
        },
        Section {
            settings: "weep.less",
            section: "less",
            defaults: "",
        },
    ],
    init_options: r#"{"provideFormatter": true, "handledSchemas": ["file"]}"#,
    ..MARKUP_SERVER
};

/// The JSON server. It never asks for its settings: they are pushed. It
/// offers formatting only when `provideFormatter` says so, and left to
/// itself it fetches a schema's `http:` and `https:` address: with
/// `handledSchemaProtocols` it reads `file:` alone and asks the client for
/// the rest (`vscode/content`), which WEEP answers from its cache,
/// downloads when `weep.json.schemaDownload.enable` is on, or refuses
/// (rule 4 of admission; `weep_lsp::schemas`). The schemas named here are
/// the associations VS Code's extensions make by file name; a file's own
/// `$schema` is read as well. `weep.json.schemas` replaces the list.
const JSON_SERVER: Server = Server {
    id: "json",
    name: "JSON",
    programs: &[Program {
        name: "vscode-json-language-server",
        args: &["--stdio"],
    }],
    settings: "weep.json",
    section: "json",
    defaults: r#"{
        "validate": {"enable": true},
        "format": {"enable": true},
        "schemaDownload": {"enable": false},
        "schemas": [
            {"fileMatch": ["package.json"], "url": "https://json.schemastore.org/package.json"},
            {"fileMatch": ["tsconfig.json", "tsconfig.*.json"], "url": "https://json.schemastore.org/tsconfig.json"},
            {"fileMatch": ["jsconfig.json", "jsconfig.*.json"], "url": "https://json.schemastore.org/jsconfig.json"}
        ]
    }"#,
    init_options: r#"{"provideFormatter": true, "handledSchemaProtocols": ["file"]}"#,
    push_settings: true,
    ..MARKUP_SERVER
};
