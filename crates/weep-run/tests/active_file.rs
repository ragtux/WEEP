use std::path::Path;
use std::process::Command;
use weep_run::source::{debug_target, SourceTarget};

#[test]
#[ignore = "requires clang++, rustc, go and node on PATH"]
fn four_standalone_sources_run_from_a_directory_with_spaces() {
    let dir = tempfile::Builder::new()
        .prefix("weep example ")
        .tempdir()
        .unwrap();
    let root = dir.path();
    for (name, text) in [
        (
            "example.cpp",
            "#include <cstdio>\nint main() { int n = 17; std::printf(\"%d\\n\", n * 3); }",
        ),
        (
            "example.rs",
            "fn main() { let n = 17; println!(\"{}\", n * 3); }",
        ),
        (
            "example.go",
            "package main\nimport \"fmt\"\nfunc main() { n := 17; fmt.Println(n * 3) }",
        ),
        ("example.js", "const n = 17; console.log(n * 3);"),
    ] {
        let path = root.join(name);
        std::fs::write(&path, text).unwrap();
        let target = debug_target(&path, root).unwrap().unwrap();
        let output = match &target {
            SourceTarget::Configuration(c) => {
                let cmd = c.command(root, None).unwrap();
                Command::new(cmd.program)
                    .args(cmd.args)
                    .current_dir(cmd.cwd)
                    .output()
                    .unwrap()
            }
            SourceTarget::Compile(b) => {
                let compiled = Command::new(&b.command.program)
                    .args(&b.command.args)
                    .current_dir(&b.command.cwd)
                    .output()
                    .unwrap();
                assert!(
                    compiled.status.success(),
                    "{name}: {}",
                    String::from_utf8_lossy(&compiled.stderr)
                );
                Command::new(b.executable())
                    .current_dir(root)
                    .output()
                    .unwrap()
            }
        };
        assert!(
            output.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).trim(),
            "51",
            "{name}"
        );
    }
}

#[test]
fn cargo_examples_and_go_packages_use_their_project() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("Cargo.toml"), "").unwrap();
    std::fs::write(root.join("go.mod"), "module example.org/fixture").unwrap();
    let config = |file: &Path| match debug_target(&root.join(file), root).unwrap().unwrap() {
        SourceTarget::Configuration(config) => config,
        SourceTarget::Compile(_) => panic!("expected a project target"),
    };
    assert_eq!(
        config(Path::new("examples/rotate.rs")).cargo_args,
        ["run", "--example", "rotate"]
    );
    assert_eq!(
        config(Path::new("src/bin/greet/main.rs")).cargo_args,
        ["run", "--bin", "greet"]
    );
    assert_eq!(config(Path::new("cmd/foo/main.go")).args, ["run", "."]);
}
