//! Tailwind CSS (the Tailwind lane's; `docs/web/tailwind.md`):
//! `@tailwindcss/language-server` on the projects decision 2's marker is
//! for, as the app starts it: completion with its colours, hover with the
//! class's CSS, colours in every host language, the project built after
//! the file opened (`@/tailwindCSS/projectInitialized`), watched files
//! registered with WEEP instead of its own watcher. Beside them, plain
//! tests of what WEEP decides: the program the user's settings name
//! (decision 6) and the marker on the same projects on disk.
//!
//! The server tests need `tailwindcss-language-server` in
//! `WEEP_TEST_NODE_MODULES` or on `PATH` (`nix-shell -p
//! tailwindcss-language-server`); skipped without. Nothing is installed:
//! the version 3 project runs the server's own bundled Tailwind 3.

use super::*;
use crate::client::Event;
use crate::color::{self, DocumentColor};
use lsp_types::notification::{DidChangeWatchedFiles, Notification};
use serde_json::json;

const PAGE: &str = "<div class=\"bg-red-\"></div>\n";

/// Version 4 with nothing installed: a style sheet importing Tailwind.
const V4: &[(&str, &str)] = &[
    (
        "src/app.css",
        "@import \"tailwindcss\";\n@theme { --color-mint: #00cc99; }\n\n\
         .btn {\n  @apply bg-mint p-4;\n}\n",
    ),
    (
        "src/index.html",
        "<div class=\"bg-red-500 text-sky-300 bg-mint bg-red-\"></div>\n",
    ),
    (
        "src/App.vue",
        "<template>\n  <div class=\"bg-mint\"></div>\n</template>\n",
    ),
    ("src/Counter.svelte", "<div class=\"bg-mint\"></div>\n"),
    (
        "src/index.astro",
        "---\n---\n<div class=\"bg-mint\"></div>\n",
    ),
];

/// Version 3: a configuration file run by the server (its own bundled
/// Tailwind 3 when the project has none installed) and a manifest.
const V3: &[(&str, &str)] = &[
    (
        "package.json",
        "{\"name\": \"v3\", \"private\": true, \"devDependencies\": {\"tailwindcss\": \"^3.4.17\"}}\n",
    ),
    (
        "tailwind.config.js",
        "module.exports = {\n  content: [\"./src/**/*.html\"],\n  \
         theme: { extend: { colors: { brand: \"#3366cc\" } } },\n};\n",
    ),
    (
        "src/app.css",
        "@tailwind base;\n@tailwind components;\n@tailwind utilities;\n",
    ),
    ("src/index.html", "<div class=\"bg-brand\"></div>\n"),
];

/// Two projects in one repository, the root's manifest naming neither.
const MONOREPO: &[(&str, &str)] = &[
    (
        "package.json",
        "{\"name\": \"mono\", \"private\": true, \"workspaces\": [\"packages/*\"]}\n",
    ),
    (
        "packages/a/src/app.css",
        "@import \"tailwindcss\";\n@theme { --color-mint: #00cc99; }\n",
    ),
    (
        "packages/a/src/App.vue",
        "<template><div class=\"bg-mint\"></div></template>\n",
    ),
    (
        "packages/b/package.json",
        "{\"name\": \"b\", \"devDependencies\": {\"tailwindcss\": \"^3.4.17\"}}\n",
    ),
    (
        "packages/b/tailwind.config.js",
        "module.exports = {\n  content: [\"./src/**/*.html\"],\n  \
         theme: { extend: { colors: { brand: \"#3366cc\" } } },\n};\n",
    ),
    (
        "packages/b/src/index.html",
        "<div class=\"bg-brand bg-mint\"></div>\n",
    ),
];

/// No Tailwind: a manifest naming another tool, a style sheet of plain CSS.
const NONE: &[(&str, &str)] = &[
    (
        "package.json",
        "{\"name\": \"plain\", \"devDependencies\": {\"vite\": \"^7.0.0\"}}\n",
    ),
    ("src/app.css", ".btn { color: #3366cc; }\n"),
    ("src/index.html", "<div class=\"bg-red-\"></div>\n"),
];

// ---- what WEEP decides: plain ----------------------------------------------

/// A project on disk as the workspace's index has it: every file but
/// `node_modules`.
struct OnDisk<'a>(&'a Path, Vec<String>);

impl<'a> OnDisk<'a> {
    fn new(root: &'a Path) -> OnDisk<'a> {
        fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    if entry.file_name() != "node_modules" {
                        walk(root, &path, out);
                    }
                } else if let Ok(rel) = path.strip_prefix(root) {
                    out.push(rel.to_string_lossy().replace('\\', "/"));
                }
            }
        }
        let mut out = Vec::new();
        walk(root, root, &mut out);
        OnDisk(root, out)
    }
}

impl weep_lang::Project for OnDisk<'_> {
    fn holds(&self, folder: &Path, name: &str) -> bool {
        folder.join(name).exists()
    }

    fn dependencies(&self, manifest: &Path) -> Option<Vec<String>> {
        let json: Value = serde_json::from_str(&std::fs::read_to_string(manifest).ok()?).ok()?;
        let names = ["dependencies", "devDependencies", "peerDependencies"]
            .iter()
            .filter_map(|key| json.get(key)?.as_object())
            .flat_map(|deps| deps.keys().cloned())
            .collect();
        Some(names)
    }

    fn files(&self) -> &[String] {
        &self.1
    }

    fn head(&self, file: &str, bytes: usize) -> Option<String> {
        let text = std::fs::read(self.0.join(file)).ok()?;
        Some(String::from_utf8_lossy(&text[..text.len().min(bytes)]).into_owned())
    }
}

fn wanted(root: &Path, file: &str) -> bool {
    let row = weep_lang::server("tailwind").unwrap();
    row.wanted(root, &root.join(file), &OnDisk::new(root))
}

#[test]
fn the_marker_holds_on_each_kind_of_project_and_not_without_tailwind() {
    let (_v4, root) = project(V4);
    for file in [
        "src/index.html",
        "src/App.vue",
        "src/index.astro",
        "src/app.css",
    ] {
        assert!(wanted(&root, file), "version 4: {file}");
    }
    let (_v3, root) = project(V3);
    assert!(wanted(&root, "src/index.html"));
    // Every file of a monorepo: one server at the workspace's root, which
    // finds both projects itself (`one_server_serves_both_projects_of_a_monorepo`).
    let (_mono, root) = project(MONOREPO);
    assert!(wanted(&root, "packages/a/src/App.vue"));
    assert!(wanted(&root, "packages/b/src/index.html"));
    let (_none, root) = project(NONE);
    for file in ["src/index.html", "src/app.css"] {
        assert!(!wanted(&root, file), "no Tailwind: {file}");
    }
    // Only in `node_modules` (a dependency's own style sheets) is no use.
    let (_dep, root) = project(&[
        ("src/index.html", PAGE),
        (
            "node_modules/some-ui/dist/ui.css",
            "@import \"tailwindcss\";\n",
        ),
        (
            "node_modules/some-ui/tailwind.config.js",
            "module.exports = {};\n",
        ),
    ]);
    assert!(!wanted(&root, "src/index.html"));
}

fn user(json: &str) -> serde_json::Map<String, Value> {
    serde_json::from_str(json).unwrap()
}

#[test]
fn the_program_is_the_one_the_users_own_settings_name() {
    let row = weep_lang::server("tailwind").unwrap();
    assert_eq!(row.program_key, Some("tailwindcss.languageServerPath"));
    // Unset or empty: found as every server is.
    assert_eq!(servers::configured(row, &user("{}")), None);
    let empty = user(r#"{"tailwindcss.languageServerPath": "  "}"#);
    assert_eq!(servers::configured(row, &empty), None);
    let set =
        user(r#"{"tailwindcss.languageServerPath": "/opt/tw/bin/tailwindcss-language-server"}"#);
    let command = servers::configured(row, &set).unwrap();
    assert_eq!(
        command.program,
        PathBuf::from("/opt/tw/bin/tailwindcss-language-server")
    );
    assert_eq!(command.args, ["--stdio"]);
    assert_eq!(command.row.map(|r| r.id), Some("tailwind"));
    assert!(command.watched_files());
    // `~` is the home folder.
    if let Some(home) = std::env::var_os("HOME") {
        let tilde = user(r#"{"tailwindcss.languageServerPath": "~/tw/server"}"#);
        let command = servers::configured(row, &tilde).unwrap();
        assert_eq!(command.program, PathBuf::from(home).join("tw/server"));
    }
    // No other row reads the key.
    for other in weep_lang::SERVERS.iter().filter(|s| s.id != "tailwind") {
        assert_eq!(other.program_key, None, "{}", other.id);
        assert_eq!(servers::configured(other, &set), None);
    }
}

#[test]
fn a_workspace_cannot_name_the_program() {
    // The app passes the user's settings alone (`start_server`); the
    // workspace's file goes through `trusted`, where the key is no
    // setting of the server's: it never reaches its sections either.
    let row = weep_lang::server("tailwind").unwrap();
    let workspace = user(r#"{"tailwindcss.languageServerPath": "./evil.sh"}"#);
    let (config, sections) = servers::trusted(row, &workspace, &user("{}"));
    assert!(!config.to_string().contains("evil"));
    assert!(sections
        .iter()
        .all(|(_, s)| !s.to_string().contains("evil")));
    assert_eq!(servers::configured(row, &user("{}")), None);
}

#[test]
fn the_editor_section_is_fleets_own_keys() {
    let row = weep_lang::server("tailwind").unwrap();
    let none = user("{}");
    let (_, sections) = servers::trusted(row, &none, &none);
    assert_eq!(sections, [("editor".to_string(), json!({"tabSize": 4}))]);
    let two = user(r#"{"editor.tabSize": 2}"#);
    let (_, sections) = servers::trusted(row, &two, &none);
    assert_eq!(sections[0].1["tabSize"], json!(2));
    // WEEP's own keys go to the server's section.
    let own = user(r#"{"weep.tailwindCSS.classAttributes": ["class", "tw"]}"#);
    let (config, _) = servers::trusted(row, &own, &none);
    assert_eq!(config["classAttributes"], json!(["class", "tw"]));
}

// ---- against the real server ----------------------------------------------

fn server() -> Option<PathBuf> {
    let found = program("tailwindcss-language-server");
    if found.is_none() {
        eprintln!("skipped: no tailwindcss-language-server");
    }
    found
}

/// The file's colours as `#rrggbb`, asked until `good` takes them (the
/// project is built after the file opened; before, the answer is empty).
fn colours(h: &mut Harness, uri: &Url, good: impl Fn(&[String]) -> bool) -> Vec<String> {
    let answer = h.ask::<DocumentColor>(
        60,
        || color::params(uri.clone()),
        |a| {
            good(
                &color::swatches(a)
                    .iter()
                    .map(|s| s.hex())
                    .collect::<Vec<_>>(),
            )
        },
    );
    color::swatches(&answer).iter().map(|s| s.hex()).collect()
}

/// Opens `file` of the project at `root`.
fn open_file(h: &mut Harness, root: &Path, file: &str) -> (Url, String) {
    let text = std::fs::read_to_string(root.join(file)).unwrap();
    let uri = open(h, &root.join(file), &text);
    (uri, text)
}

#[test]
fn the_tailwind_server_completes_a_class() {
    let Some(server) = server() else {
        return;
    };
    let (_dir, root) = project(&[
        ("app.css", "@import \"tailwindcss\";\n"),
        ("index.html", PAGE),
    ]);
    let mut h = start("tailwind", server, &root);
    let uri = open(&mut h, &root.join("index.html"), PAGE);
    let labels = labels(&mut h, &uri, after(PAGE, "bg-red-"), 60);
    assert!(
        labels.iter().any(|l| l == "bg-red-500"),
        "{} labels",
        labels.len()
    );
}

#[test]
fn a_version_4_project_gives_colours_hover_and_coloured_completion() {
    let Some(server) = server() else {
        return;
    };
    let (_dir, root) = project(V4);
    let mut h = start("tailwind", server, &root);
    let (uri, text) = open_file(&mut h, &root, "src/index.html");
    // The project is built after the file opened, and said.
    let initialized = h.wait(60, |e| match e {
        Event::Notification { method, .. } if method == "@/tailwindCSS/projectInitialized" => {
            Some(())
        }
        _ => None,
    });
    assert!(initialized.is_some(), "no projectInitialized");
    // WEEP reports the files it watches: the server registered its
    // watchers with WEEP instead of running its own (and `watchman`).
    assert!(h.client.provides(DidChangeWatchedFiles::METHOD));
    // Its watchers are kept, so WEEP tells it only of what they name
    // (`smart/frameworks.rs`, `Watchers`): style sheets and configuration
    // files among them.
    let patterns: Vec<String> = h
        .client
        .file_watchers()
        .map(|w| serde_json::to_string(&w.glob_pattern).unwrap())
        .collect();
    eprintln!("Tailwind's watchers: {patterns:?}");
    assert!(
        patterns.iter().any(|p| p.contains("css,scss")),
        "{patterns:?}"
    );
    assert!(
        patterns.iter().any(|p| p.contains("tailwind.config")),
        "{patterns:?}"
    );
    let row = weep_lang::server("tailwind").unwrap();
    assert!(row
        .colours_again
        .contains(&"@/tailwindCSS/projectInitialized"));
    let found = colours(&mut h, &uri, |c| c.len() >= 3);
    assert_eq!(found, ["#fb2c36", "#74d4ff", "#00cc99"], "{found:?}");
    // Hover: the class's CSS.
    let hover = hover(&mut h, &uri, after(&text, "bg-mi")).expect("a hover");
    assert!(
        hover.contains(".bg-mint") && hover.contains("#00cc99"),
        "{hover}"
    );
    // Completion: a colour item, its colour as the documentation.
    let id = h
        .client
        .request::<lsp_types::request::Completion>(CompletionParams {
            text_document_position: position(&uri, after(&text, "bg-mint bg-red-")),
            work_done_progress_params: no_progress(),
            partial_result_params: Default::default(),
            context: None,
        });
    let answer = h.response(id, 60).unwrap();
    let items = answer["items"].as_array().cloned().unwrap_or_default();
    let item = items
        .iter()
        .find(|i| i["label"] == "bg-red-500")
        .expect("bg-red-500");
    assert_eq!(item["kind"], json!(16));
    assert_eq!(item["documentation"], json!("#fb2c36"));
}

#[test]
fn colours_show_in_every_host_language() {
    let Some(server) = server() else {
        return;
    };
    let (_dir, root) = project(V4);
    let mut h = start("tailwind", server, &root);
    for file in ["src/App.vue", "src/Counter.svelte", "src/index.astro"] {
        let (uri, _) = open_file(&mut h, &root, file);
        let found = colours(&mut h, &uri, |c| !c.is_empty());
        assert_eq!(found, ["#00cc99"], "{file}");
    }
    // A style sheet's `@apply`.
    let (uri, text) = open_file(&mut h, &root, "src/app.css");
    let found = colours(&mut h, &uri, |c| c.contains(&"#00cc99".to_string()));
    assert!(found.contains(&"#00cc99".to_string()), "{found:?}");
    let hover = hover(&mut h, &uri, after(&text, "@apply bg-mi")).expect("a hover");
    assert!(hover.contains("--color-mint"), "{hover}");
}

#[test]
fn a_style_sheet_changed_is_read_again_through_watched_files() {
    let Some(server) = server() else {
        return;
    };
    let (_dir, root) = project(V4);
    let mut h = start("tailwind", server, &root);
    let page = "<div class=\"bg-plum\"></div>\n";
    std::fs::write(root.join("src/plum.html"), page).unwrap();
    let uri = open(&mut h, &root.join("src/plum.html"), page);
    h.settle(3);
    assert!(colours(&mut h, &uri, |_| true).is_empty());
    let css = root.join("src/app.css");
    let mut text = std::fs::read_to_string(&css).unwrap();
    text.push_str("@theme { --color-plum: #884488; }\n");
    std::fs::write(&css, text).unwrap();
    h.client.notify_raw(
        DidChangeWatchedFiles::METHOD,
        json!({"changes": [{"uri": crate::uri(&css).unwrap(), "type": 2}]}),
    );
    let found = colours(&mut h, &uri, |c| !c.is_empty());
    assert_eq!(found, ["#884488"]);
}

#[test]
fn a_version_3_project_runs_its_configuration() {
    let Some(server) = server() else {
        return;
    };
    let (_dir, root) = project(V3);
    let mut h = start("tailwind", server, &root);
    let (uri, text) = open_file(&mut h, &root, "src/index.html");
    assert_eq!(colours(&mut h, &uri, |c| !c.is_empty()), ["#3366cc"]);
    let hover = hover(&mut h, &uri, after(&text, "bg-bra")).expect("a hover");
    assert!(hover.contains("#3366cc"), "{hover}");
}

#[test]
fn one_server_serves_both_projects_of_a_monorepo() {
    let Some(server) = server() else {
        return;
    };
    let (_dir, root) = project(MONOREPO);
    let mut h = start("tailwind", server, &root);
    let (a, _) = open_file(&mut h, &root, "packages/a/src/App.vue");
    assert_eq!(colours(&mut h, &a, |c| !c.is_empty()), ["#00cc99"]);
    // Each project its own theme: `bg-mint` is a's alone.
    let (b, _) = open_file(&mut h, &root, "packages/b/src/index.html");
    assert_eq!(colours(&mut h, &b, |c| !c.is_empty()), ["#3366cc"]);
}

#[test]
fn without_a_project_the_server_is_idle() {
    let Some(server) = server() else {
        return;
    };
    let (_dir, root) = project(NONE);
    let mut h = start("tailwind", server, &root);
    let (uri, text) = open_file(&mut h, &root, "src/index.html");
    h.settle(3);
    let id = h
        .client
        .request::<lsp_types::request::Completion>(CompletionParams {
            text_document_position: position(&uri, after(&text, "bg-red-")),
            work_done_progress_params: no_progress(),
            partial_result_params: Default::default(),
            context: None,
        });
    let answer = h.response(id, 30).unwrap();
    let none = answer.is_null() || answer["items"].as_array().is_some_and(|i| i.is_empty());
    assert!(none, "{answer}");
}
