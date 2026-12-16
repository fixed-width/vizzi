//! Native adapters for the local codebase workspace.
pub mod admission;
mod analysis_jobs;
mod analysis_workers;
pub mod application;
pub mod cache;
pub mod changes;
pub mod companion;
mod config_table;
mod ecmascript_dependencies;
pub mod editor;
mod editor_bridge;
pub mod engine;
pub mod handoff;
pub mod host;
mod invalidation;
mod java_archive;
mod maintenance;
mod matrix_cache;
mod matrix_evidence;
mod matrix_settings;
pub mod question_search;
pub mod review;
pub mod review_application;
pub mod review_source;
pub mod server;
pub mod source;
pub mod source_spool;
pub mod syntax_cache;
#[doc(hidden)]
pub mod trust;

#[cfg(feature = "qualification")]
pub mod admission_probe;
#[cfg(feature = "qualification")]
pub mod qualification;
#[cfg(feature = "qualification")]
pub mod retention;
#[cfg(feature = "qualification")]
pub mod source_storage_probe;
#[cfg(feature = "qualification")]
pub mod working_set;

#[cfg(feature = "qualification")]
pub mod stream_probe;

#[cfg(feature = "qualification")]
pub mod foreground_maintenance;

#[cfg(feature = "qualification")]
pub mod idle_probe;

pub mod definitions;
/// Captured dependency source, independent of repository snapshots.
pub mod dependency_sources;
/// Bounded per-function Git history independent of live and review publication.
pub mod function_history;
/// Configured language servers selected by captured source language.
pub mod language_servers;
mod lsp;
/// Optional Rust definition adapter over captured source.
pub mod rust_definitions;
mod rust_dependencies;
/// Current-observation structural exploration adapter.
pub mod structural;
