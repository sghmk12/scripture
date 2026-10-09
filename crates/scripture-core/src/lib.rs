//! The Scripture spec model: parsing, resolution, graph, validation, lock, pending
//! changes, diffs and agent prompts. No network, agent or UI code lives here.
//!
//! Normative behaviour is specified in `scripture/spec-format.md` and
//! `scripture/sync-model.md` of the Scripture repository.

#![cfg_attr(test, allow(clippy::field_reassign_with_default))]

pub mod config;
pub mod diagnostic;
pub mod diff;
pub mod git;
pub mod graph;
pub mod hash;
pub mod lock;
pub mod model;
pub mod parse;
pub mod plan;
pub mod resolve;
pub mod status;
pub mod validate;
pub mod workspace;

pub use config::Config;
pub use diagnostic::{Code, Diagnostic, Severity};
pub use graph::Graph;
pub use hash::Digest;
pub use lock::Lockfile;
pub use model::{Entity, EntityId};
pub use workspace::Workspace;

/// The version of this crate (and of the Scripture release it belongs to).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
