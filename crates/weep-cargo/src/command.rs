//! A process as data: what to run, where and with which environment. The
//! app turns one into `weep_run::Command` (the same four fields) when it
//! runs in the run tool; the crate runs its own short ones (metadata, tool
//! versions, the steps of a coverage run) to the end with [`CargoCommand::output`].

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Stdio;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CargoCommand {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    /// Set over the inherited environment.
    pub env: Vec<(String, String)>,
}

/// What a finished process left.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output {
    pub success: bool,
    /// The exit code; `None` when a signal ended it.
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

impl CargoCommand {
    /// `cargo <args>` in `cwd`.
    pub fn cargo(cwd: &Path, args: &[&str]) -> CargoCommand {
        CargoCommand {
            program: PathBuf::from("cargo"),
            args: args.iter().map(|a| a.to_string()).collect(),
            cwd: cwd.to_path_buf(),
            env: Vec::new(),
        }
    }

    pub fn arg(mut self, arg: impl Into<String>) -> Self {
        self.args.push(arg.into());
        self
    }

    pub fn args<I: IntoIterator<Item = S>, S: Into<String>>(mut self, args: I) -> Self {
        self.args.extend(args.into_iter().map(Into::into));
        self
    }

    /// Sets `key` (replacing an earlier value of this command's).
    pub fn env(mut self, key: &str, value: impl Into<String>) -> Self {
        self.env.retain(|(k, _)| k != key);
        self.env.push((key.to_string(), value.into()));
        self
    }

    /// The value this command sets for `key`, if it sets one.
    pub fn env_value(&self, key: &str) -> Option<&str> {
        self.env
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    /// The command line as a run tool's header shows it (arguments with
    /// spaces quoted).
    pub fn display(&self) -> String {
        let quote = |s: &str| {
            if s.is_empty() || s.contains(char::is_whitespace) || s.contains('"') {
                format!("{s:?}")
            } else {
                s.to_string()
            }
        };
        std::iter::once(self.program.to_string_lossy().as_ref())
            .map(quote)
            .chain(self.args.iter().map(|a| quote(a)))
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub fn to_std(&self) -> std::process::Command {
        // M10: under the toolchain chosen for the folder.
        let mut cmd = weep_toolchain::command(&self.program, &self.args, &self.cwd);
        cmd.current_dir(&self.cwd)
            .envs(self.env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::null());
        cmd
    }

    /// Runs it to the end, its output captured. `Err` only when it could
    /// not be started.
    pub fn output(&self) -> Result<Output, String> {
        let out = self
            .to_std()
            .output()
            .map_err(|e| format!("Cannot run {}: {e}", self.program.display()))?;
        Ok(Output {
            success: out.status.success(),
            code: out.status.code(),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        })
    }
}

impl Output {
    /// What went wrong, for an error value: cargo's own `error:` lines when
    /// there are any, else the last lines of stderr.
    pub fn failure(&self) -> String {
        let stderr = crate::messages::strip_ansi(&self.stderr);
        let errors: Vec<&str> = stderr
            .lines()
            .skip_while(|l| !l.starts_with("error"))
            .collect();
        let lines: Vec<&str> = if errors.is_empty() {
            let all: Vec<&str> = stderr.lines().filter(|l| !l.trim().is_empty()).collect();
            all[all.len().saturating_sub(5)..].to_vec()
        } else {
            errors
        };
        let text = lines.join("\n").trim().to_string();
        if text.is_empty() {
            match self.code {
                Some(code) => format!("exited with code {code}"),
                None => "ended by a signal".into(),
            }
        } else {
            text
        }
    }
}

/// The program `name` on `path` (the `PATH` variable's value), as the
/// shell would find it; on Windows with `.exe`.
pub fn find_on_path(name: &str, path: Option<&OsStr>) -> Option<PathBuf> {
    let path = path?;
    let file = if cfg!(windows) && Path::new(name).extension().is_none() {
        format!("{name}.exe")
    } else {
        name.to_string()
    };
    std::env::split_paths(path)
        .map(|dir| dir.join(&file))
        .find(|p| is_executable(p))
}

/// Whether `path` is a file that can be run.
pub fn is_executable(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_line_quotes_what_has_spaces() {
        let c = CargoCommand::cargo(Path::new("/w"), &["run", "--", "a b", ""])
            .env("A", "1")
            .env("A", "2");
        assert_eq!(c.display(), r#"cargo run -- "a b" """#);
        assert_eq!(c.env, vec![("A".to_string(), "2".to_string())]);
        assert_eq!(c.env_value("A"), Some("2"));
    }

    /// M10: `cargo` under a root with a chosen toolchain is that
    /// toolchain's (the Cargo tool's metadata, coverage's steps).
    #[cfg(unix)]
    #[test]
    fn cargo_is_the_chosen_toolchains() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let toolchain = tmp.path().join("stand-in");
        std::fs::create_dir_all(toolchain.join("bin")).unwrap();
        let cargo = toolchain.join("bin/cargo");
        std::fs::write(&cargo, "#!/bin/sh\necho \"stand-in $1\"\n").unwrap();
        std::fs::set_permissions(&cargo, std::fs::Permissions::from_mode(0o755)).unwrap();
        let root = tmp.path().join("ws");
        std::fs::create_dir_all(&root).unwrap();
        let chosen = weep_toolchain::rust::from_folder(&toolchain).unwrap();
        weep_toolchain::activate(&root, "rust", Some(chosen));
        let out = CargoCommand::cargo(&root, &["metadata"]).output();
        weep_toolchain::deactivate(&root);
        assert_eq!(out.unwrap().stdout.trim(), "stand-in metadata");
    }

    #[test]
    fn a_failure_says_what_cargo_said() {
        let out = Output {
            success: false,
            code: Some(101),
            stdout: String::new(),
            stderr: "   Compiling x\n\u{1b}[31merror\u{1b}[0m: boom\n  detail\n".into(),
        };
        assert_eq!(out.failure(), "error: boom\n  detail");
        let quiet = Output {
            stderr: String::new(),
            ..out
        };
        assert_eq!(quiet.failure(), "exited with code 101");
    }

    #[test]
    fn programs_are_found_on_the_path() {
        let path = std::env::var_os("PATH");
        assert!(find_on_path("cargo", path.as_deref()).is_some());
        assert!(find_on_path("no-such-program-weep", path.as_deref()).is_none());
        assert!(find_on_path("cargo", None).is_none());
    }
}
