//! Feature choices against real cargo: what `resolve` says is on must be
//! what `cargo check --workspace --all-targets` builds each member with,
//! given the flags `workspace_args` writes and given the two settings
//! rust-analyzer would pass (its check runs `cargo check --workspace
//! --all-targets` with `--features <list>` and `--no-default-features`).

mod common;

use common::{probe_workspace, strings, Fixture};
use std::collections::BTreeMap;
use weep_cargo::features::{resolve, CargoFeatures, FeatureState, Why};
use weep_cargo::messages::{parse_line, Message};
use weep_cargo::metadata::{self, Workspace};

/// Package name -> the features its library (or binary) was built with,
/// from the artifacts of a check with `args`.
fn cargo_features(fx: &Fixture, ws: &Workspace, args: &[String]) -> BTreeMap<String, Vec<String>> {
    let mut all = strings(&[
        "check",
        "--workspace",
        "--all-targets",
        "--message-format=json",
    ]);
    all.extend(args.iter().cloned());
    let out = fx.cargo(&all);
    assert!(out.success, "{all:?}: {}", out.stderr);
    let mut found = BTreeMap::new();
    for line in out.stdout.lines() {
        let Message::Artifact(a) = parse_line(line) else {
            continue;
        };
        let Some(p) = ws.packages.iter().find(|p| p.id == a.package_id) else {
            continue;
        };
        // The unit of the package's main target, not a test build.
        let main = a
            .target_kinds
            .iter()
            .any(|k| matches!(k.as_str(), "lib" | "proc-macro" | "bin"));
        if main && !a.test && a.target_name != "build-script-build" {
            let mut f = a.features.clone();
            f.sort();
            found.insert(p.name.clone(), f);
        }
    }
    found
}

fn resolved_features(ws: &Workspace, state: &FeatureState) -> BTreeMap<String, Vec<String>> {
    let r = resolve(ws, state);
    ws.packages
        .iter()
        .map(|p| {
            let f = r
                .features_of(&p.name)
                .iter()
                .map(|s| s.to_string())
                .collect();
            (p.name.clone(), f)
        })
        .collect()
}

/// rust-analyzer's check flags for `state`.
fn rust_analyzer_args(ws: &Workspace, state: &FeatureState) -> Vec<String> {
    let ra = state.to_rust_analyzer(ws);
    let mut args = Vec::new();
    match &ra.features {
        CargoFeatures::All => args.push("--all-features".to_string()),
        CargoFeatures::Selected(list) if !list.is_empty() => {
            args.push("--features".into());
            args.push(list.join(" "));
        }
        CargoFeatures::Selected(_) => {}
    }
    if ra.no_default_features {
        args.push("--no-default-features".into());
    }
    args
}

#[test]
fn resolved_features_are_what_cargo_builds() {
    let fx = probe_workspace();
    let ws = metadata::load_blocking(&fx.root()).unwrap();
    let mut states: Vec<(&str, FeatureState)> = Vec::new();
    states.push(("defaults", FeatureState::default()));
    let mut s = FeatureState::default();
    s.toggle(&ws, "app", "loud").unwrap();
    states.push(("app loud", s.clone()));
    s.toggle(&ws, "probe-core", "loud").unwrap();
    states.push(("and core loud (weak, on)", s));
    let mut s = FeatureState::default();
    s.toggle(&ws, "probe-core", "loud").unwrap();
    states.push(("core loud alone (weak, off)", s.clone()));
    s.toggle(&ws, "probe-core", "helper").unwrap();
    s.toggle(&ws, "helper", "fancy").unwrap_err();
    states.push(("core helper", s));
    let mut s = FeatureState::default();
    s.no_default_features(&ws);
    states.push(("no defaults", s.clone()));
    s.toggle(&ws, "derive", "shout").unwrap();
    states.push(("no defaults, derive shout", s));
    let mut s = FeatureState::default();
    s.all_features(&ws);
    states.push(("all", s));

    for (label, state) in &states {
        let expected = resolved_features(&ws, state);
        let exact = cargo_features(&fx, &ws, &state.workspace_args(&ws));
        assert_eq!(
            exact,
            expected,
            "{label}: workspace_args {:?}",
            state.workspace_args(&ws)
        );
        let ra = cargo_features(&fx, &ws, &rust_analyzer_args(&ws, state));
        assert_eq!(
            ra,
            expected,
            "{label}: rust-analyzer {:?}",
            state.to_rust_analyzer(&ws)
        );
        // And the settings read back as the same features.
        let ra = state.to_rust_analyzer(&ws);
        let back =
            FeatureState::from_rust_analyzer(&ws, &ra.features_json(), ra.no_default_features);
        assert_eq!(
            resolved_features(&ws, &back),
            expected,
            "{label}: read back"
        );
    }
}

#[test]
fn checkboxes_follow_cargos_rules() {
    let fx = probe_workspace();
    let ws = metadata::load_blocking(&fx.root()).unwrap();
    let mut state = FeatureState::default();
    let rows = |state: &FeatureState, package: &str| {
        let r = resolve(&ws, state);
        state.rows(&ws, &r, package)
    };

    // `app` depends on core with `fancy` and without its defaults, but the
    // workspace build turns core's defaults on anyway (core's own).
    let core = rows(&state, "probe-core");
    let names: Vec<&str> = core.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["default", "extra", "fancy", "helper", "loud"]);
    assert!(core[0].enabled && core[0].can_toggle);
    assert_eq!(core[0].why, [Why::Default]);
    let fancy = &core[2];
    assert!(fancy.enabled && !fancy.can_toggle);
    assert_eq!(
        fancy.why,
        [
            Why::ByFeature("default".into()),
            Why::ByDependent {
                package: "app".into(),
                feature: None
            }
        ]
    );
    assert!(state
        .toggle(&ws, "probe-core", "fancy")
        .unwrap_err()
        .contains("app depends on it"));

    // Defaults off: fancy stays, for app.
    state.toggle(&ws, "probe-core", "default").unwrap();
    let core = rows(&state, "probe-core");
    assert!(!core[0].enabled && core[0].can_toggle);
    assert!(core[2].enabled && !core[2].can_toggle);

    // app's `loud` asks for core's `extra`, which needs `derive` and `fancy`.
    state.toggle(&ws, "app", "loud").unwrap();
    let r = resolve(&ws, &state);
    assert_eq!(
        r.why("probe-core", "extra")
            .unwrap()
            .iter()
            .cloned()
            .collect::<Vec<_>>(),
        [Why::ByDependent {
            package: "app".into(),
            feature: Some("loud".into())
        }]
    );
    assert!(r.optional_dependencies["probe-core"].contains("derive"));
    assert!(state.toggle(&ws, "probe-core", "extra").is_err());
    // Ticked and unticked again: back to the start.
    state.toggle(&ws, "app", "loud").unwrap();
    state.toggle(&ws, "probe-core", "default").unwrap();
    assert!(state.is_default());
    assert!(state.toggle(&ws, "probe-core", "nope").is_err());
    assert!(state.toggle(&ws, "nope", "x").is_err());
}

#[test]
fn rust_analyzer_gets_plain_names_where_they_say_the_same() {
    let fx = probe_workspace();
    let ws = metadata::load_blocking(&fx.root()).unwrap();
    let mut state = FeatureState::default();
    let ra = state.to_rust_analyzer(&ws);
    assert!(ra.is_default());
    assert_eq!(ra.features_json(), serde_json::json!([]));

    // `extra` is core's alone: a plain name.
    state.toggle(&ws, "probe-core", "extra").unwrap();
    let ra = state.to_rust_analyzer(&ws);
    assert_eq!(ra.features, CargoFeatures::Selected(strings(&["extra"])));
    assert!(!ra.no_default_features && ra.caveats.is_empty());

    // `loud` is app's and core's: qualified, and said so.
    state.toggle(&ws, "app", "loud").unwrap();
    let ra = state.to_rust_analyzer(&ws);
    assert_eq!(
        ra.features,
        CargoFeatures::Selected(strings(&["app/loud", "extra"]))
    );
    assert_eq!(ra.caveats.len(), 1, "{:?}", ra.caveats);
    assert!(ra.caveats[0].contains("app"));

    // Defaults off in core only: every package's go, the others' come back
    // by name (core is the only one with a `default`).
    let mut state = FeatureState::default();
    state.toggle(&ws, "probe-core", "default").unwrap();
    let ra = state.to_rust_analyzer(&ws);
    assert!(ra.no_default_features);
    assert_eq!(ra.features, CargoFeatures::Selected(Vec::new()));

    let mut state = FeatureState::default();
    state.all_features(&ws);
    assert_eq!(
        state.to_rust_analyzer(&ws).features_json(),
        serde_json::json!("all")
    );
    assert_eq!(state.workspace_args(&ws), ["--all-features"]);
    let back = FeatureState::from_rust_analyzer(&ws, &serde_json::json!("all"), false);
    assert_eq!(back, state);

    // A plain name ticks it wherever it exists.
    let back = FeatureState::from_rust_analyzer(&ws, &serde_json::json!(["loud"]), false);
    assert!(back.choice("app").chosen.contains("loud"));
    assert!(back.choice("probe-core").chosen.contains("loud"));
    let back = FeatureState::from_rust_analyzer(
        &ws,
        &serde_json::json!(["probe-core/default, app/loud"]),
        true,
    );
    assert!(!back.choice("probe-core").no_default_features);
    assert!(back.choice("derive").no_default_features);
    assert!(back.choice("app").chosen.contains("loud"));
}
