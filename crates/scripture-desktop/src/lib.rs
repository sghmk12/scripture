//! `scripture-desktop`: a native, read-only viewer for Scripture workspaces.
//!
//! The UX contract lives in `scripture/desktop/ux.md`; each module below implements
//! the component spec whose `code:` path names it.
//!
//! Threads: the UI thread renders from an immutable [`state::Snapshot`]; the loader
//! thread ([`loader`]) builds snapshots and reads old blobs; a watcher thread turns
//! file-system events into debounced reload requests; short-lived threads run
//! `scripture sets` for the Changes view's merge status ([`sets`]). The UI never
//! performs blocking IO.

pub mod app;
pub mod layout;
pub mod links;
pub mod loader;
pub mod nav;
pub mod sets;
pub mod state;
pub mod theme;
pub mod views;

pub use app::{Opener, ScriptureApp, StartOptions};
