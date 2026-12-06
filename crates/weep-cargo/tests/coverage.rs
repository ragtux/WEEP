//! Coverage: lcov recorded from a real `cargo llvm-cov` run, and real
//! end-to-end runs of both routes where their tools are on this machine
//! (each says so and returns when they are not).

mod common;

use common::Fixture;
use std::path::Path;
use weep_cargo::coverage::{
    detect, parse_lcov, run_blocking, test_args, BarePlan, Count, LineStatus, Lookup, Route,
};

/// `sign` with three ways out; the test takes one.
const LIB: &str = r#"pub fn sign(x: i32) -> &'static str {
    if x > 0 {
        "pos"
    } else if x < 0 {
        "neg"
    } else {
        "zero"
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn positive() {
        assert_eq!(super::sign(3), "pos");
    }
}
"#;

fn fixture() -> Fixture {
    Fixture::new(&[
        (
            "Cargo.toml",
            "[package]\nname = \"lib1\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n",
        ),
        ("src/lib.rs", LIB),
    ])
}

/// What both routes report for `LIB` (LLVM 21's line records).
fn assert_sign_coverage(report: &weep_cargo::coverage::Report, lib: &Path) {
    let file = report.file(lib).unwrap_or_else(|| panic!("{report:?}"));
    let hits: Vec<(u32, u64)> = file.lines.iter().map(|(l, h)| (*l, *h)).collect();
    assert_eq!(
        hits,
        [
            (1, 1),
            (2, 1),
            (3, 1),
            (4, 0),
            (5, 0),
            (7, 0),
            (9, 1),
            (14, 1),
            (15, 1),
            (16, 1)
        ]
    );
    let s = file.summary();
    assert_eq!(s.lines, Count { found: 10, hit: 7 });
    assert_eq!(s.lines.percent(), Some(70.0));
    assert_eq!(s.functions, Count { found: 2, hit: 2 });
    assert_eq!(s.branches, Count::default());
    assert_eq!(file.row_status(2), Some(LineStatus::Covered));
    assert_eq!(file.row_status(4), Some(LineStatus::NotCovered));
    assert_eq!(file.row_status(5), None);
    assert_eq!(report.totals().lines, Count { found: 10, hit: 7 });
}

#[test]
fn recorded_cargo_llvm_cov_lcov_parses() {
    // `cargo llvm-cov --lcov --output-path lcov.info` (cargo-llvm-cov 0.8.7,
    // rustc 1.95.0, LLVM 21.1.8) on the fixture, its root renamed /w.
    let text = include_str!("data/cargo-llvm-cov-0.8.7.lcov");
    let report = parse_lcov(text);
    assert_eq!(report.files.len(), 1);
    assert_sign_coverage(&report, Path::new("/w/src/lib.rs"));
    let names: Vec<&str> = report.files[0]
        .functions
        .iter()
        .map(|f| f.name.as_str())
        .collect();
    assert!(names.iter().all(|n| n.starts_with("_RNv")), "{names:?}");
}

#[test]
fn the_bare_route_runs_end_to_end() {
    let tools = detect(&Lookup::from_env());
    if let Err(e) = tools.route() {
        eprintln!("skipped, no coverage tools here: {e}");
        return;
    }
    let fx = fixture();
    let root = fx.root();
    let plan = BarePlan::new(&root, &root.join("target"), &tools, &[]).unwrap();
    plan.clear_profiles().unwrap();
    let out = plan.test_command().output().unwrap();
    assert!(out.success, "{}", out.stderr);
    assert!(!plan.profile_files().is_empty());
    let report = plan.finish().unwrap();
    assert_sign_coverage(&report, &root.join("src/lib.rs"));
    // The normal target directory was left alone.
    assert!(!root.join("target/debug").exists());

    // A second run starts from no profiles.
    plan.clear_profiles().unwrap();
    assert!(plan.profile_files().is_empty());
    let err = plan.finish().unwrap_err();
    assert!(err.to_string().contains("no coverage profile"), "{err}");
}

#[test]
fn cargo_llvm_cov_runs_end_to_end() {
    let tools = detect(&Lookup::from_env());
    match tools.route() {
        Ok(Route::CargoLlvmCov) => {}
        other => {
            eprintln!("skipped, cargo-llvm-cov is not here: {other:?}");
            return;
        }
    }
    let fx = fixture();
    let root = fx.root();
    let lcov = root.join("lcov.info");
    let out = tools.cargo_llvm_cov(&root, &lcov, &[]).output().unwrap();
    assert!(out.success, "{}", out.stderr);
    let report = parse_lcov(&std::fs::read_to_string(&lcov).unwrap());
    assert_sign_coverage(&report, &root.join("src/lib.rs"));
}

#[test]
fn a_run_reports_failed_tests_with_what_ran() {
    let tools = detect(&Lookup::from_env());
    if let Err(e) = tools.route() {
        eprintln!("skipped, no coverage tools here: {e}");
        return;
    }
    let fx = Fixture::new(&[
        (
            "Cargo.toml",
            "[package]\nname = \"lib2\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n",
        ),
        (
            "src/lib.rs",
            "pub fn one() -> u32 {\n    1\n}\n\n#[test]\nfn fails() {\n    assert_eq!(one(), 2);\n}\n\n#[test]\nfn other() {}\n",
        ),
    ]);
    let root = fx.root();
    // Only `fails`, as a run icon's row would name it.
    let row: Vec<String> = ["test", "--lib", "--", "fails", "--exact"]
        .map(String::from)
        .to_vec();
    let args = test_args(&row).unwrap();
    let outcome = run_blocking(&tools, &root, &root.join("target"), &args).unwrap();
    let failed = outcome.tests_failed.unwrap();
    assert!(failed.contains("error"), "{failed}");
    let file = outcome.report.file(&root.join("src/lib.rs")).unwrap();
    assert_eq!(file.row_hits(1), Some(1));
    assert_eq!(file.row_status(10), Some(LineStatus::NotCovered));
    assert_eq!(test_args(&["run".to_string()]), None);

    // A build that fails says so.
    std::fs::write(root.join("src/lib.rs"), "pub fn x() -> u32 { \"no\" }\n").unwrap();
    let err = run_blocking(&tools, &root, &root.join("target"), &[]).unwrap_err();
    let step = match outcome.route {
        Route::CargoLlvmCov => "cargo llvm-cov failed",
        Route::Bare => "cargo test failed",
    };
    assert!(err.to_string().contains(step), "{err}");
}
