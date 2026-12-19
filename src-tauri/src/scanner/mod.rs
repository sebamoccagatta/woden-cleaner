//! Read-only scan engine (`docs/ARCHITECTURE.md`, "Flujo de limpieza", steps
//! 1 and 2). It detects and classifies; it never modifies anything.
//!
//! - `categories`: allowlisted roots and eligibility rules per category.
//! - `walker`: handle-based traversal of one root.
//! - `store`: deduplicated, bounded candidate storage with pagination.
//! - `session`: session lifecycle, worker thread, cancellation.
//! - `port`: the operating-system operations the engine relies on.
//!
//! A candidate validated here is *not* authorized for deletion: any future
//! destructive step must revalidate it independently (`docs/SECURITY.md`).

mod categories;
mod models;
mod port;
mod session;
mod store;
mod walker;

#[cfg(test)]
pub mod fake;
#[cfg(test)]
mod tests;

pub use categories::{CategoryId, RootLocation};
#[cfg(test)]
pub use models::RiskLevel;
pub use models::{
    CandidatePage, CandidateQuery, DetectionReason, Eligibility, ScanStatus, ScanSummary,
    safe_bytes,
};
pub use port::{
    DirEntry, FileDetails, FileIdentity, FileTimes, FsError, KnownBase, OpenedDir, OpenedRoot,
    ScanPlatform,
};
pub use session::{Limits, ScanError, ScanManager};
pub use store::Found;
