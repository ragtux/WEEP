//! Debug targets inferred from the active source file when no run configuration is selected.

use crate::{Command, RunConfig};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tempfile::TempDir;

pub enum SourceTarget {
    Configuration(RunConfig),
    Compile(NativeBuild),
}

#[derive(Clone, Debug)]
pub struct NativeBuild {
    pub command: Command,
    /// Kept for the lifetime of the session so that Restart can rebuild and launch.
    output_dir: Arc<TempDir>,
}

fn compiler(program: &str) -> String {
    // Match Visual Studio's STL and SDK. A separate LLVM on PATH may predate them.
    #[cfg(all(windows, target_env = "msvc"))]
    if program.starts_with("clang") {
        if let Some(tool) =
            find_msvc_tools::find_tool(std::env::consts::ARCH, &format!("{program}.exe"))
        {
            return tool.path().to_string_lossy().into_owned();
        }
    }
    program.to_owned()
}

impl NativeBuild {
    pub fn executable(&self) -> PathBuf {
        self.output_dir
            .path()
            .join(format!("program{}", std::env::consts::EXE_SUFFIX))
    }
}

fn cargo_args(relative: &Path) -> Option<Vec<String>> {
    for (folder, subcommand, flag) in [
        ("src/bin", "run", "--bin"),
        ("examples", "run", "--example"),
        ("tests", "test", "--test"),
    ] {
        if let Ok(target) = relative.strip_prefix(folder) {
            let first = target.components().next()?;
            let stem = Path::new(first.as_os_str()).file_stem()?.to_str()?;
            return Some(vec![subcommand.into(), flag.into(), stem.into()]);
        }
    }
    relative.starts_with("src").then(|| vec!["run".into()])
}

pub fn debug_target(path: &Path, workspace: &Path) -> std::io::Result<Option<SourceTarget>> {
    let Some(dir) = path.parent() else {
        return Ok(None);
    };
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    let file = path.to_string_lossy().into_owned();
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let package = |marker: &str| {
        dir.ancestors()
            .take_while(|d| d.starts_with(workspace))
            .find(|d| d.join(marker).is_file())
    };
    let config = |program: &str, args: Vec<String>| RunConfig {
        kind: "command".into(),
        name: name.clone(),
        program: Some(program.into()),
        args,
        working_dir: Some(dir.to_string_lossy().into_owned()),
        ..Default::default()
    };
    if ext == "rs" {
        if let Some(root) = package("Cargo.toml") {
            if let Some(args) = path.strip_prefix(root).ok().and_then(cargo_args) {
                return Ok(Some(SourceTarget::Configuration(RunConfig {
                    kind: "cargo".into(),
                    name,
                    cargo_args: args,
                    working_dir: Some(root.to_string_lossy().into_owned()),
                    ..Default::default()
                })));
            }
        }
    }
    let target = match ext {
        "js" | "mjs" | "cjs" | "ts" | "mts" | "cts" => {
            SourceTarget::Configuration(config("node", vec![file]))
        }
        "go" => {
            let target = if package("go.mod").is_some() {
                ".".into()
            } else {
                file
            };
            SourceTarget::Configuration(config("go", vec!["run".into(), target]))
        }
        "lua" => SourceTarget::Configuration(config("lua", vec![file])),
        "py" | "pyw" => {
            let python = if cfg!(windows) {
                ".venv/Scripts/python.exe"
            } else {
                ".venv/bin/python"
            };
            let interpreter = package(python).map(|p| p.join(python)).unwrap_or_else(|| {
                if cfg!(windows) {
                    "python".into()
                } else {
                    "python3".into()
                }
            });
            SourceTarget::Configuration(config(&interpreter.to_string_lossy(), vec![file]))
        }
        "c" | "C" | "cpp" | "cc" | "cxx" | "c++" | "rs" => {
            let program = match ext {
                "rs" => "rustc",
                "c" => "clang",
                _ => "clang++",
            };
            let mut args: Vec<String> = vec!["-g".into()];
            if ext == "rs" {
                args.extend([
                    "--edition=2021".into(),
                    "--crate-name".into(),
                    "weep_debuggee".into(),
                ]);
            } else {
                args.push("-O0".into());
                if ext != "c" {
                    args.push("-std=c++17".into());
                }
                if cfg!(all(windows, target_env = "msvc")) {
                    args.extend(["-gcodeview".into(), "-Xlinker".into(), "/DEBUG".into()]);
                }
            }
            let mut build = NativeBuild {
                command: Command {
                    program: compiler(program),
                    args,
                    cwd: dir.into(),
                    env: vec![],
                    display: String::new(),
                },
                output_dir: Arc::new(tempfile::Builder::new().prefix("weep-debug-").tempdir()?),
            };
            let output = build.executable();
            build
                .command
                .args
                .extend([file, "-o".into(), output.to_string_lossy().into_owned()]);
            build.command.display = format!("{} {}", program, build.command.args.join(" "));
            SourceTarget::Compile(build)
        }
        _ => return Ok(None),
    };
    Ok(Some(target))
}
