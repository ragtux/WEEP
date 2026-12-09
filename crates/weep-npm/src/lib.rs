//! `package.json` for WEEP's common tools, free of gpui (the web pack,
//! `docs/web/package.md`): the second build tool behind
//! `weep_cargo::build` and the second manifest help behind
//! `weep_crates::help`.
//!
//! - [`manifest`]: a `package.json`'s text read tolerantly, with the char
//!   ranges of its scripts and dependencies, and what the caret is in.
//! - [`spec`]: what a dependency's value asks for (a range, a tag,
//!   `workspace:`, an `npm:` alias, something not the registry's).
//! - [`installed`]: the version a package has of a dependency, from
//!   `node_modules` and from the lock file of whichever package manager
//!   wrote one.
//! - [`registry`]: the npm registry's abbreviated metadata with a disk
//!   cache, npm's own cache read only, name search; nothing sent unless
//!   the caller passes `Network::On`.
//! - [`help`]: the hints, findings and completion of a `package.json`,
//!   behind `weep_crates::Helper`.
//! - [`mod@project`]: a `package.json` as a `weep_cargo::build::Project`
//!   (the package, its scripts, its workspaces' packages nested), and the
//!   places in its text that start a script (the gutter's run icons).
//!
//! The package manager of a package and the `npm` row a script starts
//! are `weep_run::node`'s; npm's version ranges are
//! `weep_toolchain::node::range`'s.
//!
//! [`build_tool`] and [`manifest_help`] are how the app finds the two by
//! the name the language table gives (`npm`), beside
//! `weep_cargo::build_tool` and `weep_crates::help`.

pub mod cover;
pub mod help;
pub mod installed;
pub mod manifest;
pub mod project;
pub mod registry;
pub mod spec;

pub use help::NpmHelp;
pub use manifest::{Context, Manifest, Section};
pub use spec::Spec;
pub use weep_toolchain::node::range::{Range, Version};

use weep_cargo::BuildTool;
use weep_crates::Help;

/// npm's kind of project as a build tool of the common tool: a
/// `package.json`'s scripts, with no compiler messages to read; its
/// coverage is the project's test runner's own ([`cover`]).
pub const NPM: BuildTool = BuildTool {
    id: "npm",
    words: project::WORDS,
    load: project::load,
    with_messages: |_| None,
    coverage: Some(cover::COVERER),
    places: Some(project::places),
};

/// The build tools this crate has.
pub fn build_tools() -> &'static [BuildTool] {
    static TOOLS: [BuildTool; 1] = [NPM];
    &TOOLS
}

/// The build tool with this name, of this crate's.
pub fn build_tool(id: &str) -> Option<&'static BuildTool> {
    build_tools().iter().find(|t| t.id == id)
}

/// The manifest help of the build tool with this name, of this crate's.
pub fn manifest_help(build_tool: &str) -> Option<&'static Help> {
    static HELPS: [Help; 1] = [help::HELP];
    HELPS.iter().find(|h| h.build_tool == build_tool)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tables_name_finds_both() {
        let npm = build_tool("npm").unwrap();
        assert_eq!(npm.words.name, "npm");
        assert!(npm.coverage.is_some() && npm.places.is_some());
        assert!((npm.with_messages)(&["run".to_string(), "build".to_string()]).is_none());
        assert!(build_tool("cargo").is_none());
        let help = manifest_help("npm").unwrap();
        assert_eq!(help.cache, "npm-registry");
        assert!(help.triggers.contains(&'"'));
        assert!(manifest_help("cargo").is_none());
        // Beside cargo's, not in its place.
        assert!(weep_cargo::build_tool("npm").is_none());
        assert!(weep_crates::help("npm").is_none());
    }
}
