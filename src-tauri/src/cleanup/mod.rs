//! Cleanup engine (`docs/CLEANUP.md`, `docs/CLEANUP-PRODUCTION-DESIGN.md`).
//!
//! - `policy`: destructive authorization, independent of the scanner.
//! - `plan`: immutable, single-use plans built from candidate ids.
//! - `manager`: plan registry, atomic consumption, executions.
//! - `executor`: per-file revalidation and the only destructive call.
//! - `journal`: durable record written before any deletion.
//! - `port`: the operating-system operations the executor relies on.
//! - `permit`: the right to delete (fixture scope in tests, production scope
//!   bound to one consumed plan).
//! - `production`: production authorization, separate from `policy`. No
//!   category can be executed for real (`ProductionCategory` is empty).
//! - `history`: read-only recovery and history built from the journals.
//!
//! The normal binary can only simulate: deleting needs a `DestructivePermit`.
//! A fixture permit exists only in test builds; a production permit needs a
//! `ProductionCategory`, which has no values.

mod executor;
pub mod history;
pub mod journal;
mod manager;
mod permit;
mod plan;
mod policy;
mod port;
mod production;

#[cfg(test)]
mod fake;
#[cfg(test)]
mod production_tests;
#[cfg(test)]
mod tests;

#[cfg(test)]
pub use executor::{ExecutionMode, ExecutionState};
pub use manager::{CleanupError, CleanupManager, ExecutionStatus};
pub use plan::PlanPreview;
pub use policy::{Authorization, authorization};
pub use port::{
    Access, CleanupPlatform, DeleteError, DestructivePermit, JournalError, Observed, RootFacts,
    RunJournal, TargetRequest,
};
