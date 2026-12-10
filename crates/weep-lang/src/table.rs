//! The rows. Rust first: the pack every common tool is tried on first.

use super::{
    AtRule, Install, Language, Marker, Package, Program, Reworded, Roots, Section, Server, Text,
    Then, ToldOf, TsPlugin, Tsdk,
};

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

const C_FAMILY: Language = Language {
    line_comment: Some("// "),
    block_comment: Some(("/*", "*/")),
    servers: &["clangd"],
    adapter: Some("lldb-dap"),
    ..TEXT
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
    Language {
        id: "c",
        name: "C",
        extensions: &["c", "h"],
        grammar: Some("c"),
        ..C_FAMILY
    },
    // No `C` or `H`: extensions are matched without regard to case, so a
    // `MAIN.C` or `FOO.H` (a Windows or FAT volume's spelling) is C, as
    // `main.c` is.
    Language {
        id: "cpp",
        name: "C++",
        extensions: &[
            "cc", "cp", "cpp", "cxx", "c++", "hh", "hpp", "hxx", "h++", "inl", "ipp", "tcc", "tpp",
            "cppm", "ccm", "cxxm", "c++m", "ixx",
        ],
        grammar: Some("cpp"),
        ..C_FAMILY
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
        servers: &["html", "tailwind"],
        ..TEXT
    },
    Language {
        id: "css",
        name: "CSS",
        extensions: &["css"],
        grammar: Some("css"),
        block_comment: Some(("/*", "*/")),
        servers: &["css", "tailwind"],
        ..TEXT
    },
    Language {
        id: "scss",
        name: "SCSS",
        extensions: &["scss"],
        grammar: Some("scss"),
        line_comment: Some("// "),
        block_comment: Some(("/*", "*/")),
        servers: &["css", "tailwind"],
        ..TEXT
    },
    Language {
        id: "less",
        name: "Less",
        extensions: &["less"],
        grammar: Some("less"),
        line_comment: Some("// "),
        block_comment: Some(("/*", "*/")),
        servers: &["css", "tailwind"],
        ..TEXT
    },
    // The web pack's step 7 (`docs/web/frameworks.md`): a single-file
    // component is a host grammar holding HTML, script and style layers,
    // with its framework's server, the TypeScript server (Vue's relays
    // through it), ESLint and Tailwind where the project has them. Their
    // tools run under Node.js and debug through js-debug, as a script's.
    // The rows are each lane's: Vue's, Svelte's, Astro's.
    Language {
        id: "vue",
        name: "Vue",
        extensions: &["vue"],
        grammar: Some("vue"),
        servers: &["typescript", "vue", "eslint", "tailwind"],
        ..COMPONENT
    },
    Language {
        id: "svelte",
        name: "Svelte",
        extensions: &["svelte"],
        grammar: Some("svelte"),
        servers: &["svelte", "eslint", "tailwind"],
        ..COMPONENT
    },
    Language {
        id: "astro",
        name: "Astro",
        extensions: &["astro"],
        grammar: Some("astro"),
        servers: &["astro", "eslint", "tailwind"],
        ..COMPONENT
    },
];

/// What the three components share (the web pack's step 7): HTML's
/// comment marks (a layer's own where the caret is in one), Node.js and
/// js-debug.
const COMPONENT: Language = Language {
    block_comment: Some(("<!--", "-->")),
    toolchain: Some("node"),
    adapter: Some("js-debug"),
    ..TEXT
};

/// What the four web languages share: the comment marks, a type server
/// and a linter on every file (M11's proof, the web pack's first step).
/// Their names are Fleet's, read off its status bar (`docs/fleet-probe.md`,
/// "M11"): "TypeScript React" for `.tsx`, "JavaScript React" for `.jsx`.
const WEB: Language = Language {
    line_comment: Some("// "),
    block_comment: Some(("/*", "*/")),
    // The web pack's step 7: Tailwind's server where the project uses
    // Tailwind (its row's marker).
    servers: &["typescript", "eslint", "tailwind"],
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
    Server {
        id: "clangd",
        name: "clangd",
        programs: &[Program::new("clangd", &[])],
        root_markers: &[
            "compile_commands.json",
            "compile_flags.txt",
            ".clangd",
            "CMakeLists.txt",
        ],
        roots: Roots::Marker,
        section: "clangd",
        optional: true,
        arguments_key: Some("lsp.clangd.arguments"),
        ..Server::BLANK
    },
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
                // The web pack's step 7: the frameworks' plugins.
                plugins_at: Some("/tsserver/globalPlugins"),
            },
            Program::new("typescript-language-server", &["--stdio"]),
        ],
        root_markers: &["tsconfig.json", "jsconfig.json", "package.json"],
        // One for the workspace: it finds each file's `tsconfig.json`.
        roots: Roots::Workspace,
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
        // The same for typescript-language-server, which reads it here.
        init_options: r#"{"disableAutomaticTypingAcquisition": true}"#,
        // The web pack's step 7: `typescript@6`, the last TypeScript with
        // a `tsserver` (7 has none), which the frameworks' plugins load in.
        install: Some(Install {
            line: "npm install -g @vtsls/language-server typescript@6",
            into_folder: Some(Package {
                manager: "npm",
                packages: &["@vtsls/language-server", "typescript@6"],
            }),
        }),
        // vtsls takes a change's settings as all of its own: sent whole,
        // or the frameworks' plugins are dropped (`docs/web/frameworks.md`).
        settings_in_change: true,
        ..Server::BLANK
    },
    // ESLint's server (the VS Code extension's, as `vscode-langservers-extracted`
    // ships it). It lints with the project's own `eslint` package and says
    // nothing where there is none.
    Server {
        id: "eslint",
        name: "ESLint",
        programs: &[Program::new("vscode-eslint-language-server", &["--stdio"])],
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
        marker: Marker::RootMarker,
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
        install: Some(Install {
            line: "npm install -g vscode-langservers-extracted",
            into_folder: Some(Package {
                manager: "npm",
                packages: &["vscode-langservers-extracted"],
            }),
        }),
        ..Server::BLANK
    },
    HTML_SERVER,
    CSS_SERVER,
    JSON_SERVER,
    // The web pack's step 7 (`docs/web/frameworks.md`): a server for each
    // framework, each lane's own row; the shared fields are the base
    // lane's.
    VUE_SERVER,
    SVELTE_SERVER,
    ASTRO_SERVER,
    TAILWIND_SERVER,
];

const RUST_ANALYZER: Server = Server {
    id: "rust-analyzer",
    name: "rust-analyzer",
    programs: &[Program::new("rust-analyzer", &[])],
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
    ..Server::BLANK
};

/// The web pack's markup servers (`docs/web/markup.md`): the three VS
/// Code ships for HTML, CSS and JSON, which come in the package ESLint's
/// server does (`vscode-langservers-extracted`), so they share its folder
/// under WEEP's own ([`Server::install_folder`]). What the three share:
/// one a workspace, no marker, optional (a file of theirs is read well
/// without), no toolchain.
const MARKUP_SERVER: Server = Server {
    install: Some(Install {
        line: "npm install -g vscode-langservers-extracted",
        into_folder: Some(Package {
            manager: "npm",
            packages: &["vscode-langservers-extracted"],
        }),
    }),
    optional: true,
    ..Server::BLANK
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
    programs: &[Program::new("vscode-html-language-server", &["--stdio"])],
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
    programs: &[Program::new("vscode-css-language-server", &["--stdio"])],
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
    programs: &[Program::new("vscode-json-language-server", &["--stdio"])],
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

/// The web pack's step 7, decision 3: Volar's servers (Vue's, Astro's)
/// read a file a component names by an `http:` or `https:` address
/// themselves, through the `http` settings section's proxy. It is a proxy
/// no one listens on unless the user's own settings turn schema downloads
/// on (`weep.json.schemaDownload.enable`, `weep_lsp::servers::trusted`):
/// nothing goes to the network unasked (rule 4 of admission).
pub const HTTP_SECTION: Section = Section {
    settings: "weep.http",
    section: "http",
    defaults: r#"{"proxy": "http://127.0.0.1:9", "proxyStrictSSL": true}"#,
};

/// Vue's server (`@vue/language-server`, Volar). It reads the template and
/// the styles itself and asks the TypeScript server for the script through
/// WEEP (`tsserver/request`), which loads `@vue/typescript-plugin` for it.
/// The Vue lane's row (`docs/web/vue.md`).
const VUE_SERVER: Server = Server {
    id: "vue",
    name: "Vue",
    programs: &[Program::new("vue-language-server", &["--stdio"])],
    root_markers: &["package.json"],
    settings: "weep.vue",
    section: "vue",
    more_sections: &[
        Section {
            settings: "weep.html",
            section: "html",
            defaults: "{}",
        },
        Section {
            settings: "weep.css",
            section: "css",
            defaults: "{}",
        },
        Section {
            settings: "weep.typescript",
            section: "typescript",
            defaults: r#"{"disableAutomaticTypeAcquisition": true}"#,
        },
        Section {
            settings: "weep.javascript",
            section: "javascript",
            defaults: "{}",
        },
        Section {
            settings: "weep.emmet",
            section: "emmet",
            defaults: "{}",
        },
        HTTP_SECTION,
    ],
    defaults: "{}",
    install: Some(Install {
        line: "npm install -g @vue/language-server typescript@6",
        into_folder: Some(Package {
            manager: "npm",
            packages: &["@vue/language-server", "typescript@6"],
        }),
    }),
    ts_plugin: Some(TsPlugin {
        name: "@vue/typescript-plugin",
        languages: &["vue"],
        config_namespace: Some("typescript"),
    }),
    type_server_relay: true,
    tsdk: Tsdk::Arg("--tsdk="),
    ..Server::BLANK
};

/// Svelte's server (`svelte-language-server`), with a TypeScript of its
/// own inside, no relay. `typescript-svelte-plugin` in the TypeScript
/// server teaches `.ts` files the `.svelte` ones they import; the server
/// is told of `.ts` and `.js` files saved and edited. The Svelte lane's
/// row (`docs/web/svelte.md`).
///
/// It never asks for its settings: they are pushed, each section under its
/// name, and sent at the start as `initializationOptions.configuration`.
/// `isTrusted` (decision 5): it runs the project's `svelte.config.js`,
/// preprocessors and Prettier, as ESLint runs the project's configuration,
/// and it runs only with Smart Mode on. It watches the workspace's script
/// and component files itself (WEEP registers no file watchers).
const SVELTE_SERVER: Server = Server {
    id: "svelte",
    name: "Svelte",
    programs: &[Program::new("svelteserver", &["--stdio"])],
    root_markers: &["package.json"],
    settings: "weep.svelte",
    section: "svelte",
    more_sections: &[
        Section {
            settings: "weep.typescript",
            section: "typescript",
            defaults: r#"{"disableAutomaticTypeAcquisition": true}"#,
        },
        Section {
            settings: "weep.javascript",
            section: "javascript",
            defaults: "{}",
        },
        Section {
            settings: "weep.css",
            section: "css",
            defaults: "{}",
        },
        Section {
            settings: "weep.scss",
            section: "scss",
            defaults: "{}",
        },
        Section {
            settings: "weep.less",
            section: "less",
            defaults: "{}",
        },
        Section {
            settings: "weep.html",
            section: "html",
            defaults: "{}",
        },
        Section {
            settings: "weep.emmet",
            section: "emmet",
            defaults: "{}",
        },
        Section {
            settings: "weep.prettier",
            section: "prettier",
            defaults: "{}",
        },
    ],
    defaults: "{}",
    init_options: r#"{"isTrusted": true}"#,
    init_settings_at: Some("configuration"),
    push_settings: true,
    install: Some(Install {
        line: "npm install -g svelte-language-server typescript-svelte-plugin typescript@6",
        into_folder: Some(Package {
            manager: "npm",
            packages: &[
                "svelte-language-server",
                "typescript-svelte-plugin",
                "typescript@6",
            ],
        }),
    }),
    ts_plugin: Some(TsPlugin {
        name: "typescript-svelte-plugin",
        languages: &[],
        config_namespace: None,
    }),
    told_of: Some(ToldOf {
        languages: &[
            "typescript",
            "typescriptreact",
            "javascript",
            "javascriptreact",
        ],
        method: "$/onDidChangeTsOrJsFile",
    }),
    ..Server::BLANK
};

/// Astro's server (`@astrojs/language-server`, Volar). It cannot start
/// without a TypeScript (`typescript.tsdk` in `initializationOptions`);
/// `@astrojs/ts-plugin` in the TypeScript server teaches `.ts` files the
/// `.astro` ones. The Astro lane's row (`docs/web/astro.md`).
const ASTRO_SERVER: Server = Server {
    id: "astro",
    name: "Astro",
    programs: &[Program::new("astro-ls", &["--stdio"])],
    root_markers: &["package.json"],
    settings: "weep.astro",
    section: "astro",
    more_sections: &[HTTP_SECTION],
    defaults: "{}",
    init_options: r#"{"typescript": {}, "contentIntellisense": false}"#,
    install: Some(Install {
        line: "npm install -g @astrojs/language-server @astrojs/ts-plugin typescript@6",
        into_folder: Some(Package {
            manager: "npm",
            packages: &[
                "@astrojs/language-server",
                "@astrojs/ts-plugin",
                "typescript@6",
            ],
        }),
    }),
    ts_plugin: Some(TsPlugin {
        name: "@astrojs/ts-plugin",
        languages: &[],
        config_namespace: None,
    }),
    tsdk: Tsdk::InitOption("typescript.tsdk"),
    messages: ASTRO_MESSAGES,
    ..Server::BLANK
};

/// Astro's server's two warnings (`docs/web/astro.md`), each said once a
/// session in WEEP's words: its own come at every start of the server
/// (one per root) and ask to restart it, which WEEP does by itself once
/// the project changes. A missing Astro (`package.json` names it, it is
/// not installed) leaves the components without Astro's types; a missing
/// Prettier or `prettier-plugin-astro` comes only when the server is asked
/// to format (Reformat Code with no Prettier in the project).
const ASTRO_MESSAGES: &[Reworded] = &[
    Reworded {
        starts: "Couldn't find Astro in workspace",
        says: Some(
            "Astro is in package.json but not installed: its types are missing until the \
             project's packages are installed (npm install)",
        ),
    },
    Reworded {
        starts: "Couldn't load `prettier` or `prettier-plugin-astro`",
        says: Some(
            "Astro's formatter needs Prettier and its Astro plugin in the project: \
             npm install --save-dev prettier prettier-plugin-astro",
        ),
    },
];

/// Tailwind CSS's server (`@tailwindcss/language-server`): class
/// completion, hover, colours and problems in every file that may hold
/// classes, started only where the project uses Tailwind (the owner's
/// decision 2): a `package.json` listing it, a configuration file, or a
/// style sheet that imports or configures it. The Tailwind lane's row
/// (`docs/web/tailwind.md`); Fleet's key for the program is
/// `tailwindcss.languageServerPath`.
const TAILWIND_SERVER: Server = Server {
    id: "tailwind",
    name: "Tailwind CSS",
    programs: &[Program::new("tailwindcss-language-server", &["--stdio"])],
    root_markers: &["package.json"],
    marker: Marker::Any(&[
        Marker::Dependency {
            manifest: "package.json",
            names: &["tailwindcss", "@tailwindcss/*"],
        },
        Marker::Files(&[
            "tailwind.js",
            "tailwind.cjs",
            "tailwind.ts",
            "tailwind.mjs",
            "tailwind.mts",
            "tailwind.cts",
            "tailwind.config.*.js",
            "tailwind.config.*.cjs",
            "tailwind.config.*.ts",
            "tailwind.config.*.mjs",
            "tailwind.config.*.mts",
            "tailwind.config.*.cts",
            "tailwind.*.config.js",
            "tailwind.*.config.cjs",
            "tailwind.*.config.ts",
            "tailwind.*.config.mjs",
            "tailwind.*.config.mts",
            "tailwind.*.config.cts",
            "tailwind.config.js",
            "tailwind.config.cjs",
            "tailwind.config.ts",
            "tailwind.config.mjs",
            "tailwind.config.mts",
            "tailwind.config.cts",
        ]),
        Marker::Text(Text {
            files: &["*.css", "*.scss", "*.sass", "*.less", "*.pcss"],
            // Each in the form Tailwind writes it: `@theme: dark;` is a
            // Less or SCSS variable, `@plugin "x";` in a `.less` file
            // Less's own plugin.
            at_rules: &[
                // Version 4's.
                AtRule {
                    name: "theme",
                    then: Then::Block,
                    not_in: &[],
                },
                AtRule {
                    name: "plugin",
                    then: Then::Quoted,
                    not_in: &["*.less"],
                },
                AtRule {
                    name: "utility",
                    then: Then::Block,
                    not_in: &[],
                },
                AtRule {
                    name: "custom-variant",
                    then: Then::BlockOrParens,
                    not_in: &[],
                },
                AtRule {
                    name: "variant",
                    then: Then::Block,
                    not_in: &[],
                },
                AtRule {
                    name: "reference",
                    then: Then::Quoted,
                    not_in: &[],
                },
                // Version 3's.
                AtRule {
                    name: "tailwind",
                    then: Then::Word,
                    not_in: &[],
                },
                AtRule {
                    name: "config",
                    then: Then::Quoted,
                    not_in: &[],
                },
                AtRule {
                    name: "apply",
                    then: Then::Names,
                    not_in: &[],
                },
            ],
            imports: &["tailwindcss"],
        }),
    ]),
    settings: "weep.tailwindCSS",
    section: "tailwindCSS",
    // The `editor` section is Fleet's own keys (`editor.tabSize`, the
    // indent of the CSS a hover shows), with Fleet's default.
    more_sections: &[Section {
        settings: "editor",
        section: "editor",
        defaults: r#"{"tabSize": 4}"#,
    }],
    defaults: "{}",
    install: Some(Install {
        line: "npm install -g @tailwindcss/language-server",
        into_folder: Some(Package {
            manager: "npm",
            packages: &["@tailwindcss/language-server"],
        }),
    }),
    // It only joins other languages' files, which are read well without
    // it: a missing one is said once, as information (`docs/web/tailwind.md`).
    optional: true,
    watched_files: true,
    program_key: Some("tailwindcss.languageServerPath"),
    // Its project is built after the first file opened (that file's
    // colours came back empty); `clearColors` follows a settings change,
    // `projectReloaded` a rebuild.
    colours_again: &[
        "@/tailwindCSS/projectInitialized",
        "@/tailwindCSS/projectReloaded",
        "@/tailwindCSS/clearColors",
    ],
    ..Server::BLANK
};
