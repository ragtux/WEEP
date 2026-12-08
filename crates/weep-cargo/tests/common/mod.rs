//! Fixture workspaces in temp dirs: path dependencies only, so cargo needs
//! no registry and no network.

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use weep_cargo::CargoCommand;

pub struct Fixture {
    pub dir: tempfile::TempDir,
}

impl Fixture {
    /// A workspace of `files` (path, text).
    pub fn new(files: &[(&str, &str)]) -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        for (path, text) in files {
            let path = dir.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        Fixture { dir }
    }

    /// The root as cargo names it.
    pub fn root(&self) -> PathBuf {
        resolved(self.dir.path())
    }

    pub fn path(&self, rel: &str) -> PathBuf {
        self.root().join(rel)
    }

    /// `cargo <args>` in the root, offline, without colour.
    pub fn cargo(&self, args: &[String]) -> weep_cargo::command::Output {
        cargo_in(&self.root(), args)
    }
}

/// A folder as cargo names it: links resolved (temp dirs may sit behind
/// one), without the `\\?\` Windows resolves to, which cargo never prints.
pub fn resolved(dir: &Path) -> PathBuf {
    let path = dir.canonicalize().unwrap();
    match path.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        Some(plain) => PathBuf::from(plain),
        None => path,
    }
}

/// Where cargo builds a workspace at `root`: its `target`, unless the tests
/// themselves run under a `CARGO_TARGET_DIR` (a checkout on a network share
/// builds onto a local disk), which cargo then answers for the fixture too.
pub fn target_dir(root: &Path) -> PathBuf {
    match std::env::var_os("CARGO_TARGET_DIR") {
        Some(dir) => PathBuf::from(dir),
        None => root.join("target"),
    }
}

pub fn cargo_in(dir: &Path, args: &[String]) -> weep_cargo::command::Output {
    let mut cmd = CargoCommand::cargo(dir, &[])
        .args(args.iter().cloned())
        .env("CARGO_TERM_COLOR", "never")
        .env("CARGO_NET_OFFLINE", "true");
    // The tests' own build must not leak into the fixture's.
    cmd.env.push((
        "CARGO_TARGET_DIR".into(),
        dir.join("target").display().to_string(),
    ));
    cmd.output().unwrap()
}

pub fn strings(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| w.to_string()).collect()
}

/// The RustRover probe's workspace, extended: `app` (bin) on `probe-core`
/// renamed `core` without its defaults; `probe-core` (lib, build script,
/// bin, examples, an integration test, a bench) with `default`, `fancy`,
/// `extra = [dep:derive, fancy]`, an implicit feature for the optional
/// `helper`, and a weak `derive?/shout`; `derive` (proc-macro, with
/// `shout`); `helper` (lib, with `fancy` too).
pub fn probe_workspace() -> Fixture {
    Fixture::new(&[
        (
            "Cargo.toml",
            "[workspace]\nresolver = \"2\"\nmembers = [\"app\", \"core\", \"derive\", \"helper\"]\n",
        ),
        (
            "app/Cargo.toml",
            r#"[package]
name = "app"
version = "0.1.0"
edition = "2021"

[dependencies]
core = { path = "../core", package = "probe-core", default-features = false, features = ["fancy"] }

[features]
loud = ["core/extra"]
"#,
        ),
        ("app/src/main.rs", "fn main() {\n    println!(\"{}\", core::add(1, 2));\n}\n"),
        (
            "core/Cargo.toml",
            r#"[package]
name = "probe-core"
version = "0.2.0"
edition = "2021"

[dependencies]
derive = { path = "../derive", optional = true }
helper = { path = "../helper", optional = true }

[dev-dependencies]
helper = { path = "../helper", features = ["fancy"] }

[features]
default = ["fancy"]
fancy = []
extra = ["dep:derive", "fancy"]
loud = ["derive?/shout"]

[[example]]
name = "extra_demo"
required-features = ["extra"]

[[bench]]
name = "speed"
harness = false
"#,
        ),
        ("core/build.rs", "fn main() {}\n"),
        (
            "core/src/lib.rs",
            "pub fn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn adds() {\n        assert_eq!(super::add(1, 2), 3);\n    }\n}\n",
        ),
        ("core/src/bin/tool.rs", "fn main() {}\n"),
        ("core/examples/echo.rs", "fn main() {}\n"),
        ("core/examples/extra_demo.rs", "fn main() {}\n"),
        ("core/tests/integration.rs", "#[test]\nfn passes() {}\n"),
        ("core/benches/speed.rs", "fn main() {}\n"),
        (
            "derive/Cargo.toml",
            "[package]\nname = \"derive\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[lib]\nproc-macro = true\n\n[features]\nshout = []\n",
        ),
        ("derive/src/lib.rs", "\n"),
        (
            "helper/Cargo.toml",
            "[package]\nname = \"helper\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[features]\nfancy = []\n",
        ),
        ("helper/src/lib.rs", "\n"),
    ])
}
