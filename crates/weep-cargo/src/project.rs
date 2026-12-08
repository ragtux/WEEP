//! Cargo's side of [`crate::build`] (M12): a `cargo metadata` workspace as
//! a [`Project`]. Its tree is what the Cargo tool always drew: a package
//! (name, version), under it its targets by kind (what each runs, debugs
//! and tests) and a "Features" group whose rows are check boxes; the
//! choices are a [`FeatureState`] in its own JSON, written for
//! rust-analyzer into `rust-analyzer.cargo.features` and
//! `rust-analyzer.cargo.noDefaultFeatures`. Coverage is the report of
//! [`crate::coverage`] as per-line hits.

use crate::build::{
    Action, ActionKind, Check, Choices, Coverage, Coverer, FileHits, Icon, Launch, LineHits,
    Loaded, Node, Preset, Project, Setting, Words,
};
use crate::coverage::{self, LineStatus};
use crate::features::{self, resolve, FeatureRow, FeatureState};
use crate::metadata::{self, Package, Target, TargetKind, Workspace};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Fleet's keys for rust-analyzer's features.
pub const FEATURES_KEY: &str = "rust-analyzer.cargo.features";
pub const NO_DEFAULT_KEY: &str = "rust-analyzer.cargo.noDefaultFeatures";

/// What the tool says for cargo (WEEP's own words, as M9 wrote them).
pub const WORDS: Words = Words {
    name: "Cargo",
    icon: "weep/cargo",
    glyph: "◆",
    units: "Packages",
    options: "Features",
    empty: "Open a folder with a Cargo.toml to see its packages, targets and features",
    failed: "cargo metadata failed",
    loading: "Reading the workspace…",
    refused: "Feature not changed",
};

pub const PRESETS: &[Preset] = &[
    Preset {
        id: "all",
        label: "Enable All Features",
    },
    Preset {
        id: "no-default",
        label: "Disable Default Features",
    },
    Preset {
        id: "reset",
        label: "Reset Features to Cargo's Defaults",
    },
];

/// [`crate::BuildTool::load`] for cargo: `cargo metadata` where `dir` is.
pub fn load(dir: &Path) -> Loaded {
    let ws = metadata::load_blocking(dir)?;
    Ok(Arc::new(CargoProject(ws)))
}

/// A cargo workspace as a project.
#[derive(Clone, Debug, PartialEq)]
pub struct CargoProject(pub Workspace);

/// A target kind's icon.
pub fn icon(kind: TargetKind) -> Icon {
    match kind {
        TargetKind::Lib => Icon::Library,
        TargetKind::ProcMacro => Icon::Macro,
        TargetKind::Bin => Icon::Program,
        TargetKind::Example => Icon::Example,
        TargetKind::Test => Icon::Test,
        TargetKind::Bench => Icon::Bench,
        TargetKind::BuildScript => Icon::BuildStep,
    }
}

/// Whether a target's row runs something (a build script's does not).
pub fn runs(kind: TargetKind) -> bool {
    kind != TargetKind::BuildScript
}

/// Whether the target debugs as it runs (one executable that is what runs).
pub fn debugs(kind: TargetKind) -> bool {
    matches!(
        kind,
        TargetKind::Bin | TargetKind::Example | TargetKind::Test
    )
}

/// A feature row's note: why a locked feature is on, else what it enables.
pub fn feature_note(row: &FeatureRow) -> String {
    if row.enabled && !row.can_toggle {
        let why: Vec<_> = row
            .why
            .iter()
            .filter(|w| **w != features::Why::Chosen)
            .cloned()
            .collect();
        features::describe(&why)
    } else {
        row.enables.join(", ")
    }
}

fn package_id(package: &str) -> String {
    format!("p/{package}")
}

fn target_id(package: &str, target: &Target) -> String {
    format!("t/{package}/{}/{}", target.kind.label(), target.name)
}

fn features_id(package: &str) -> String {
    format!("f/{package}")
}

fn feature_id(package: &str, feature: &str) -> String {
    format!("f/{package}/{feature}")
}

impl CargoProject {
    fn target_node(&self, p: &Package, t: &Target) -> Node {
        let mut note = t.kind.label().to_string();
        if !t.required_features.is_empty() {
            note = format!("{note}, needs {}", t.required_features.join(", "));
        }
        let name = &t.name;
        let mut actions = Vec::new();
        if runs(t.kind) {
            let verb = match t.kind {
                TargetKind::Lib | TargetKind::ProcMacro => "Build",
                TargetKind::Test => "Test",
                TargetKind::Bench => "Bench",
                _ => "Run",
            };
            actions.push(Action {
                id: "run",
                kind: ActionKind::Run,
                label: format!("{verb} '{name}'"),
            });
        }
        if debugs(t.kind) {
            actions.push(Action {
                id: "debug",
                kind: ActionKind::Debug,
                label: format!("Debug '{name}'"),
            });
        }
        let unit_tests = t.test
            && matches!(
                t.kind,
                TargetKind::Lib | TargetKind::ProcMacro | TargetKind::Bin
            );
        if unit_tests {
            actions.push(Action {
                id: "test",
                kind: ActionKind::Run,
                label: "Run Unit Tests".into(),
            });
        }
        let rel = t.src_path.strip_prefix(&self.0.root).unwrap_or(&t.src_path);
        Node {
            id: target_id(&p.name, t),
            label: name.clone(),
            note,
            icon: Some(icon(t.kind)),
            tip: Some(rel.display().to_string()),
            file: Some(t.src_path.clone()),
            actions,
            check: None,
            children: Vec::new(),
        }
    }

    /// The target a node id names.
    fn target(&self, node: &str) -> Option<(&Package, &Target)> {
        let mut parts = node.strip_prefix("t/")?.splitn(3, '/');
        let (package, kind, name) = (parts.next()?, parts.next()?, parts.next()?);
        let p = self.0.package(package)?;
        let t = p
            .targets
            .iter()
            .find(|t| t.kind.label() == kind && t.name == name)?;
        Some((p, t))
    }
}

impl Project for CargoProject {
    fn root(&self) -> &Path {
        &self.0.root
    }

    fn covers(&self, manifest: &Path) -> bool {
        manifest == self.0.root.join("Cargo.toml")
            || self.0.packages.iter().any(|p| p.manifest_path == manifest)
    }

    fn output_dir(&self) -> Option<PathBuf> {
        Some(self.0.target_directory.clone())
    }

    /// Each package, under it its targets as the Cargo tool groups them
    /// (by kind, then name) and, where it has features, the group with a
    /// check box per feature, `default` first.
    fn tree(&self, choices: &Choices) -> Vec<Node> {
        let ws = &self.0;
        let state = FeatureState::from_json(choices);
        let resolved = resolve(ws, &state);
        ws.packages
            .iter()
            .map(|p| {
                let mut children: Vec<Node> = p
                    .sorted_targets()
                    .into_iter()
                    .map(|t| self.target_node(p, t))
                    .collect();
                if !p.features.is_empty() {
                    let rows = state.rows(ws, &resolved, &p.name);
                    let on = rows.iter().filter(|r| r.enabled).count();
                    children.push(Node {
                        id: features_id(&p.name),
                        label: "Features".into(),
                        note: format!("{on} of {} on", rows.len()),
                        icon: Some(Icon::Options),
                        children: rows
                            .iter()
                            .map(|row| Node {
                                id: feature_id(&p.name, &row.name),
                                label: row.name.clone(),
                                note: feature_note(row),
                                tip: (!row.enables.is_empty())
                                    .then(|| format!("Enables {}", row.enables.join(", "))),
                                check: Some(Check {
                                    on: row.enabled,
                                    can_toggle: row.can_toggle,
                                }),
                                ..Node::default()
                            })
                            .collect(),
                        ..Node::default()
                    });
                }
                Node {
                    id: package_id(&p.name),
                    label: p.name.clone(),
                    note: p.version.clone(),
                    icon: Some(Icon::Unit),
                    children,
                    ..Node::default()
                }
            })
            .collect()
    }

    /// The settings' keys say the choice; the saved copy adds the
    /// per-package detail while it agrees with them.
    fn choices(&self, setting: &dyn Fn(&str) -> Option<Value>, saved: Option<&Value>) -> Choices {
        let ws = &self.0;
        let features = setting(FEATURES_KEY).unwrap_or(json!([]));
        let no_default = setting(NO_DEFAULT_KEY)
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let said = FeatureState::from_rust_analyzer(ws, &features, no_default);
        let says = said.to_rust_analyzer(ws);
        let mut state = saved
            .map(FeatureState::from_json)
            .filter(|saved| {
                let ra = saved.to_rust_analyzer(ws);
                ra.features_json() == says.features_json()
                    && ra.no_default_features == says.no_default_features
            })
            .unwrap_or(said);
        state.retain_known(ws);
        state.to_json()
    }

    fn retain(&self, choices: &mut Choices) {
        let mut state = FeatureState::from_json(choices);
        state.retain_known(&self.0);
        *choices = state.to_json();
    }

    fn toggle(&self, choices: &mut Choices, node: &str) -> Result<(), String> {
        let (package, feature) = node
            .strip_prefix("f/")
            .and_then(|rest| rest.split_once('/'))
            .ok_or("Nothing to choose here")?;
        let mut state = FeatureState::from_json(choices);
        state.toggle(&self.0, package, feature)?;
        *choices = state.to_json();
        Ok(())
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }

    fn preset(&self, choices: &mut Choices, id: &str) {
        let mut state = FeatureState::from_json(choices);
        match id {
            "all" => state.all_features(&self.0),
            "no-default" => state.no_default_features(&self.0),
            "reset" => state.reset(),
            _ => return,
        }
        *choices = state.to_json();
    }

    /// A target's run with its package's chosen features, as a `cargo`
    /// row.
    fn launch(&self, choices: &Choices, node: &str, action: &str) -> Option<Launch> {
        let (p, t) = self.target(node)?;
        let features = FeatureState::from_json(choices).package_args(&p.name);
        let run = match action {
            "run" | "debug" => self.0.run_target(p, t, &features)?,
            "test" => self.0.test_target(p, t, &features)?,
            _ => return None,
        };
        Some(Launch {
            row: run.row(),
            debug: run.debug,
        })
    }

    fn settings(&self, choices: &Choices) -> Vec<Setting> {
        let ra = FeatureState::from_json(choices).to_rust_analyzer(&self.0);
        vec![
            Setting {
                key: FEATURES_KEY,
                value: ra.features_json(),
                default: json!([]),
            },
            Setting {
                key: NO_DEFAULT_KEY,
                value: Value::Bool(ra.no_default_features),
                default: Value::Bool(false),
            },
        ]
    }

    fn notes(&self, choices: &Choices) -> Vec<String> {
        FeatureState::from_json(choices)
            .to_rust_analyzer(&self.0)
            .caveats
    }
}

/// Cargo's coverage: `cargo llvm-cov`, else rustc's own instrumentation.
pub const COVERER: Coverer = Coverer {
    args: test_args,
    all: ("cargo test --workspace", &["--workspace"]),
    run: cover,
};

/// What follows `cargo test` in a `cargo` row's `cargoArgs`.
fn test_args(row: &Value) -> Option<Vec<String>> {
    let args: Vec<String> = row
        .get("cargoArgs")?
        .as_array()?
        .iter()
        .filter_map(|a| a.as_str().map(str::to_string))
        .collect();
    coverage::test_args(&args)
}

/// By the route the machine's tools offer ([`coverage::detect`]), with the
/// toolchain chosen for the root (M10).
fn cover(root: &Path, output: Option<&Path>, args: &[String]) -> Result<Coverage, String> {
    let tools = coverage::detect(&coverage::Lookup::for_dir(root));
    let target = output
        .map(Path::to_path_buf)
        .unwrap_or_else(|| root.join("target"));
    coverage::run_blocking(&tools, root, &target, args)
        .map(|outcome| hits(&outcome))
        .map_err(|e| e.to_string())
}

/// A run's outcome as per-line hits: 0-based lines, a line with an untaken
/// branch partial.
pub fn hits(outcome: &coverage::Outcome) -> Coverage {
    Coverage {
        files: file_hits(&outcome.report),
        through: match outcome.route {
            coverage::Route::CargoLlvmCov => "cargo llvm-cov",
            coverage::Route::Bare => "-C instrument-coverage",
        }
        .into(),
        tests_failed: outcome.tests_failed.clone(),
    }
}

/// A report's files as per-line hits.
pub fn file_hits(report: &coverage::Report) -> Vec<FileHits> {
    report
        .files
        .iter()
        .map(|f| FileHits {
            path: f.path.clone(),
            lines: f
                .lines
                .iter()
                .filter_map(|(line, hits)| {
                    let row = (*line as usize).checked_sub(1)?;
                    Some(LineHits {
                        line: row,
                        hits: *hits,
                        partial: f.row_status(row)? == LineStatus::Partial,
                    })
                })
                .collect(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::find;

    /// A workspace of two packages, as `cargo metadata` describes one.
    fn project() -> CargoProject {
        let json = r#"{"packages":[
            {"id":"a","name":"app","version":"0.1.0","manifest_path":"/w/app/Cargo.toml",
             "targets":[{"name":"app","kind":["bin"],"src_path":"/w/app/src/main.rs"},
                        {"name":"it","kind":["test"],"src_path":"/w/app/tests/it.rs"},
                        {"name":"app","kind":["lib"],"src_path":"/w/app/src/lib.rs"}],
             "features":{},"dependencies":[
               {"name":"core","path":"/w/core","kind":null,"uses_default_features":false}]},
            {"id":"c","name":"core","version":"0.2.0","manifest_path":"/w/core/Cargo.toml",
             "targets":[{"name":"core","kind":["lib"],"src_path":"/w/core/src/lib.rs"},
                        {"name":"build-script-build","kind":["custom-build"],"src_path":"/w/core/build.rs"}],
             "features":{"default":["fancy"],"fancy":[],"extra":["fancy"]},"dependencies":[]}],
          "workspace_members":["a","c"],"workspace_root":"/w","target_directory":"/w/target"}"#;
        CargoProject(metadata::parse(json).unwrap())
    }

    #[test]
    fn packages_hold_their_targets_and_features() {
        let p = project();
        let tree = p.tree(&Value::Null);
        let tops: Vec<(&str, &str)> = tree
            .iter()
            .map(|n| (n.label.as_str(), n.note.as_str()))
            .collect();
        assert_eq!(tops, [("app", "0.1.0"), ("core", "0.2.0")]);
        // app: lib before bin before test, as the tool groups kinds; no
        // features group for a package without features.
        let app: Vec<(&str, &str, Option<Icon>)> = tree[0]
            .children
            .iter()
            .map(|n| (n.label.as_str(), n.note.as_str(), n.icon))
            .collect();
        assert_eq!(
            app,
            [
                ("app", "lib", Some(Icon::Library)),
                ("app", "bin", Some(Icon::Program)),
                ("it", "test", Some(Icon::Test)),
            ]
        );
        // core: its features group counts what is on; a check box per
        // feature, `default` first, `fancy` locked by it.
        let group = tree[1].children.last().unwrap();
        assert_eq!(
            (group.label.as_str(), group.note.as_str(), group.icon),
            ("Features", "2 of 3 on", Some(Icon::Options))
        );
        let features: Vec<(&str, &str, Check)> = group
            .children
            .iter()
            .map(|n| (n.label.as_str(), n.note.as_str(), n.check.unwrap()))
            .collect();
        let check = |on, can_toggle| Check { on, can_toggle };
        assert_eq!(
            features,
            [
                ("default", "fancy", check(true, true)),
                ("extra", "fancy", check(false, true)),
                ("fancy", "listed by default", check(true, false)),
            ]
        );
        assert_eq!(group.children[0].tip.as_deref(), Some("Enables fancy"));
        assert_eq!(group.children[2].tip, None);
    }

    #[test]
    fn a_target_says_what_it_starts() {
        let p = project();
        let tree = p.tree(&Value::Null);
        let labels = |id: &str| -> Vec<String> {
            let node = find(&tree, id).unwrap();
            node.actions.iter().map(|a| a.label.clone()).collect()
        };
        assert_eq!(
            labels("t/app/bin/app"),
            ["Run 'app'", "Debug 'app'", "Run Unit Tests"]
        );
        assert_eq!(labels("t/app/lib/app"), ["Build 'app'", "Run Unit Tests"]);
        assert_eq!(labels("t/app/test/it"), ["Test 'it'", "Debug 'it'"]);
        assert!(labels("t/core/build script/build-script-build").is_empty());
        let bin = find(&tree, "t/app/bin/app").unwrap();
        assert_eq!(bin.tip.as_deref(), Some("app/src/main.rs"));
        assert_eq!(bin.file.as_deref(), Some(Path::new("/w/app/src/main.rs")));
        assert!(runs(TargetKind::Lib) && !runs(TargetKind::BuildScript));
        assert!(debugs(TargetKind::Test) && !debugs(TargetKind::Bench));

        let run = p.launch(&Value::Null, "t/app/bin/app", "run").unwrap();
        assert_eq!(run.row["type"], "cargo");
        assert_eq!(run.row["name"], "run app");
        assert_eq!(
            run.row["cargoArgs"],
            json!(["run", "--package", "app", "--bin", "app"])
        );
        assert!(run.debug);
        let test = p.launch(&Value::Null, "t/app/lib/app", "test").unwrap();
        assert_eq!(
            test.row["cargoArgs"],
            json!(["test", "--package", "app", "--lib"])
        );
        let build = p.launch(&Value::Null, "t/app/lib/app", "run").unwrap();
        assert!(!build.debug);
        assert!(p.launch(&Value::Null, "t/app/bin/nope", "run").is_none());
        assert!(p.launch(&Value::Null, "p/app", "run").is_none());
        assert!(p
            .launch(
                &Value::Null,
                "t/core/build script/build-script-build",
                "run"
            )
            .is_none());
    }

    #[test]
    fn check_boxes_change_the_choices_and_the_servers_keys() {
        let p = project();
        let mut choices = Value::Null;
        // Nothing chosen: the keys at their defaults.
        for s in p.settings(&choices) {
            assert_eq!(s.value, s.default, "{}", s.key);
        }
        p.toggle(&mut choices, "f/core/extra").unwrap();
        assert_eq!(choices, json!({"core": {"features": ["extra"]}}));
        let tree = p.tree(&choices);
        assert!(find(&tree, "f/core/extra").unwrap().check.unwrap().on);
        assert_eq!(find(&tree, "f/core").unwrap().note, "3 of 3 on");
        let keys = p.settings(&choices);
        assert_eq!(keys[0].key, FEATURES_KEY);
        assert_ne!(keys[0].value, keys[0].default);
        // A chosen feature goes with the run.
        let run = p.launch(&choices, "t/core/lib/core", "run").unwrap();
        assert_eq!(
            run.row["cargoArgs"],
            json!(["build", "--package", "core", "--lib", "--features", "extra"])
        );
        // A locked box and a row that is no box are refused.
        assert!(p.toggle(&mut choices, "f/core/fancy").is_err());
        assert!(p.toggle(&mut choices, "t/app/bin/app").is_err());
        // The presets.
        assert_eq!(p.presets().len(), 3);
        p.preset(&mut choices, "no-default");
        assert_eq!(choices["core"]["noDefaultFeatures"], true);
        p.preset(&mut choices, "reset");
        assert_eq!(choices, json!({}));
        p.preset(&mut choices, "all");
        assert_eq!(
            choices["core"]["features"],
            json!(["default", "extra", "fancy"])
        );
        // What the project no longer has goes.
        let mut stale = json!({"gone": {"features": ["x"]}, "core": {"features": ["nope"]}});
        p.retain(&mut stale);
        assert_eq!(stale, json!({}));
    }

    #[test]
    fn the_first_choices_are_the_settings_with_the_saved_detail() {
        let p = project();
        let none = |_: &str| None;
        assert_eq!(p.choices(&none, None), json!({}));
        let extra = |key: &str| (key == FEATURES_KEY).then(|| json!(["extra"]));
        let said = p.choices(&extra, None);
        assert_eq!(said, json!({"core": {"features": ["extra"]}}));
        // A saved copy that says the same as the keys is kept; one that
        // says otherwise loses to them.
        assert_eq!(p.choices(&extra, Some(&said)), said);
        let other = json!({"core": {"noDefaultFeatures": true}});
        assert_eq!(p.choices(&extra, Some(&other)), said);
    }

    #[test]
    fn a_workspace_covers_its_members_manifests() {
        let p = project();
        assert!(p.covers(Path::new("/w/Cargo.toml")));
        assert!(p.covers(Path::new("/w/core/Cargo.toml")));
        assert!(!p.covers(Path::new("/w/fixtures/x/Cargo.toml")));
        assert_eq!(p.root(), Path::new("/w"));
        assert_eq!(p.output_dir().as_deref(), Some(Path::new("/w/target")));
    }

    #[test]
    fn a_report_becomes_per_line_hits() {
        let report = coverage::parse_lcov(
            "SF:/w/src/lib.rs\nDA:1,3\nDA:2,0\nDA:4,1\nBRDA:4,0,0,1\nBRDA:4,0,1,0\nend_of_record\n",
        );
        let outcome = coverage::Outcome {
            report,
            route: coverage::Route::Bare,
            tests_failed: None,
        };
        let c = hits(&outcome);
        assert_eq!(c.through, "-C instrument-coverage");
        assert_eq!(c.files[0].path, Path::new("/w/src/lib.rs"));
        let lines: Vec<(usize, u64, bool)> = c.files[0]
            .lines
            .iter()
            .map(|l| (l.line, l.hits, l.partial))
            .collect();
        assert_eq!(lines, [(0, 3, false), (1, 0, false), (3, 1, true)]);
        // A `cargo` row that tests passes on what follows `test`.
        let row = json!({"type": "cargo", "cargoArgs": ["test", "-p", "x"]});
        assert_eq!(
            (COVERER.args)(&row),
            Some(vec!["-p".to_string(), "x".to_string()])
        );
        assert_eq!((COVERER.args)(&json!({"cargoArgs": ["run"]})), None);
        assert_eq!((COVERER.args)(&json!({"program": "x"})), None);
    }
}
