//! Where a tool is, and which files it runs on.
//!
//! A project has a tool when a `package.json` in the file's folder or a
//! folder above it lists the package (as a dependency of any kind) and the
//! package is installed in a `node_modules` there or further up, as Node
//! itself resolves it: WebStorm's "automatic" configuration (its nearest
//! `node_modules` package, only for files inside the package's scope), and
//! Fleet's "If detected (run if found in the project)". A package that is merely
//! installed (another tool's dependency, hoisted) is not the project's
//! choice and is run only where the mode is `Enabled`. Prettier and
//! Stylelint find their configuration and ignore files themselves, from
//! the path they are given, so nothing here reads `.prettierrc` or
//! `.stylelintrc`.

use globset::{GlobBuilder, GlobMatcher};
use std::path::{Path, PathBuf};
use weep_lang::formatters::{Cli, Mode};

/// A tool found for a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// What runs: a script (run by `node`) or a program.
    pub program: PathBuf,
    /// Whether `program` is a script for `node`.
    pub script: bool,
    /// The folder it runs in: the project's, else the file's.
    pub cwd: PathBuf,
    /// The `package.json` folder that lists it, when the project does.
    pub project: Option<PathBuf>,
}

/// What a look for a tool found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lookup {
    Found(Found),
    /// The mode wants it and it is nowhere: said once, with the install
    /// line.
    Missing,
    /// Not the project's, under `Auto`: nothing runs and nothing is said.
    NotHere,
}

/// Looks for `cli` for `file`: the program the user named (`specific`,
/// Fleet's absolute path), else the project's own, else, where the mode is
/// `Enabled`, one installed above the file or on `PATH`.
pub fn find(cli: &Cli, file: &Path, specific: Option<&str>, mode: Mode) -> Lookup {
    if mode == Mode::Disabled {
        return Lookup::NotHere;
    }
    let folder = file.parent().unwrap_or(Path::new("/")).to_path_buf();
    if let Some(named) = specific.map(str::trim).filter(|s| !s.is_empty()) {
        let program = PathBuf::from(named);
        if !program.is_file() {
            return Lookup::Missing;
        }
        return Lookup::Found(Found {
            script: is_script(&program),
            program,
            cwd: folder,
            project: None,
        });
    }
    for dir in folder.ancestors() {
        if lists(&dir.join("package.json"), cli.package) {
            if let Some((program, _)) = installed(cli, dir) {
                return Lookup::Found(Found {
                    script: is_script(&program),
                    program,
                    cwd: dir.to_path_buf(),
                    project: Some(dir.to_path_buf()),
                });
            }
        }
    }
    if mode != Mode::Enabled {
        return Lookup::NotHere;
    }
    if let Some((program, at)) = installed(cli, &folder) {
        return Lookup::Found(Found {
            script: is_script(&program),
            program,
            cwd: at,
            project: None,
        });
    }
    match on_path(cli.program) {
        Some(program) => Lookup::Found(Found {
            script: is_script(&program),
            program,
            cwd: folder,
            project: None,
        }),
        None => Lookup::Missing,
    }
}

/// Whether the `package.json` at `path` lists `package` among its
/// dependencies of any kind.
fn lists(path: &Path, package: &str) -> bool {
    let Ok(text) = std::fs::read_to_string(path) else {
        return false;
    };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) else {
        return false;
    };
    [
        "dependencies",
        "devDependencies",
        "peerDependencies",
        "optionalDependencies",
    ]
    .iter()
    .any(|kind| json.get(kind).and_then(|d| d.get(package)).is_some())
}

/// The package's program as Node resolves it from `dir`: the first
/// `node_modules/<package>` at or above it, its `package.json`'s `bin`;
/// with the folder that holds that `node_modules`.
fn installed(cli: &Cli, dir: &Path) -> Option<(PathBuf, PathBuf)> {
    for at in dir.ancestors() {
        let package = at.join("node_modules").join(cli.package);
        let Ok(text) = std::fs::read_to_string(package.join("package.json")) else {
            continue;
        };
        let json: serde_json::Value = serde_json::from_str(&text).ok()?;
        let bin = match json.get("bin")? {
            serde_json::Value::String(path) => path.clone(),
            serde_json::Value::Object(map) => map
                .get(cli.program)
                .or_else(|| map.values().next())?
                .as_str()?
                .to_string(),
            _ => return None,
        };
        let program = package.join(bin);
        return program.is_file().then(|| (program, at.to_path_buf()));
    }
    None
}

/// Whether `program` is a Node script: by its extension, or a first line
/// that runs `node`.
fn is_script(program: &Path) -> bool {
    let ext = program
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    if matches!(ext.as_deref(), Some("js" | "cjs" | "mjs")) {
        return true;
    }
    let Ok(file) = std::fs::File::open(program) else {
        return false;
    };
    let mut head = [0u8; 128];
    let n = std::io::Read::read(&mut &file, &mut head).unwrap_or(0);
    let first = &head[..n];
    let line = first.split(|b| *b == b'\n').next().unwrap_or(&[]);
    line.starts_with(b"#!") && String::from_utf8_lossy(line).contains("node")
}

/// `name` on `PATH`, with the platform's executable suffixes.
fn on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let names: Vec<String> = if cfg!(windows) {
        vec![format!("{name}.cmd"), format!("{name}.exe"), name.into()]
    } else {
        vec![name.into()]
    };
    std::env::split_paths(&path)
        .flat_map(|dir| names.iter().map(move |n| dir.join(n)))
        .find(|p| p.is_file())
}

/// The Node.js runtime the tools run under in a workspace root: the
/// toolchain chosen (or pinned) for it, with its environment (its `bin`
/// first on `PATH`), else the `node` on `PATH`
/// (`weep_toolchain::node::runtime`). `None` when there is no `node` at
/// all.
pub fn node_runtime(root: &Path) -> Option<weep_toolchain::node::Runtime> {
    let runtime = weep_toolchain::node::runtime(root);
    runtime.node.is_absolute().then_some(runtime)
}

/// One of Fleet's glob keys, compiled. Fleet's defaults, as its page shows
/// them, write a brace's alternatives with spaces after the commas
/// (`{css, less, scss}`); they are read without them, so `.less` matches.
#[derive(Clone, Debug)]
pub struct Glob {
    matcher: GlobMatcher,
}

impl Glob {
    /// `None` for a pattern that does not compile.
    pub fn new(pattern: &str) -> Option<Glob> {
        let mut clean = String::with_capacity(pattern.len());
        let mut depth = 0;
        let mut chars = pattern.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
            clean.push(c);
            if c == ',' && depth > 0 {
                while chars.peek().is_some_and(|c| *c == ' ') {
                    chars.next();
                }
            }
        }
        let glob = GlobBuilder::new(&clean)
            .literal_separator(true)
            .build()
            .ok()?;
        Some(Glob {
            matcher: glob.compile_matcher(),
        })
    }

    /// Whether `file` is one of the glob's: its path under the workspace's
    /// `root`, or its name alone for a file outside it.
    pub fn matches(&self, root: &Path, file: &Path) -> bool {
        let relative = match file.strip_prefix(root) {
            Ok(inside) => inside.to_path_buf(),
            Err(_) => file.file_name().map(PathBuf::from).unwrap_or_default(),
        };
        let text = relative.to_string_lossy().replace('\\', "/");
        self.matcher.is_match(text.as_str())
    }
}

/// Whether a workspace holding the files at `paths` (relative to its
/// root) has one some tool's row runs on by its default glob: what makes
/// the tools' settings rows show (rule 4 of admission).
pub fn present<'a>(paths: impl IntoIterator<Item = &'a str>) -> bool {
    let globs: Vec<Glob> = weep_lang::formatters::FORMATTERS
        .iter()
        .filter_map(|row| Glob::new(row.glob_default))
        .collect();
    let root = Path::new("");
    paths
        .into_iter()
        .any(|p| globs.iter().any(|g| g.matches(root, Path::new(p))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use weep_lang::formatters::formatter;

    fn prettier() -> &'static Cli {
        formatter("prettier").unwrap().cli().unwrap()
    }

    #[test]
    fn fleets_default_globs_take_the_web_files() {
        let root = Path::new("/w");
        let prettier = Glob::new(formatter("prettier").unwrap().glob_default).unwrap();
        assert!(prettier.matches(root, Path::new("/w/a.ts")));
        assert!(prettier.matches(root, Path::new("/w/src/deep/b.tsx")));
        assert!(!prettier.matches(root, Path::new("/w/src/b.rs")));
        assert!(!prettier.matches(root, Path::new("/w/a.ts.orig")));
        assert!(prettier.matches(root, Path::new("/elsewhere/x.js")));
        let stylelint = Glob::new(formatter("stylelint").unwrap().glob_default).unwrap();
        for file in ["/w/a.css", "/w/s/b.less", "/w/c.scss"] {
            assert!(stylelint.matches(root, Path::new(file)), "{file}");
        }
        assert!(!stylelint.matches(root, Path::new("/w/a.js")));
        assert!(Glob::new("{**/*").is_none());
        // What shows the rows: a web file or a stylesheet, not a Rust one.
        assert!(present(["src/main.rs", "web/app.tsx"]));
        assert!(present(["styles/site.scss"]));
        assert!(!present(["src/main.rs", "Cargo.toml", "README.md"]));
    }

    /// The web pack's merge: the rows show where a language whose files a
    /// default glob takes is present (`weep_lang::present`), the style
    /// sheets' three included now that they are languages. Fleet's globs
    /// leave out some extensions of those languages (`.mjs`, `.cts`):
    /// there no tool runs until a glob is widened, and no row shows.
    #[test]
    fn the_rows_show_where_the_languages_they_format_are_present() {
        let formatted = [
            ("a.js", "javascript"),
            ("a.jsx", "javascriptreact"),
            ("a.ts", "typescript"),
            ("a.tsx", "typescriptreact"),
            ("a.css", "css"),
            ("a.scss", "scss"),
            ("a.less", "less"),
            // Step 7: the components, by the widened globs (decision 4).
            ("App.vue", "vue"),
            ("App.svelte", "svelte"),
            ("index.astro", "astro"),
        ];
        for (file, id) in formatted {
            let ids: Vec<&str> = weep_lang::present([file]).iter().map(|l| l.id).collect();
            assert_eq!(ids, [id], "{file}");
            assert!(present([file]), "{file}");
        }
        for file in [
            "index.html",
            "data.json",
            "tsconfig.json",
            "main.rs",
            "q.sql",
        ] {
            assert!(!present([file]), "{file}");
        }
        for file in ["a.mjs", "a.cts"] {
            assert!(
                !weep_lang::present([file]).is_empty() && !present([file]),
                "{file}"
            );
        }
    }

    /// A project folder: `package.json` with `listed` as dev dependencies,
    /// and `installed` packages in its `node_modules`.
    fn project(dir: &Path, listed: &[&str], installed: &[&str]) {
        std::fs::create_dir_all(dir).unwrap();
        let deps: serde_json::Map<String, serde_json::Value> = listed
            .iter()
            .map(|p| (p.to_string(), "^3".into()))
            .collect();
        let json = serde_json::json!({ "devDependencies": deps });
        std::fs::write(dir.join("package.json"), json.to_string()).unwrap();
        for p in installed {
            let at = dir.join("node_modules").join(p);
            std::fs::create_dir_all(at.join("bin")).unwrap();
            std::fs::write(
                at.join("package.json"),
                format!("{{\"name\": \"{p}\", \"bin\": \"./bin/{p}.cjs\"}}"),
            )
            .unwrap();
            std::fs::write(
                at.join("bin").join(format!("{p}.cjs")),
                "#!/usr/bin/env node\n",
            )
            .unwrap();
        }
    }

    #[test]
    fn the_projects_own_package_is_found_from_a_file_below_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        project(root, &["prettier"], &["prettier"]);
        let file = root.join("src/deep/a.ts");
        let Lookup::Found(found) = find(prettier(), &file, None, Mode::Auto) else {
            panic!("not found");
        };
        assert!(found.script);
        assert_eq!(found.project.as_deref(), Some(root));
        assert!(found
            .program
            .ends_with("node_modules/prettier/bin/prettier.cjs"));
        // A monorepo's package lists it and the root installs it (hoisted).
        let app = root.join("packages/app");
        project(&app, &["prettier"], &[]);
        let Lookup::Found(found) = find(prettier(), &app.join("x.ts"), None, Mode::Auto) else {
            panic!("not found");
        };
        assert_eq!(found.project.as_deref(), Some(app.as_path()));
        assert_eq!(found.cwd, app);
        // Off: nothing is looked for.
        assert_eq!(
            find(prettier(), &file, None, Mode::Disabled),
            Lookup::NotHere
        );
    }

    #[test]
    fn an_installed_package_the_project_does_not_list_runs_only_when_enabled() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        project(root, &["eslint"], &["prettier"]);
        let file = root.join("a.ts");
        assert_eq!(find(prettier(), &file, None, Mode::Auto), Lookup::NotHere);
        assert!(matches!(
            find(prettier(), &file, None, Mode::Enabled),
            Lookup::Found(Found { project: None, .. })
        ));
        // Listed and not installed (no `npm install` yet): not the project's
        // until it is there.
        let other = tempfile::tempdir().unwrap();
        project(other.path(), &["prettier"], &[]);
        let file = other.path().join("a.ts");
        assert_eq!(find(prettier(), &file, None, Mode::Auto), Lookup::NotHere);
    }

    #[test]
    fn a_named_program_wins_and_a_wrong_one_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let named = dir.path().join("my-prettier");
        std::fs::write(&named, "#!/bin/sh\n").unwrap();
        let file = dir.path().join("a.ts");
        let named_str = named.to_string_lossy().to_string();
        let Lookup::Found(found) = find(prettier(), &file, Some(&named_str), Mode::Auto) else {
            panic!("not found");
        };
        assert_eq!(found.program, named);
        assert!(!found.script);
        let gone = dir.path().join("gone").to_string_lossy().to_string();
        assert_eq!(
            find(prettier(), &file, Some(&gone), Mode::Auto),
            Lookup::Missing
        );
        // An empty key is no name.
        assert_eq!(
            find(prettier(), &file, Some(" "), Mode::Auto),
            Lookup::NotHere
        );
    }
}
