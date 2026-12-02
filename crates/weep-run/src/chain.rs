//! `dependsOn`: "List of names of other configurations which will be
//! executed before this configuration." The order a start runs in
//! ([`run_order`]) and the rows that cannot start at all ([`unrunnable`]).
//!
//! As Fleet 1.48 does it (probed on Linux, `docs/fleet-probe.md`, "Ported
//! leftovers: run-port"): the dependencies run first, each to its end, in
//! the order listed and depth first, so a dependency's own come before it;
//! each configuration runs once per start even when reached twice (a
//! diamond); the next starts whatever the last one's exit code was. A name
//! reaches the first configuration of that name (the file allows two of one
//! name). A configuration whose dependencies hold a cycle or a name no
//! configuration has cannot be started: Fleet's Run & Debug popup greys it.

use crate::RunConfig;
use std::fmt;

/// Why a start cannot be ordered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OrderError {
    /// Configuration `by` depends on `name`, which no configuration has.
    Unknown { name: String, by: String },
    /// The configurations along the path depend on each other, the first
    /// name repeated at its end: `a -> b -> a`.
    Cycle(Vec<String>),
}

impl fmt::Display for OrderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OrderError::Unknown { name, by } => {
                write!(
                    f,
                    "'{by}' depends on '{name}', and no configuration has that name"
                )
            }
            OrderError::Cycle(path) => {
                let path: Vec<String> = path.iter().map(|n| format!("'{n}'")).collect();
                write!(
                    f,
                    "The configurations depend on each other: {}",
                    path.join(" -> ")
                )
            }
        }
    }
}

impl std::error::Error for OrderError {}

/// What a start of configuration `target` runs, as indices into `configs`:
/// its dependencies, transitively and each once, then `target` last.
pub fn run_order(configs: &[RunConfig], target: usize) -> Result<Vec<usize>, OrderError> {
    #[derive(Clone, Copy, PartialEq)]
    enum Mark {
        New,
        Visiting,
        Done,
    }
    fn visit(
        configs: &[RunConfig],
        ix: usize,
        marks: &mut [Mark],
        path: &mut Vec<usize>,
        out: &mut Vec<usize>,
    ) -> Result<(), OrderError> {
        match marks[ix] {
            Mark::Done => return Ok(()),
            Mark::Visiting => {
                let from = path.iter().position(|&p| p == ix).unwrap_or(0);
                let mut cycle: Vec<String> = path[from..]
                    .iter()
                    .map(|&p| configs[p].name.clone())
                    .collect();
                cycle.push(configs[ix].name.clone());
                return Err(OrderError::Cycle(cycle));
            }
            Mark::New => {}
        }
        marks[ix] = Mark::Visiting;
        path.push(ix);
        for name in &configs[ix].depends_on {
            let dep = configs
                .iter()
                .position(|c| &c.name == name)
                .ok_or_else(|| OrderError::Unknown {
                    name: name.clone(),
                    by: configs[ix].name.clone(),
                })?;
            visit(configs, dep, marks, path, out)?;
        }
        path.pop();
        marks[ix] = Mark::Done;
        out.push(ix);
        Ok(())
    }
    let mut marks = vec![Mark::New; configs.len()];
    let mut out = Vec::new();
    if target < configs.len() {
        visit(configs, target, &mut marks, &mut Vec::new(), &mut out)?;
    }
    Ok(out)
}

/// Per configuration, whether its dependencies cannot be ordered (a cycle,
/// an unknown name): the rows the Run & Debug popup greys.
pub fn unrunnable(configs: &[RunConfig]) -> Vec<bool> {
    (0..configs.len())
        .map(|ix| run_order(configs, ix).is_err())
        .collect()
}

impl crate::RunFile {
    /// [`run_order`] for the first configuration named `name`; `None` when
    /// none is.
    pub fn run_order(&self, name: &str) -> Option<Result<Vec<usize>, OrderError>> {
        let ix = self.configurations.iter().position(|c| c.name == name)?;
        Some(run_order(&self.configurations, ix))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RunFile;

    fn config(name: &str, deps: &[&str]) -> RunConfig {
        RunConfig {
            name: name.into(),
            kind: "command".into(),
            program: Some("true".into()),
            args: Vec::new(),
            cargo_args: Vec::new(),
            working_dir: None,
            environment: Default::default(),
            environment_file: None,
            depends_on: deps.iter().map(|d| d.to_string()).collect(),
            allow_parallel_run: false,
            rest: Default::default(),
            line: None,
        }
    }

    fn names(configs: &[RunConfig], order: &[usize]) -> Vec<String> {
        order.iter().map(|&i| configs[i].name.clone()).collect()
    }

    #[test]
    fn no_dependencies_is_the_target_alone() {
        let configs = vec![config("a", &[]), config("b", &[])];
        assert_eq!(run_order(&configs, 1), Ok(vec![1]));
    }

    /// The probe's `deploy` row: `["build", "lint"]`, `build` on `lint`.
    /// Fleet ran lint, build, deploy: lint once.
    #[test]
    fn the_probes_chain_runs_its_deepest_first_and_each_once() {
        let configs = vec![
            config("deploy", &["build", "lint"]),
            config("build", &["lint"]),
            config("lint", &[]),
        ];
        let order = run_order(&configs, 0).unwrap();
        assert_eq!(names(&configs, &order), ["lint", "build", "deploy"]);
    }

    #[test]
    fn dependencies_run_in_the_listed_order() {
        let configs = vec![config("t", &["b", "a"]), config("a", &[]), config("b", &[])];
        let order = run_order(&configs, 0).unwrap();
        assert_eq!(names(&configs, &order), ["b", "a", "t"]);
    }

    #[test]
    fn a_diamond_runs_the_shared_one_once() {
        let configs = vec![
            config("top", &["left", "right"]),
            config("left", &["base"]),
            config("right", &["base"]),
            config("base", &[]),
        ];
        let order = run_order(&configs, 0).unwrap();
        assert_eq!(names(&configs, &order), ["base", "left", "right", "top"]);
        // Named twice in one list: still once.
        let configs = vec![config("t", &["a", "a"]), config("a", &[])];
        assert_eq!(run_order(&configs, 0), Ok(vec![1, 0]));
    }

    #[test]
    fn a_self_cycle_is_named() {
        let configs = vec![config("a", &["a"])];
        let err = run_order(&configs, 0).unwrap_err();
        assert_eq!(err, OrderError::Cycle(vec!["a".into(), "a".into()]));
        assert_eq!(
            err.to_string(),
            "The configurations depend on each other: 'a' -> 'a'"
        );
    }

    #[test]
    fn a_longer_cycle_is_named_from_where_it_closes() {
        let configs = vec![
            config("t", &["a"]),
            config("a", &["b"]),
            config("b", &["c"]),
            config("c", &["a"]),
        ];
        assert_eq!(
            run_order(&configs, 0),
            Err(OrderError::Cycle(vec![
                "a".into(),
                "b".into(),
                "c".into(),
                "a".into()
            ]))
        );
    }

    #[test]
    fn an_unknown_name_is_named_with_who_wants_it() {
        let configs = vec![config("t", &["a"]), config("a", &["nope"])];
        let err = run_order(&configs, 0).unwrap_err();
        assert_eq!(
            err,
            OrderError::Unknown {
                name: "nope".into(),
                by: "a".into()
            }
        );
        assert_eq!(
            err.to_string(),
            "'a' depends on 'nope', and no configuration has that name"
        );
    }

    #[test]
    fn a_duplicate_name_reaches_the_first_of_it() {
        let configs = vec![
            config("a", &[]),
            config("a", &["x"]),
            config("t", &["a"]),
            config("x", &[]),
        ];
        assert_eq!(run_order(&configs, 2), Ok(vec![0, 2]));
        // The second "a" started itself still has its own dependencies.
        assert_eq!(run_order(&configs, 1), Ok(vec![3, 1]));
        // A second "a" depending on "a" depends on the first, no cycle.
        let configs = vec![config("a", &[]), config("a", &["a"])];
        assert_eq!(run_order(&configs, 1), Ok(vec![0, 1]));
    }

    /// The probe's file: `cycle a` and `cycle b` on each other and
    /// `unknown dep` on `nope` were greyed in Fleet's popup, every other row
    /// (a dependent of a failing row too) was not.
    #[test]
    fn rows_with_a_cycle_or_an_unknown_name_cannot_start() {
        let configs = vec![
            config("deploy", &["build"]),
            config("build", &[]),
            config("cycle a", &["cycle b"]),
            config("cycle b", &["cycle a"]),
            config("unknown dep", &["nope"]),
            config("on a cycle", &["cycle a"]),
        ];
        assert_eq!(unrunnable(&configs), [false, false, true, true, true, true]);
    }

    #[test]
    fn the_file_orders_by_name() {
        let text = r#"{"configurations": [
            {"type": "command", "name": "build", "program": "true", "dependsOn": ["lint"]},
            {"type": "command", "name": "lint", "program": "true"}
        ]}"#;
        let file = RunFile::parse(text).unwrap();
        assert_eq!(file.run_order("build"), Some(Ok(vec![1, 0])));
        assert_eq!(file.run_order("missing"), None);
    }

    /// A real chain through `Run::spawn` (the toolchain's path), each step
    /// started as the last one ends, as the run tool does: a failing
    /// dependency does not stop the rest (Fleet ran `after fail` after
    /// `failing` exited 3).
    #[cfg(unix)]
    #[test]
    fn a_real_chain_runs_in_order_past_a_failure() {
        use crate::{Event, Run};
        use std::time::{Duration, Instant};
        fn shell(name: &str, deps: &[&str], line: &str) -> RunConfig {
            RunConfig {
                program: Some("sh".into()),
                args: vec!["-c".into(), line.into()],
                ..config(name, deps)
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let configs = vec![
            shell("t", &["a", "b"], "echo t >> log"),
            shell("a", &[], "echo a >> log; exit 3"),
            shell("b", &["a"], "echo b >> log"),
        ];
        let mut codes = Vec::new();
        for ix in run_order(&configs, 0).unwrap() {
            let command = configs[ix].command(dir.path(), None).unwrap();
            let mut run = Run::spawn(&command, || {}).unwrap();
            let deadline = Instant::now() + Duration::from_secs(20);
            let mut code = None;
            while Instant::now() < deadline && !run.exited() {
                for event in run.poll() {
                    if let Event::Exited(c) = event {
                        code = c;
                    }
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            for event in run.poll() {
                if let Event::Exited(c) = event {
                    code = c;
                }
            }
            codes.push(code);
        }
        let log = std::fs::read_to_string(dir.path().join("log")).unwrap();
        assert_eq!(log, "a\nb\nt\n");
        assert_eq!(codes, [Some(3), Some(0), Some(0)]);
    }
}
