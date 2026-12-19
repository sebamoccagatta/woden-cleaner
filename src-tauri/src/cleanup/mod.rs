//! Cleanup engine (`docs/CLEANUP.md`).
//!
//! - `policy`: destructive authorization, independent of the scanner.
//! - `plan`: immutable, single-use plans built from candidate ids.
//! - `manager`: plan registry, atomic consumption, executions.
//! - `executor`: per-file revalidation and the only destructive call.
//! - `journal`: durable record written before any deletion.
//! - `port`: the operating-system operations the executor relies on.
//!
//! Production builds can only simulate: deleting needs a `DestructivePermit`,
//! which only test builds can create.

mod executor;
// The journal is only written by real (fixture) executions, which exist only
// in test builds.
#[cfg_attr(not(test), allow(dead_code))]
mod journal;
mod manager;
mod plan;
mod policy;
mod port;

#[cfg(test)]
mod fake;
#[cfg(test)]
mod tests;

pub use manager::{CleanupError, CleanupManager, ExecutionStatus};
pub use plan::PlanPreview;
pub use policy::{Authorization, authorization};
pub use port::{Access, CleanupPlatform, DeleteError, DestructivePermit, Observed, TargetRequest};
