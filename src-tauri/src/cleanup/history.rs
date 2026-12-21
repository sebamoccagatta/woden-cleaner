//! Read-only recovery and history (`docs/CLEANUP-PRODUCTION-DESIGN.md`,
//! "Recuperación al iniciar").
//!
//! The journal store (`platform::windows::journal_store`) lists the records
//! it can read within global limits, says whether each one is still being
//! written by another instance, and returns the separately stored
//! acknowledgements. This module turns that into summaries:
//!
//! - Status precedence: activity unknown > corrupt > uncertain >
//!   interrupted > failed / cancelled / completed. A held record is never
//!   attributed to another execution: two sharing conflicts cannot identify
//!   who holds them.
//! - Availability (could the bytes be read and inspected?) is reported apart
//!   from the status.
//! - Uncertain operations stay listed whatever the status, also under a
//!   terminal `cancelled` or `failed`.
//! - Only a record whose content was read and inspected can be acknowledged,
//!   so an acknowledgement never covers evidence nobody could see.
//! - Nothing here retries, repairs or deletes anything, and nothing read
//!   here authorizes an operation.

use std::collections::HashSet;

use serde::Serialize;

use super::executor::ExecutionState;
use super::journal::{self, JournalProblem, RejectedItem, UncertainItem};

pub const PAGE_SIZE: usize = 20;
const MIB: u64 = 1024 * 1024;

/// Global limits of the journal folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Directory entries examined while listing.
    pub entries: usize,
    /// Records considered, and the most that may exist to create another.
    pub runs: usize,
    /// Bytes read in total, and the most records may hold to create another.
    pub total_bytes: u64,
    /// Acknowledgements kept.
    pub acknowledgements: usize,
    /// Free space required on the volume before creating or writing a record.
    /// A check, not a reservation.
    pub min_free_bytes: u64,
}

pub const LIMITS: Limits = Limits {
    entries: 1024,
    runs: 512,
    total_bytes: 64 * MIB,
    acknowledgements: 1024,
    min_free_bytes: 16 * MIB,
};

/// Whether a record is still being written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Activity {
    /// No sharing conflict: the record could be opened denying writers, or
    /// failed for another reason.
    Idle,
    /// Held by someone this process cannot identify (sharing conflict).
    Unknown,
}

/// A record as the store found it.
#[derive(Debug, Clone)]
pub struct StoredRun {
    pub plan_id: String,
    pub activity: Activity,
    /// The bytes read, or why they could not be (unreadable, too large,
    /// several names).
    pub content: Result<Vec<u8>, JournalProblem>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum StorageProblem {
    /// The journal folder cannot be opened or validated.
    Unavailable,
    /// As many records as the limit allows.
    TooManyRecords,
    /// The records hold as many bytes as the limit allows.
    StorageFull,
    /// Less free space on the volume than the required margin.
    LowDiskSpace,
}

/// Whether a new execution record could be created safely right now.
/// Destructive operations must not start when it is `false`. Invariant:
/// `recordable == problem.is_none()`; `problem` only describes the storage
/// of execution records. Acknowledgements are reported apart
/// (`AcknowledgementsState`): they never affect what can be recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageState {
    pub recordable: bool,
    pub problem: Option<StorageProblem>,
}

/// Whether the acknowledgement markers were all read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AcknowledgementsState {
    /// Every marker was read, or there is no `acknowledged` folder at all.
    Complete,
    /// The limit was reached: no more acknowledgements can be stored, and
    /// markers beyond it were not read.
    LimitReached,
    /// The folder exists but could not be opened or listed (access denied,
    /// reparse point, sharing conflict...). Runs are shown as not reviewed
    /// and no acknowledgement can be stored.
    Unavailable,
}

/// What the store read.
#[derive(Debug, Clone)]
pub struct Listing {
    pub runs: Vec<StoredRun>,
    pub acknowledged: HashSet<String>,
    pub acknowledgements: AcknowledgementsState,
    /// `false` when a limit stopped the listing or the reading.
    pub complete: bool,
    pub storage: StorageState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RunStatus {
    ActivityUnknown,
    Corrupt,
    Uncertain,
    Interrupted,
    Failed,
    Cancelled,
    Completed,
}

/// Whether the record's bytes were read and inspected, independently of
/// execution state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RecordAvailability {
    /// Read in full and inspected.
    Readable,
    /// Held by someone (sharing conflict): not read.
    Blocked,
    /// Could not be opened or read.
    Unavailable,
    /// Opened, but deliberately not read (several names, too large).
    NotInspected,
}

/// Why a run can or cannot be acknowledged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Acknowledgement {
    Allowed,
    /// Missing, or nothing needs attention.
    NotNeeded,
    /// Needs attention, but its content was not read and inspected.
    NotInspected,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunSummary {
    pub plan_id: String,
    pub status: RunStatus,
    pub availability: RecordAvailability,
    /// State a coherent `finish` recorded, shown next to `status`.
    pub terminal: Option<ExecutionState>,
    pub started_at: Option<u64>,
    pub finished_at: Option<u64>,
    pub files: Option<u32>,
    pub deleted: u32,
    pub skipped: u32,
    pub failed: u32,
    /// Estimates recorded before acting.
    pub estimated_logical_bytes: Option<u64>,
    pub estimated_allocated_bytes: Option<u64>,
    /// Sizes of the files recorded as deleted.
    pub deleted_logical_bytes: u64,
    pub deleted_allocated_bytes: u64,
    /// Volume free space observed before and after.
    pub free_space_before: Option<u64>,
    pub free_space_after: Option<u64>,
    /// Operations whose result is unknown. Never retried.
    pub uncertain: Vec<UncertainItem>,
    /// Files a production run refused before acting, with their cause
    /// (read back from the record, so they survive a restart).
    pub rejections: Vec<RejectedItem>,
    pub problem: Option<JournalProblem>,
    pub needs_attention: bool,
    /// Needs attention and was read and inspected: the only runs that may be
    /// acknowledged. Checked again when the acknowledgement is processed.
    pub acknowledgeable: bool,
    pub acknowledged: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryPage {
    pub runs: Vec<RunSummary>,
    pub page: u32,
    pub page_size: u32,
    pub total: u32,
    /// Runs that need attention and were not acknowledged.
    pub attention: u32,
    pub complete: bool,
    pub storage: StorageState,
    pub acknowledgements: AcknowledgementsState,
}

/// `plan-` followed by 32 lowercase hexadecimal digits: the only names the
/// store reads or acknowledges.
pub fn is_run_id(id: &str) -> bool {
    id.strip_prefix("plan-").is_some_and(|hex| {
        hex.len() == 32
            && hex
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    })
}

/// Summary of one record, with the status precedence of the design.
pub fn classify(run: &StoredRun, acknowledged: bool) -> RunSummary {
    let summary = match &run.content {
        Ok(bytes) => journal::summarize(bytes, &run.plan_id),
        Err(problem) => journal::Summary {
            problem: Some(*problem),
            ..journal::Summary::default()
        },
    };
    let finished = summary.problem.is_none();
    let availability = match (&run.content, run.activity) {
        (Ok(_), _) => RecordAvailability::Readable,
        (Err(_), Activity::Unknown) => RecordAvailability::Blocked,
        (Err(JournalProblem::Unreadable), Activity::Idle) => RecordAvailability::Unavailable,
        (Err(_), Activity::Idle) => RecordAvailability::NotInspected,
    };
    let status = if summary.problem == Some(JournalProblem::Unreadable) {
        RunStatus::ActivityUnknown
    } else if summary
        .problem
        .is_some_and(|problem| !problem.is_interruption())
    {
        RunStatus::Corrupt
    } else if !summary.uncertain.is_empty() {
        RunStatus::Uncertain
    } else if !finished {
        RunStatus::Interrupted
    } else {
        match summary.terminal {
            Some(ExecutionState::Failed) => RunStatus::Failed,
            Some(ExecutionState::Cancelled) => RunStatus::Cancelled,
            Some(ExecutionState::Completed) => RunStatus::Completed,
            None => RunStatus::Corrupt,
        }
    };
    let needs_attention = matches!(
        status,
        RunStatus::ActivityUnknown
            | RunStatus::Corrupt
            | RunStatus::Uncertain
            | RunStatus::Interrupted
    ) || !summary.uncertain.is_empty();
    let acknowledgeable = needs_attention && availability == RecordAvailability::Readable;
    RunSummary {
        plan_id: run.plan_id.clone(),
        status,
        availability,
        terminal: summary.terminal,
        started_at: summary.started_at,
        finished_at: summary.finished_at,
        files: summary.files,
        deleted: summary.deleted,
        skipped: summary.skipped,
        failed: summary.failed,
        estimated_logical_bytes: summary.estimated_logical_bytes,
        estimated_allocated_bytes: summary.estimated_allocated_bytes,
        deleted_logical_bytes: summary.deleted_logical_bytes,
        deleted_allocated_bytes: summary.deleted_allocated_bytes,
        free_space_before: summary.free_space_before,
        free_space_after: summary.free_space_after,
        uncertain: summary.uncertain,
        rejections: summary.rejections,
        problem: summary.problem,
        needs_attention,
        acknowledgeable,
        acknowledged,
    }
}

/// One page, newest first (records without a start time last).
pub fn page(listing: &Listing, page: u32) -> HistoryPage {
    let mut runs: Vec<RunSummary> = listing
        .runs
        .iter()
        .map(|run| classify(run, listing.acknowledged.contains(&run.plan_id)))
        .collect();
    runs.sort_by(|a, b| {
        b.started_at
            .cmp(&a.started_at)
            .then_with(|| a.plan_id.cmp(&b.plan_id))
    });
    let attention = runs
        .iter()
        .filter(|run| run.needs_attention && !run.acknowledged)
        .count();
    let total = runs.len();
    let start = usize::try_from(page)
        .unwrap_or(usize::MAX)
        .saturating_mul(PAGE_SIZE);
    let runs = runs.into_iter().skip(start).take(PAGE_SIZE).collect();
    HistoryPage {
        runs,
        page,
        page_size: PAGE_SIZE as u32,
        total: u32::try_from(total).unwrap_or(u32::MAX),
        attention: u32::try_from(attention).unwrap_or(u32::MAX),
        complete: listing.complete,
        storage: listing.storage,
        acknowledgements: listing.acknowledgements,
    }
}

/// Whether a run may be acknowledged: it exists, needs attention and its
/// content was read and inspected in this listing.
pub fn can_acknowledge(listing: &Listing, plan_id: &str) -> Acknowledgement {
    let Some(run) = listing.runs.iter().find(|run| run.plan_id == plan_id) else {
        return Acknowledgement::NotNeeded;
    };
    let summary = classify(run, false);
    if summary.acknowledgeable {
        Acknowledgement::Allowed
    } else if summary.needs_attention {
        Acknowledgement::NotInspected
    } else {
        Acknowledgement::NotNeeded
    }
}
