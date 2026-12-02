//! The features chosen per package, what they switch on, and how the
//! choice reaches rust-analyzer.
//!
//! The state is a choice per member package: whether its default features
//! are on and which features were ticked. Everything else is derived by
//! [`resolve`], with cargo's rules: a feature turns on the features it
//! lists, `dep:x` turns on an optional dependency, `x/f` turns on dependency
//! `x` and its feature `f`, `x?/f` only `f` and only if `x` is on for
//! another reason; a dependency on another member turns on its default
//! features (unless `default-features = false`) and the features it lists.
//! Members are unified as in a whole-workspace build (resolver 2: normal
//! and dev dependencies together, build dependencies not).
//!
//! rust-analyzer takes one feature list for the whole workspace
//! (`rust-analyzer.cargo.features`, `rust-analyzer.cargo.noDefaultFeatures`,
//! Fleet's keys). Its check runs `cargo check --workspace` with them, where
//! `package/feature` names one package's feature; but its runnables keep
//! only the plain names a package has, so a qualified name never reaches a
//! run icon's command. [`FeatureState::to_rust_analyzer`] writes a plain
//! name whenever it means exactly the chosen packages, a qualified one
//! otherwise, and says in `caveats` which run icons then differ from the
//! choice.

use crate::metadata::{Dependency, DependencyKind, Package, Workspace};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// The user's choice for one package; the default is cargo's.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Choice {
    pub no_default_features: bool,
    pub chosen: BTreeSet<String>,
}

impl Choice {
    fn is_default(&self) -> bool {
        !self.no_default_features && self.chosen.is_empty()
    }
}

/// The choices of every package, by package name; a package not in it
/// has cargo's defaults.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FeatureState {
    choices: BTreeMap<String, Choice>,
}

/// Why a feature is on.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Why {
    /// Ticked.
    Chosen,
    /// It is `default`, and default features are on.
    Default,
    /// Another feature of the package lists it.
    ByFeature(String),
    /// Another member depends on this package with it (or with default
    /// features); `feature` is the dependent's feature that turned the
    /// dependency or the feature on, `None` for a plain dependency.
    ByDependent {
        package: String,
        feature: Option<String>,
    },
}

/// What a package's checkbox shows and allows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeatureRow {
    pub name: String,
    /// What it lists (`fancy`, `dep:derive`, `core/extra`).
    pub enables: Vec<String>,
    pub enabled: bool,
    pub why: Vec<Why>,
    /// Whether a click changes it: off, ticked alone, or `default` with
    /// nothing but the package's own choice behind it.
    pub can_toggle: bool,
}

/// Every package's features as they come out of a state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Resolved {
    /// Package name -> feature -> why it is on (only features that are on).
    pub enabled: BTreeMap<String, BTreeMap<String, BTreeSet<Why>>>,
    /// Package name -> keys of the optional dependencies switched on.
    pub optional_dependencies: BTreeMap<String, BTreeSet<String>>,
}

impl Resolved {
    pub fn is_enabled(&self, package: &str, feature: &str) -> bool {
        self.why(package, feature).is_some()
    }

    pub fn why(&self, package: &str, feature: &str) -> Option<&BTreeSet<Why>> {
        self.enabled.get(package)?.get(feature)
    }

    /// The package's features that are on, sorted.
    pub fn features_of(&self, package: &str) -> Vec<&str> {
        self.enabled
            .get(package)
            .map(|m| m.keys().map(String::as_str).collect())
            .unwrap_or_default()
    }
}

struct Resolver<'a> {
    ws: &'a Workspace,
    out: Resolved,
    changed: bool,
}

impl<'a> Resolver<'a> {
    fn add(&mut self, package: &Package, feature: &str, why: Why) {
        if !package.features.contains_key(feature) {
            return;
        }
        let set = self
            .out
            .enabled
            .entry(package.name.clone())
            .or_default()
            .entry(feature.to_string())
            .or_default();
        if set.insert(why) {
            self.changed = true;
        }
    }

    fn dependency_on(&self, package: &Package, key: &str) -> Vec<&'a Dependency> {
        let ws = self.ws;
        ws.package(&package.name)
            .map(|p| {
                p.dependencies
                    .iter()
                    .filter(|d| d.key() == key && d.kind != DependencyKind::Build)
                    .collect()
            })
            .unwrap_or_default()
    }

    fn dependency_active(&self, package: &Package, key: &str) -> bool {
        self.dependency_on(package, key).iter().any(|d| !d.optional)
            || self
                .out
                .optional_dependencies
                .get(&package.name)
                .is_some_and(|s| s.contains(key))
    }

    fn activate(&mut self, package: &Package, key: &str) {
        if self.dependency_on(package, key).iter().any(|d| d.optional)
            && self
                .out
                .optional_dependencies
                .entry(package.name.clone())
                .or_default()
                .insert(key.to_string())
        {
            self.changed = true;
        }
    }

    /// `feature` of the member `key` names, from `package`.
    fn add_to_member(&mut self, package: &Package, key: &str, feature: &str, via: &str) {
        let ws = self.ws;
        for dep in self.dependency_on(package, key) {
            if let Some(member) = ws.member_of(dep) {
                let why = Why::ByDependent {
                    package: package.name.clone(),
                    feature: Some(via.to_string()),
                };
                self.add(member, feature, why);
            }
        }
    }

    fn pass(&mut self, state: &FeatureState) {
        let ws = self.ws;
        for p in &ws.packages {
            let choice = state.choice(&p.name);
            if !choice.no_default_features {
                self.add(p, "default", Why::Default);
            }
            for f in &choice.chosen {
                self.add(p, f, Why::Chosen);
            }
            // Dependencies on members that are on: their default features
            // and the features they list.
            for dep in &p.dependencies {
                if dep.kind == DependencyKind::Build {
                    continue;
                }
                let Some(member) = ws.member_of(dep) else {
                    continue;
                };
                let active = !dep.optional
                    || self
                        .out
                        .optional_dependencies
                        .get(&p.name)
                        .is_some_and(|s| s.contains(dep.key()));
                if !active {
                    continue;
                }
                let feature = if dep.optional {
                    self.activating_feature(p, dep.key())
                } else {
                    None
                };
                let why = Why::ByDependent {
                    package: p.name.clone(),
                    feature,
                };
                if dep.uses_default_features {
                    self.add(member, "default", why.clone());
                }
                for f in &dep.features {
                    self.add(member, f, why.clone());
                }
            }
            let on: Vec<String> = self
                .out
                .enabled
                .get(&p.name)
                .map(|m| m.keys().cloned().collect())
                .unwrap_or_default();
            for f in on {
                for entry in p.features.get(&f).into_iter().flatten() {
                    if let Some(key) = entry.strip_prefix("dep:") {
                        self.activate(p, key);
                    } else if let Some((key, feature)) = entry.split_once('/') {
                        if let Some(key) = key.strip_suffix('?') {
                            if self.dependency_active(p, key) {
                                self.add_to_member(p, key, feature, &f);
                            }
                        } else {
                            self.activate(p, key);
                            // `x/f` also turns on the implicit feature `x`.
                            if p.features.get(key) == Some(&vec![format!("dep:{key}")]) {
                                self.add(p, key, Why::ByFeature(f.clone()));
                            }
                            self.add_to_member(p, key, feature, &f);
                        }
                    } else {
                        self.add(p, entry, Why::ByFeature(f.clone()));
                    }
                }
            }
        }
    }

    /// The first feature (by name) of `package` that is on and lists the
    /// optional dependency `key`.
    fn activating_feature(&self, package: &Package, key: &str) -> Option<String> {
        let on = self.out.enabled.get(&package.name)?;
        on.keys()
            .find(|f| {
                package.features.get(*f).is_some_and(|entries| {
                    entries.iter().any(|e| {
                        e.strip_prefix("dep:") == Some(key)
                            || e.split_once('/').is_some_and(|(k, _)| k == key)
                    })
                })
            })
            .cloned()
    }
}

/// The features `state` turns on in `ws`.
pub fn resolve(ws: &Workspace, state: &FeatureState) -> Resolved {
    let mut r = Resolver {
        ws,
        out: Resolved::default(),
        changed: true,
    };
    // Each pass only adds; the sets are finite.
    while r.changed {
        r.changed = false;
        r.pass(state);
    }
    r.out
}

/// What rust-analyzer's two settings take.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CargoFeatures {
    /// `"all"`.
    All,
    /// A list of names, plain or `package/feature`.
    Selected(Vec<String>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RustAnalyzerFeatures {
    /// `rust-analyzer.cargo.features`.
    pub features: CargoFeatures,
    /// `rust-analyzer.cargo.noDefaultFeatures`.
    pub no_default_features: bool,
    /// Where rust-analyzer's run icons will not build what the choice says
    /// (a qualified name, which they drop), one sentence each.
    pub caveats: Vec<String>,
}

impl RustAnalyzerFeatures {
    /// rust-analyzer's own defaults: the settings can be left out.
    pub fn is_default(&self) -> bool {
        self.features == CargoFeatures::Selected(Vec::new()) && !self.no_default_features
    }

    /// `rust-analyzer.cargo.features` as JSON.
    pub fn features_json(&self) -> Value {
        match &self.features {
            CargoFeatures::All => Value::String("all".into()),
            CargoFeatures::Selected(list) => {
                Value::Array(list.iter().cloned().map(Value::String).collect())
            }
        }
    }
}

impl FeatureState {
    /// The choice for `package` (cargo's defaults when there is none).
    pub fn choice(&self, package: &str) -> Choice {
        self.choices.get(package).cloned().unwrap_or_default()
    }

    /// Whether nothing differs from cargo's defaults.
    pub fn is_default(&self) -> bool {
        self.choices.values().all(Choice::is_default)
    }

    fn set(&mut self, package: &str, choice: Choice) {
        if choice.is_default() {
            self.choices.remove(package);
        } else {
            self.choices.insert(package.to_string(), choice);
        }
    }

    /// Forgets choices for packages or features `ws` no longer has.
    pub fn retain_known(&mut self, ws: &Workspace) {
        let mut choices = std::mem::take(&mut self.choices);
        choices.retain(|name, _| ws.package(name).is_some());
        for (name, mut choice) in choices {
            let p = ws.package(&name).expect("retained");
            choice.chosen.retain(|f| p.features.contains_key(f));
            self.set(&name, choice);
        }
    }

    /// The rows of `package`'s feature list: `default` first, then by name.
    pub fn rows(&self, ws: &Workspace, resolved: &Resolved, package: &str) -> Vec<FeatureRow> {
        let Some(p) = ws.package(package) else {
            return Vec::new();
        };
        let mut names: Vec<&String> = p.features.keys().collect();
        names.sort_by_key(|n| (n.as_str() != "default", n.as_str()));
        names
            .into_iter()
            .map(|name| {
                let why: Vec<Why> = resolved
                    .why(package, name)
                    .map(|s| s.iter().cloned().collect())
                    .unwrap_or_default();
                let own = if name == "default" {
                    Why::Default
                } else {
                    Why::Chosen
                };
                FeatureRow {
                    name: name.clone(),
                    enables: p.features[name].clone(),
                    enabled: !why.is_empty(),
                    can_toggle: why.iter().all(|w| *w == own),
                    why,
                }
            })
            .collect()
    }

    /// A click on `feature` of `package`: ticks it, unticks it, or (for
    /// `default`) switches the package's default features. Refused, with
    /// the reason, when something else keeps it on.
    pub fn toggle(&mut self, ws: &Workspace, package: &str, feature: &str) -> Result<(), String> {
        let p = ws
            .package(package)
            .ok_or_else(|| format!("no package {package} in the workspace"))?;
        if !p.features.contains_key(feature) {
            return Err(format!("{package} has no feature {feature}"));
        }
        let resolved = resolve(ws, self);
        let row = self
            .rows(ws, &resolved, package)
            .into_iter()
            .find(|r| r.name == feature)
            .expect("a feature of the package");
        if !row.can_toggle {
            return Err(format!("{feature} is on: {}", describe(&row.why)));
        }
        let mut choice = self.choice(package);
        if feature == "default" {
            choice.no_default_features = !choice.no_default_features;
        } else if !choice.chosen.remove(feature) {
            choice.chosen.insert(feature.to_string());
        }
        self.set(package, choice);
        Ok(())
    }

    /// The state as WEEP keeps it per workspace (`layout.json`): only the
    /// packages that differ from cargo's defaults,
    /// `{"core": {"noDefaultFeatures": true, "features": ["extra"]}}`.
    pub fn to_json(&self) -> Value {
        let map = self
            .choices
            .iter()
            .map(|(name, c)| {
                let mut o = serde_json::Map::new();
                if c.no_default_features {
                    o.insert("noDefaultFeatures".into(), Value::Bool(true));
                }
                if !c.chosen.is_empty() {
                    let list = c.chosen.iter().cloned().map(Value::String).collect();
                    o.insert("features".into(), Value::Array(list));
                }
                (name.clone(), Value::Object(o))
            })
            .collect();
        Value::Object(map)
    }

    /// [`FeatureState::to_json`] read back; what does not parse is left out.
    pub fn from_json(value: &Value) -> FeatureState {
        let mut state = FeatureState::default();
        for (name, c) in value.as_object().into_iter().flatten() {
            let choice = Choice {
                no_default_features: c
                    .get("noDefaultFeatures")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                chosen: c
                    .get("features")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|f| f.as_str().map(str::to_string))
                    .collect(),
            };
            state.set(name, choice);
        }
        state
    }

    /// `--all-features` for every package.
    pub fn all_features(&mut self, ws: &Workspace) {
        for p in &ws.packages {
            let choice = Choice {
                no_default_features: false,
                chosen: p.features.keys().cloned().collect(),
            };
            self.set(&p.name, choice);
        }
    }

    /// `--no-default-features` for every package; ticked ones stay.
    pub fn no_default_features(&mut self, ws: &Workspace) {
        for p in &ws.packages {
            let mut choice = self.choice(&p.name);
            choice.no_default_features = true;
            self.set(&p.name, choice);
        }
    }

    /// Back to cargo's defaults.
    pub fn reset(&mut self) {
        self.choices.clear();
    }

    /// The flags of a command on one package (`--package p`):
    /// `--no-default-features`, `--features a,b`.
    pub fn package_args(&self, package: &str) -> Vec<String> {
        let choice = self.choice(package);
        let mut args = Vec::new();
        if choice.no_default_features {
            args.push("--no-default-features".to_string());
        }
        if !choice.chosen.is_empty() {
            args.push("--features".to_string());
            args.push(choice.chosen.iter().cloned().collect::<Vec<_>>().join(","));
        }
        args
    }

    /// The flags of a command on the whole workspace (`--workspace`), the
    /// state exactly: `--all-features`, or `package/feature` names.
    pub fn workspace_args(&self, ws: &Workspace) -> Vec<String> {
        if self.is_default() {
            return Vec::new();
        }
        if all_on(ws, &resolve(ws, self)) {
            return vec!["--all-features".into()];
        }
        let no_default = self.choices.values().any(|c| c.no_default_features);
        let mut names = Vec::new();
        for p in &ws.packages {
            for f in self.roots(p, no_default) {
                names.push(format!("{}/{f}", p.name));
            }
        }
        let mut args = Vec::new();
        if no_default {
            args.push("--no-default-features".to_string());
        }
        if !names.is_empty() {
            args.push("--features".into());
            args.push(names.join(","));
        }
        args
    }

    /// What `package` asks for when every package's defaults are off
    /// unless named: its ticked features, and `default` if it keeps it.
    fn roots(&self, p: &Package, no_default: bool) -> Vec<String> {
        let choice = self.choice(&p.name);
        let mut roots: Vec<String> = Vec::new();
        if no_default && !choice.no_default_features && p.features.contains_key("default") {
            roots.push("default".into());
        }
        roots.extend(choice.chosen.iter().cloned());
        roots
    }

    /// The settings rust-analyzer takes for this state (see the module).
    pub fn to_rust_analyzer(&self, ws: &Workspace) -> RustAnalyzerFeatures {
        if self.is_default() {
            return RustAnalyzerFeatures {
                features: CargoFeatures::Selected(Vec::new()),
                no_default_features: false,
                caveats: Vec::new(),
            };
        }
        if all_on(ws, &resolve(ws, self)) {
            return RustAnalyzerFeatures {
                features: CargoFeatures::All,
                no_default_features: false,
                caveats: Vec::new(),
            };
        }
        let no_default = self.choices.values().any(|c| c.no_default_features);
        // Feature name -> the packages that want it, in workspace order.
        let mut wanted: BTreeMap<String, Vec<&str>> = BTreeMap::new();
        for p in &ws.packages {
            for f in self.roots(p, no_default) {
                wanted.entry(f).or_default().push(&p.name);
            }
        }
        let mut names = Vec::new();
        let mut caveats = Vec::new();
        for (feature, packages) in &wanted {
            let having: Vec<&str> = ws
                .packages
                .iter()
                .filter(|p| p.features.contains_key(feature))
                .map(|p| p.name.as_str())
                .collect();
            if having == *packages {
                names.push(feature.clone());
                continue;
            }
            for p in packages {
                names.push(format!("{p}/{feature}"));
                caveats.push(format!(
                    "rust-analyzer's run icons in {p} build without its feature {feature}"
                ));
            }
        }
        names.sort();
        RustAnalyzerFeatures {
            features: CargoFeatures::Selected(names),
            no_default_features: no_default,
            caveats,
        }
    }

    /// The state rust-analyzer's two settings describe: `"all"`, or a list
    /// where a plain name ticks the feature in every package that has it
    /// (as `cargo --workspace --features` does) and `package/feature` in
    /// that package only; with `noDefaultFeatures` every package's
    /// defaults are off but where `package/default` (or `default`) is named.
    pub fn from_rust_analyzer(ws: &Workspace, features: &Value, no_default: bool) -> FeatureState {
        let mut state = FeatureState::default();
        if features.as_str() == Some("all") {
            state.all_features(ws);
            return state;
        }
        let mut choices: BTreeMap<String, Choice> = ws
            .packages
            .iter()
            .map(|p| {
                let choice = Choice {
                    no_default_features: no_default,
                    chosen: BTreeSet::new(),
                };
                (p.name.clone(), choice)
            })
            .collect();
        let mut tick = |p: &Package, f: &str| {
            let choice = choices.get_mut(&p.name).expect("every member");
            if f == "default" {
                choice.no_default_features = false;
            } else if p.features.contains_key(f) {
                choice.chosen.insert(f.to_string());
            }
        };
        let names = features.as_array().into_iter().flatten();
        for name in names.filter_map(Value::as_str) {
            // `cargo` takes a space- or comma-separated list in each word.
            for name in name.split([',', ' ']).filter(|n| !n.is_empty()) {
                match name.split_once('/') {
                    Some((package, f)) => {
                        if let Some(p) = ws.package(package) {
                            tick(p, f);
                        }
                    }
                    None => {
                        for p in &ws.packages {
                            if p.features.contains_key(name) {
                                tick(p, name);
                            }
                        }
                    }
                }
            }
        }
        for (name, choice) in choices {
            state.set(&name, choice);
        }
        state
    }
}

/// Whether every feature of every member is on.
fn all_on(ws: &Workspace, resolved: &Resolved) -> bool {
    ws.packages
        .iter()
        .all(|p| p.features.keys().all(|f| resolved.is_enabled(&p.name, f)))
}

/// The reasons as a sentence: "default features", "listed by extra",
/// "app depends on it".
pub fn describe(why: &[Why]) -> String {
    let parts: Vec<String> = why
        .iter()
        .map(|w| match w {
            Why::Chosen => "ticked".to_string(),
            Why::Default => "default features are on".to_string(),
            Why::ByFeature(f) => format!("listed by {f}"),
            Why::ByDependent {
                package,
                feature: None,
            } => format!("{package} depends on it"),
            Why::ByDependent {
                package,
                feature: Some(f),
            } => format!("{package}'s {f} asks for it"),
        })
        .collect();
    parts.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_state_round_trips_through_json() {
        let mut state = FeatureState::default();
        let choice = Choice {
            no_default_features: true,
            chosen: ["extra".to_string(), "fancy".to_string()].into(),
        };
        state.set("core", choice);
        state.set(
            "app",
            Choice {
                no_default_features: false,
                chosen: ["loud".to_string()].into(),
            },
        );
        let json = state.to_json();
        assert_eq!(
            json,
            serde_json::json!({
                "app": {"features": ["loud"]},
                "core": {"noDefaultFeatures": true, "features": ["extra", "fancy"]},
            })
        );
        assert_eq!(FeatureState::from_json(&json), state);
        assert!(FeatureState::from_json(&serde_json::json!({"x": {}})).is_default());
        assert!(FeatureState::from_json(&serde_json::json!(3)).is_default());
        assert_eq!(FeatureState::default().to_json(), serde_json::json!({}));
    }
}
