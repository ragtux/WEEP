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
//! - [`help`]: all of it behind one seam (M12): a [`Helper`] per build tool, found by the
//!   build tool's name, cargo's over crates.io the first.
//!
//! Every position is a char offset into the text given, as in `weep-text`.

pub mod complete;
pub mod context;
pub mod help;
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

pub use help::{help, helps, Completion, CratesIo, Help, Helper, Plan};
