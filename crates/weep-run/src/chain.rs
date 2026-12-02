//! `dependsOn`: "List of names of other configurations which will be
//! executed before this configuration." The order a start runs in
//! ([`run_order`]) and the rows that cannot start at all ([`unrunnable`]).
//!
//! As Fleet 1.48 does it (probed on Linux, `docs/fleet-probe.md`, "Ported
//! leftovers: run-port"): the dependencies run first, each to its end, in
//! the order listed and depth first, so a dependency's own come before it;
//! each configuration runs once per start even when reached twice (a
//! diamond); in Fleet the next starts whatever the last one's exit code
//! was. A name
//! reaches the first configuration of that name (the file allows two of one
//! name). A configuration whose dependencies hold a cycle or a name no
//! configuration has cannot be started: Fleet's Run & Debug popup greys it.
//!
//! One departure, the user's decision: a step that fails ends the chain
//! ([`next_step`]; Fleet goes on), and the run tool says which step, how,
//! and what did not run ([`halt_note`]).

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

/// How a step of a chain ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepEnd {
    /// The process exited with this code.
    Exited(i32),
    /// A signal ended it (not the user's Stop).
    Signal,
    /// It could not start.
    NotStarted,
    /// The user stopped it (Stop, closing the tab).
    Stopped,
}

impl StepEnd {
    /// The end of a step from what the run tool knows of it: whether the
    /// user stopped the tab, whether the process started, and its exit
    /// code (`None`: a signal).
    pub fn of(stopped: bool, started: bool, code: Option<i32>) -> StepEnd {
        match (stopped, started, code) {
            (true, _, _) => StepEnd::Stopped,
            (_, false, _) => StepEnd::NotStarted,
            (_, _, Some(code)) => StepEnd::Exited(code),
            (_, _, None) => StepEnd::Signal,
        }
    }
}

/// After step `at` of `len` ended as `end`, the one to start next: the
/// following step only when this one exited 0. A step that exits non-zero,
/// cannot start or is ended by a signal ends the chain there, and so does
/// the user's Stop.
///
/// A deliberate departure from Fleet 1.48, the user's decision: Fleet ran
/// `after fail` after its dependency `failing` exited 3 and said nothing
/// (`docs/fleet-probe.md`, "Leftover gaps: run-gaps"). Callers that debug
/// the configuration after its dependencies count the session as one more
/// step, so a failed dependency starts no session either.
pub fn next_step(at: usize, len: usize, end: StepEnd) -> Option<usize> {
    (end == StepEnd::Exited(0) && at + 1 < len).then_some(at + 1)
}

/// The row the run tool adds when a chain ends early: which step ended it
/// and how, and what did not run (`not_run`, in order) or was not debugged
/// (`not_debugged`, the configuration whose dependencies these were).
/// `None` when nothing was left to start. A stop reads differently from a
/// failure: the user chose it. WEEP's words (Fleet has none: it does not
/// stop on a failure, and says nothing after a Stop).
pub fn halt_note(
    name: &str,
    end: StepEnd,
    not_run: &[&str],
    not_debugged: Option<&str>,
) -> Option<String> {
    if end == StepEnd::Exited(0) || (not_run.is_empty() && not_debugged.is_none()) {
        return None;
    }
    let mut rest = Vec::new();
    if !not_run.is_empty() {
        rest.push(format!("{} did not run", quoted_list(not_run)));
    }
    if let Some(target) = not_debugged {
        rest.push(format!("\u{2018}{target}\u{2019} was not debugged"));
    }
    let rest = rest.join(" and ");
    let name = format!("\u{2018}{name}\u{2019}");
    Some(match end {
        StepEnd::Stopped => format!("Stopped during {name}: {rest}"),
        StepEnd::Exited(code) => format!("{name} exited with code {code}, so {rest}"),
        StepEnd::Signal => format!("{name} was ended by a signal, so {rest}"),
        StepEnd::NotStarted => format!("{name} could not start, so {rest}"),
    })
}

/// `‘a’`, `‘a’ and ‘b’`, `‘a’, ‘b’ and ‘c’`.
fn quoted_list(names: &[&str]) -> String {
    let quoted: Vec<String> = names
        .iter()
        .map(|n| format!("\u{2018}{n}\u{2019}"))
        .collect();
    match quoted.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, init)) => format!("{} and {last}", init.join(", ")),
        None => String::new(),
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

    #[test]
    fn only_an_exit_0_starts_the_next_step() {
        assert_eq!(next_step(0, 3, StepEnd::Exited(0)), Some(1));
        assert_eq!(next_step(1, 3, StepEnd::Exited(0)), Some(2));
        // The last step: nothing after it.
        assert_eq!(next_step(2, 3, StepEnd::Exited(0)), None);
        assert_eq!(next_step(0, 1, StepEnd::Exited(0)), None);
        // A failure ends the chain there (Fleet goes on: WEEP's departure).
        assert_eq!(next_step(0, 3, StepEnd::Exited(3)), None);
        assert_eq!(next_step(0, 3, StepEnd::Exited(-1)), None);
        assert_eq!(next_step(0, 3, StepEnd::Signal), None);
        assert_eq!(next_step(0, 3, StepEnd::NotStarted), None);
        // The user's Stop (Fleet's Stop on `lint` started neither `build`
        // nor `deploy`).
        assert_eq!(next_step(0, 3, StepEnd::Stopped), None);
    }

    #[test]
    fn a_steps_end_from_what_the_tool_knows() {
        assert_eq!(StepEnd::of(false, true, Some(0)), StepEnd::Exited(0));
        assert_eq!(StepEnd::of(false, true, Some(3)), StepEnd::Exited(3));
        assert_eq!(StepEnd::of(false, true, None), StepEnd::Signal);
        assert_eq!(StepEnd::of(false, false, None), StepEnd::NotStarted);
        // A stop kills the process: the signal reads as the user's stop.
        assert_eq!(StepEnd::of(true, true, None), StepEnd::Stopped);
        assert_eq!(StepEnd::of(true, true, Some(0)), StepEnd::Stopped);
    }

    #[test]
    fn the_note_names_the_step_how_it_ended_and_what_did_not_run() {
        assert_eq!(
            halt_note("failing", StepEnd::Exited(3), &["after fail"], None).as_deref(),
            Some(
                "\u{2018}failing\u{2019} exited with code 3, so \u{2018}after fail\u{2019} \
                 did not run"
            )
        );
        assert_eq!(
            halt_note("lint", StepEnd::Signal, &["build", "deploy"], None).as_deref(),
            Some(
                "\u{2018}lint\u{2019} was ended by a signal, so \u{2018}build\u{2019} \
                 and \u{2018}deploy\u{2019} did not run"
            )
        );
        assert_eq!(
            halt_note("a", StepEnd::NotStarted, &["b", "c", "d"], None).as_deref(),
            Some(
                "\u{2018}a\u{2019} could not start, so \u{2018}b\u{2019}, \
                 \u{2018}c\u{2019} and \u{2018}d\u{2019} did not run"
            )
        );
        // The debug path: the session is the last thing not started.
        assert_eq!(
            halt_note("lint", StepEnd::Exited(1), &["build"], Some("dbg")).as_deref(),
            Some(
                "\u{2018}lint\u{2019} exited with code 1, so \u{2018}build\u{2019} \
                 did not run and \u{2018}dbg\u{2019} was not debugged"
            )
        );
        assert_eq!(
            halt_note("lint", StepEnd::Exited(1), &[], Some("dbg")).as_deref(),
            Some(
                "\u{2018}lint\u{2019} exited with code 1, so \u{2018}dbg\u{2019} was not debugged"
            )
        );
        // A stop reads as the user's.
        assert_eq!(
            halt_note("lint", StepEnd::Stopped, &["build", "deploy"], None).as_deref(),
            Some(
                "Stopped during \u{2018}lint\u{2019}: \u{2018}build\u{2019} and \
                 \u{2018}deploy\u{2019} did not run"
            )
        );
        // Nothing left to start (the last step, a single run): no row, the
        // badge says it, as in Fleet.
        assert_eq!(halt_note("t", StepEnd::Exited(5), &[], None), None);
        assert_eq!(halt_note("t", StepEnd::Stopped, &[], None), None);
        assert_eq!(halt_note("t", StepEnd::Exited(0), &["u"], None), None);
    }

    /// A real chain through `Run::spawn` (the toolchain's path), each step
    /// started as the last one ends through [`next_step`], as the run tool
    /// does: the middle step exits 3, so the last never runs (the file it
    /// would have written is absent).
    #[cfg(unix)]
    #[test]
    fn a_real_chain_stops_at_a_failure() {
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
            shell("t", &["a", "b"], "echo t >> log; touch t-ran"),
            shell("a", &[], "echo a >> log"),
            shell("b", &["a"], "echo b >> log; exit 3"),
        ];
        let order = run_order(&configs, 0).unwrap();
        assert_eq!(names(&configs, &order), ["a", "b", "t"]);
        let mut codes = Vec::new();
        let mut at = Some(0);
        let mut last = None;
        while let Some(step) = at {
            let command = configs[order[step]].command(dir.path(), None).unwrap();
            let mut run = Run::spawn(&command, || {}).unwrap();
            let deadline = Instant::now() + Duration::from_secs(20);
            let mut code = None;
            loop {
                for event in run.poll() {
                    if let Event::Exited(c) = event {
                        code = c;
                    }
                }
                if run.exited() || Instant::now() > deadline {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            for event in run.poll() {
                if let Event::Exited(c) = event {
                    code = c;
                }
            }
            codes.push(code);
            let end = StepEnd::of(false, true, code);
            last = Some((step, end));
            at = next_step(step, order.len(), end);
        }
        let log = std::fs::read_to_string(dir.path().join("log")).unwrap();
        assert_eq!(log, "a\nb\n");
        assert!(!dir.path().join("t-ran").exists());
        assert_eq!(codes, [Some(0), Some(3)]);
        let (step, end) = last.unwrap();
        assert_eq!((step, end), (1, StepEnd::Exited(3)));
        let not_run: Vec<&str> = order[step + 1..]
            .iter()
            .map(|&i| configs[i].name.as_str())
            .collect();
        assert_eq!(
            halt_note("b", end, &not_run, None).as_deref(),
            Some("\u{2018}b\u{2019} exited with code 3, so \u{2018}t\u{2019} did not run")
        );
    }
}
