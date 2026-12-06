//! `Cargo.toml` help without gpui (M9, `docs/rust-tools.md`): rust-analyzer does not serve
//! the manifest, so this is WEEP's own.
//!
//! - [`manifest`]: every dependency of a manifest's text, with the char ranges of its name,
//!   version and features, tolerant of a half-typed file.
//! - [`context`]: what the caret is in (a dependency's name, version, feature, key, a header).
//! - [`index`]: the crates.io sparse index's paths and lines, and cargo's local cache of them.
//! - [`registry`]: the HTTP client with its caches; nothing is fetched unless the caller passes
//!   [`Network::On`].
//! - [`versions`]: latest, latest compatible, outdated, candidates, the bump edit.
//! - [`names`]: crate name candidates from cargo's cache and crates.io's search.
//! - [`lockfile`]: the versions `Cargo.lock` resolved.
//! - [`survey`]: the hints and findings an editor shows on a manifest.
//! - [`complete`]: the completion items for a [`Context`].
//!
//! Every position is a char offset into the text given, as in `weep-text`.

pub mod complete;
pub mod context;
pub mod index;
pub mod lockfile;
pub mod manifest;
pub mod names;
pub mod registry;
pub mod survey;
mod toml;
pub mod versions;

pub use context::{context, Context};
pub use index::{CrateInfo, Release};
pub use lockfile::Lockfile;
pub use manifest::{Dependency, Kind, Manifest, Section, Source};
pub use names::{name_candidates, NameCandidate, NameSource};
pub use registry::{Config, Failure, Found, Network, Origin, Registry, SearchHit};
pub use versions::{bump, check, Check, Edit, Problem};

/// Help in a build tool's manifest, by the name the language table gives
/// the build tool (`weep_lang::Language::build_tool`; the manifests' file
/// names are the row's `manifests`). What it works out ([`survey`],
/// [`complete`]) is asked of this crate directly while cargo's is the only
/// one.
#[derive(Clone, Copy, Debug)]
pub struct Help {
    /// The table's name for the build tool.
    pub build_tool: &'static str,
    /// The file beside a manifest, or in a folder above it, that says
    /// which versions were resolved.
    pub lock_file: &'static str,
}

/// The manifest help of the build tool with this name.
pub fn help(build_tool: &str) -> Option<&'static Help> {
    static HELP: [Help; 1] = [Help {
        build_tool: "cargo",
        lock_file: "Cargo.lock",
    }];
    HELP.iter().find(|h| h.build_tool == build_tool)
}

#[cfg(test)]
mod tests {
    #[test]
    fn manifest_help_is_found_by_the_build_tools_name() {
        let cargo = super::help("cargo").unwrap();
        assert_eq!(cargo.lock_file, "Cargo.lock");
        assert!(super::help("npm").is_none());
    }
}
