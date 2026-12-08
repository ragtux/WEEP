//! `cargo metadata` on a real fixture workspace, and the commands its
//! target rows run, run by real cargo.

mod common;

use common::{probe_workspace, strings, Fixture};
use weep_cargo::features::FeatureState;
use weep_cargo::metadata::{self, DependencyKind, TargetKind};

#[test]
fn the_workspace_loads_off_the_ui_thread() {
    let fx = probe_workspace();
    let (tx, rx) = std::sync::mpsc::channel();
    let job = metadata::load(&fx.path("core/src"), move || tx.send(()).unwrap());
    rx.recv().unwrap();
    let ws = job.wait().unwrap().unwrap();

    assert_eq!(ws.root, fx.root());
    assert_eq!(ws.target_directory, common::target_dir(&fx.root()));
    let names: Vec<&str> = ws.packages.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["app", "probe-core", "derive", "helper"]);
    // Run in core's directory: core is what a bare `cargo build` builds.
    let defaults: Vec<&str> = ws
        .packages
        .iter()
        .filter(|p| p.default_member)
        .map(|p| p.name.as_str())
        .collect();
    assert_eq!(defaults, ["probe-core"]);
    let from_root = metadata::load_blocking(&fx.root()).unwrap();
    assert!(from_root.packages.iter().all(|p| p.default_member));
    // `--no-deps`: nothing was resolved, so no lockfile was written.
    assert!(!fx.path("Cargo.lock").exists());

    let core = ws.package("probe-core").unwrap();
    assert_eq!(core.version, "0.2.0");
    assert_eq!(core.manifest_path, fx.path("core/Cargo.toml"));
    let targets: Vec<(TargetKind, &str)> = core
        .sorted_targets()
        .iter()
        .map(|t| (t.kind, t.name.as_str()))
        .collect();
    assert_eq!(
        targets,
        [
            (TargetKind::Lib, "probe_core"),
            (TargetKind::Bin, "tool"),
            (TargetKind::Example, "echo"),
            (TargetKind::Example, "extra_demo"),
            (TargetKind::Test, "integration"),
            (TargetKind::Bench, "speed"),
            (TargetKind::BuildScript, "build-script-build"),
        ]
    );
    let demo = core.target(TargetKind::Example, "extra_demo").unwrap();
    assert_eq!(demo.required_features, ["extra"]);
    assert_eq!(demo.src_path, fx.path("core/examples/extra_demo.rs"));
    assert_eq!(
        ws.target_of_file(&fx.path("core/src/bin/tool.rs"))
            .map(|(p, t)| (p.name.as_str(), t.name.as_str())),
        Some(("probe-core", "tool"))
    );
    assert_eq!(
        ws.package_of_file(&fx.path("core/src/lib.rs"))
            .map(|p| p.name.as_str()),
        Some("probe-core")
    );
    assert_eq!(
        ws.package("derive").unwrap().lib().unwrap().kind,
        TargetKind::ProcMacro
    );

    // Features as written, and cargo's implicit one for `helper`.
    assert_eq!(core.features["extra"], ["dep:derive", "fancy"]);
    assert_eq!(core.features["loud"], ["derive?/shout"]);
    assert_eq!(core.features["helper"], ["dep:helper"]);
    assert!(!core.features.contains_key("derive"));

    // Dependencies with their kind, rename and options.
    let app = ws.package("app").unwrap();
    let dep = &app.dependencies[0];
    assert_eq!((dep.name.as_str(), dep.key()), ("probe-core", "core"));
    assert!(!dep.uses_default_features);
    assert_eq!(dep.features, ["fancy"]);
    assert_eq!(
        ws.member_of(dep).map(|p| p.name.as_str()),
        Some("probe-core")
    );
    let normal: Vec<(&str, bool)> = core
        .dependencies_of(DependencyKind::Normal)
        .iter()
        .map(|d| (d.key(), d.optional))
        .collect();
    assert_eq!(normal, [("derive", true), ("helper", true)]);
    let dev = core.dependencies_of(DependencyKind::Dev);
    assert_eq!(dev.len(), 1);
    assert_eq!(dev[0].features, ["fancy"]);
}

#[test]
fn a_broken_manifest_is_an_error_with_cargos_words() {
    let fx = Fixture::new(&[("Cargo.toml", "[package]\nname = \n")]);
    let err = metadata::load_blocking(&fx.root()).unwrap_err();
    assert!(err.starts_with("error"), "{err}");
    assert!(err.contains("Cargo.toml"), "{err}");
    let none = tempfile::tempdir().unwrap();
    let err = metadata::load_blocking(none.path()).unwrap_err();
    assert!(err.contains("could not find `Cargo.toml`"), "{err}");
}

#[test]
fn target_rows_run_what_cargo_takes() {
    let fx = probe_workspace();
    let ws = metadata::load_blocking(&fx.root()).unwrap();
    let core = ws.package("probe-core").unwrap();
    let state = FeatureState::default();
    let args = state.package_args(&core.name);
    let row = |kind, name| {
        let t = core.target(kind, name).unwrap();
        ws.run_target(core, t, &args)
    };

    let demo = row(TargetKind::Example, "extra_demo").unwrap();
    assert_eq!(demo.name, "run extra_demo");
    assert_eq!(
        demo.cargo_args,
        strings(&[
            "run",
            "--package",
            "probe-core",
            "--example",
            "extra_demo",
            "--features",
            "extra"
        ])
    );
    assert_eq!(demo.working_dir, fx.root());
    assert!(demo.debug);
    let lib = row(TargetKind::Lib, "probe_core").unwrap();
    assert_eq!(
        lib.cargo_args,
        strings(&["build", "--package", "probe-core", "--lib"])
    );
    assert!(!lib.debug);
    let it = row(TargetKind::Test, "integration").unwrap();
    assert_eq!(
        it.cargo_args,
        strings(&["test", "--package", "probe-core", "--test", "integration"])
    );
    let bench = row(TargetKind::Bench, "speed").unwrap();
    assert_eq!(
        bench.cargo_args,
        strings(&["bench", "--package", "probe-core", "--bench", "speed"])
    );
    assert!(row(TargetKind::BuildScript, "build-script-build").is_none());
    let unit = ws.test_target(core, core.lib().unwrap(), &args).unwrap();
    assert_eq!(
        unit.cargo_args,
        strings(&["test", "--package", "probe-core", "--lib"])
    );
    let tool = core.target(TargetKind::Bin, "tool").unwrap();
    assert_eq!(
        ws.test_target(core, tool, &args).unwrap().cargo_args,
        strings(&["test", "--package", "probe-core", "--bin", "tool"])
    );

    // Every row's command works as given.
    for run in [&demo, &lib, &it, &unit, &bench] {
        let out = fx.cargo(&run.cargo_args);
        assert!(out.success, "{:?}: {}", run.cargo_args, out.stderr);
    }
    // Without the required feature cargo would not have it.
    let mut bare = demo.cargo_args.clone();
    bare.truncate(5);
    let out = fx.cargo(&bare);
    assert!(!out.success);
    assert!(
        out.stderr.contains("requires the features: `extra`"),
        "{}",
        out.stderr
    );

    // The package's chosen features ride along.
    let mut state = FeatureState::default();
    state.toggle(&ws, "probe-core", "default").unwrap();
    state.toggle(&ws, "probe-core", "loud").unwrap();
    let args = state.package_args("probe-core");
    let demo = ws
        .run_target(
            core,
            core.target(TargetKind::Example, "extra_demo").unwrap(),
            &args,
        )
        .unwrap();
    assert_eq!(
        &demo.cargo_args[5..],
        strings(&["--no-default-features", "--features", "loud,extra"])
    );
    let out = fx.cargo(&demo.cargo_args);
    assert!(out.success, "{}", out.stderr);
}
