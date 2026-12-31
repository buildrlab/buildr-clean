//! The engine behind buildr-clean.
//!
//! Every removal in the whole app goes through [`remove`], and [`remove`] refuses any path that
//! [`guard`] does not allow. If you add a feature that deletes something, use them too.

pub mod advice;
pub mod ai;
pub mod api;
pub mod apps;
pub mod docker;
pub mod env;
pub mod finder;
pub mod guard;
pub mod histories;
pub mod measure;
pub mod moves;
pub mod programs;
pub mod remove;
pub mod report;
pub mod rules;
pub mod schedule;
pub mod settings;
pub mod space;
pub mod startup;
pub mod updates;
pub mod worktrees;

pub use env::{Env, Os};

/// Errors are sentences shown to the person using the app, so they are plain strings.
pub type Result<T> = std::result::Result<T, String>;
