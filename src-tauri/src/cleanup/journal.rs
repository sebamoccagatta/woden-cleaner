//! Persistent record of destructive executions (`docs/CLEANUP.md`, "Registro
//! persistente y recuperación").
//!
//! One JSON-lines record per execution. The `begin` record is written and
//! flushed to disk before anything is deleted; each file gets an `intent`
//! record (its position in the plan, candidate id, file name and native
//! identity) before its deletion starts and an `outcome` record after it;
//! `finish` is written last. Only ids, file names, identities, categories,
//! sizes and outcomes are stored: no contents, no full paths, no credentials.
//!
//! Storage lives in `platform::windows::journal_store` (handle-relative,
//! exclusive creation, write-through and flush). This module owns the record
//! format and reads it back: every line is parsed into a typed record and the
//! whole sequence is validated (one `begin` first, for this plan; intents in
//! plan order, each followed by the outcome of that same operation; no
//! duplicates; a `finish` whose counts match the recorded outcomes; nothing
//! after it; every line complete). Anything else is reported with the
//! reason, never as a success. An intent without an outcome is *uncertain*:
//! its result is unknown and nothing retries it. A journal never authorizes
//! anything.

use std::collections::HashSet;
use std::io;

use serde::{Deserialize, Serialize};

use super::executor::{ExecutionMode, ExecutionState, ItemOutcome, Outcome, OutcomeReason};
use super::plan::MAX_ID_LEN;
use super::policy::BlockReason;
use super::production::ProductionBlock;
use crate::scanner::{CategoryId, FileIdentity};

/// Largest record file written or read. 1000 items fit with room to spare.
pub const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;
/// Longest file name accepted in a record, in characters (NTFS allows 255).
const MAX_NAME_CHARS: usize = 255;

/// Native identity as stored: volume serial and the 128-bit file id in hex.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RecordedIdentity {
    pub volume_serial: u64,
    pub file_id: String,
}

impl RecordedIdentity {
    pub fn of(identity: &FileIdentity) -> Self {
        let file_id = identity
            .file_id
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        Self {
            volume_serial: identity.volume_serial,
            file_id,
        }
    }

    fn is_valid(&self) -> bool {
        self.file_id.len() == 32
            && self
                .file_id
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    }
}

#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Record<'a> {
    #[serde(rename_all = "camelCase")]
    Begin {
        plan_id: &'a str,
        scan_session_id: &'a str,
        mode: ExecutionMode,
        started_at: u64,
        files: u32,
        estimated_logical_bytes: u64,
        estimated_allocated_bytes: u64,
    },
    /// Written, and flushed, right before the operation starts.
    #[serde(rename_all = "camelCase")]
    Intent {
        index: u32,
        candidate_id: &'a str,
        name: &'a str,
        identity: RecordedIdentity,
    },
    #[serde(rename_all = "camelCase")]
    Outcome {
        index: u32,
        #[serde(serialize_with = "recorded_outcome")]
        outcome: &'a ItemOutcome,
    },
    /// Production runs only: a file refused before its operation started
    /// (no `intent`), with the specific cause, so it survives a restart.
    /// Absent from older records, which stay valid.
    #[serde(rename_all = "camelCase")]
    Skip {
        index: u32,
        candidate_id: &'a str,
        name: &'a str,
        category: CategoryId,
        reason: OutcomeReason,
        blocked: Option<BlockReason>,
        #[serde(skip_serializing_if = "Option::is_none")]
        production_blocked: Option<ProductionBlock>,
    },
    #[serde(rename_all = "camelCase")]
    Finish {
        state: ExecutionState,
        finished_at: u64,
        deleted: u32,
        skipped: u32,
        failed: u32,
        deleted_logical_bytes: u64,
        deleted_allocated_bytes: u64,
        free_space_before: Option<u64>,
        free_space_after: Option<u64>,
    },
}

/// The outcome exactly as `StoredOutcome` reads it back. The production
/// verdict stays in the in-memory report: the record schema (read with
/// `deny_unknown_fields`) is unchanged, and `reason` already says
/// `productionRejected` when the strict rule refused a file.
fn recorded_outcome<S: serde::Serializer>(
    outcome: &&ItemOutcome,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Recorded<'a> {
        candidate_id: &'a str,
        name: &'a str,
        category: CategoryId,
        outcome: Outcome,
        reason: Option<OutcomeReason>,
        blocked: Option<BlockReason>,
        logical_bytes: u64,
        allocated_bytes: u64,
    }
    Recorded {
        candidate_id: &outcome.candidate_id,
        name: &outcome.name,
        category: outcome.category,
        outcome: outcome.outcome,
        reason: outcome.reason,
        blocked: outcome.blocked,
        logical_bytes: outcome.logical_bytes,
        allocated_bytes: outcome.allocated_bytes,
    }
    .serialize(serializer)
}

/// Where records go. A write error stops the execution before the next
/// deletion: nothing is deleted without a durable record first.
pub trait Journal {
    fn write(&mut self, record: &Record<'_>) -> io::Result<()>;
}

/// One serialized record line, newline included. Used by the record writer,
/// which only real (fixture) executions use today.
#[cfg_attr(not(test), allow(dead_code))]
pub fn encode(record: &Record<'_>) -> io::Result<Vec<u8>> {
    let mut line = serde_json::to_vec(record).map_err(io::Error::other)?;
    line.push(b'\n');
    Ok(line)
}

/// What reading a journal back found wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum JournalProblem {
    /// Every record is valid but `finish` was never written (crash, abort,
    /// power loss, or a record that could not be written).
    Unfinished,
    /// The file could not be read.
    Unreadable,
    /// Larger than any real journal: not parsed.
    TooLarge,
    /// The record file has more than one name (hard link): not trusted.
    Linked,
    /// The last line was cut before its end.
    Truncated,
    /// A line is not valid UTF-8 JSON or does not match any record schema.
    InvalidRecord,
    /// The file holds no bytes at all: nothing can be said about the
    /// execution (it may also be an existing record whose content was lost).
    Empty,
    /// The first record is not `begin`.
    MissingBegin,
    DuplicateBegin,
    /// `begin` names another plan than the file.
    PlanMismatch,
    /// An intent outside the plan or before an earlier one.
    OutOfOrder,
    /// The same operation recorded twice (intent or outcome).
    DuplicateOperation,
    /// An outcome that does not answer the pending intent.
    OutcomeWithoutIntent,
    /// A new intent or `finish` while an operation had no outcome.
    IntentWithoutOutcome,
    /// `finish` totals disagree with the recorded outcomes.
    CountMismatch,
    RecordAfterFinish,
}

impl JournalProblem {
    /// A crash leaves an unfinished record, possibly with its last line cut:
    /// that is an interruption, not corruption.
    pub fn is_interruption(self) -> bool {
        matches!(self, JournalProblem::Unfinished | JournalProblem::Truncated)
    }
}

/// Why an operation's result is unknown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum UncertainReason {
    /// Its intent was durable, no outcome was recorded.
    NoOutcome,
    /// The file was marked, a change showed up and the mark could not be
    /// withdrawn: it may be gone.
    DeleteUncertain,
}

/// An operation whose result is unknown. Never retried.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UncertainItem {
    pub candidate_id: String,
    pub name: String,
    pub identity: Option<RecordedIdentity>,
    pub reason: UncertainReason,
}

/// Everything a journal proves, up to its first problem.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Summary {
    pub started_at: Option<u64>,
    pub finished_at: Option<u64>,
    /// State recorded by a coherent `finish`.
    pub terminal: Option<ExecutionState>,
    pub files: Option<u32>,
    pub estimated_logical_bytes: Option<u64>,
    pub estimated_allocated_bytes: Option<u64>,
    pub intents: u32,
    pub outcomes: u32,
    pub deleted: u32,
    pub skipped: u32,
    pub failed: u32,
    pub deleted_logical_bytes: u64,
    pub deleted_allocated_bytes: u64,
    pub free_space_before: Option<u64>,
    pub free_space_after: Option<u64>,
    pub uncertain: Vec<UncertainItem>,
    /// Files a production run refused before acting, with their cause.
    pub rejections: Vec<RejectedItem>,
    /// `None` only for a complete, consistent journal.
    pub problem: Option<JournalProblem>,
}

/// A file a production run refused before its operation started (`skip`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RejectedItem {
    pub candidate_id: String,
    pub name: String,
    pub reason: OutcomeReason,
    pub blocked: Option<BlockReason>,
    /// The strict rule's cause when `reason` is `productionRejected`.
    pub production_blocked: Option<ProductionBlock>,
}

/// Causes a `skip` may record: refusals that happen before an operation
/// starts. Anything else in a `skip` is a schema error.
fn skippable(reason: OutcomeReason) -> bool {
    !matches!(
        reason,
        OutcomeReason::Cancelled
            | OutcomeReason::JournalUnavailable
            | OutcomeReason::StartExpired
            | OutcomeReason::WorkerUnavailable
            | OutcomeReason::DeleteRefused
            | OutcomeReason::DeleteUncertain
    )
}

/// An execution whose journal does not prove a complete, consistent run.
#[cfg(test)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InterruptedRun {
    pub plan_id: String,
    pub started_at: Option<u64>,
    /// Valid intents read before the problem.
    pub intents: u32,
    /// Valid outcomes read before the problem.
    pub outcomes: u32,
    /// Candidate ids whose operation started and has no outcome: the result
    /// is unknown (the file may or may not be gone). Never retried.
    pub unresolved: Vec<String>,
    pub problem: JournalProblem,
}

/// `None` only when the bytes are a complete, consistent journal of
/// `plan_id`; otherwise what was read and the first problem found.
#[cfg(test)]
pub fn inspect(bytes: &[u8], plan_id: &str) -> Option<InterruptedRun> {
    let summary = summarize(bytes, plan_id);
    let problem = summary.problem?;
    Some(InterruptedRun {
        plan_id: plan_id.to_owned(),
        started_at: summary.started_at,
        intents: summary.intents,
        outcomes: summary.outcomes,
        unresolved: summary
            .uncertain
            .iter()
            .filter(|item| item.reason == UncertainReason::NoOutcome)
            .map(|item| item.candidate_id.clone())
            .collect(),
        problem,
    })
}

/// Reads a journal of `plan_id` as far as it is valid.
pub fn summarize(bytes: &[u8], plan_id: &str) -> Summary {
    let mut check = Validator::new(plan_id);
    let problem = if bytes.len() as u64 > MAX_FILE_BYTES {
        Some(JournalProblem::TooLarge)
    } else {
        match std::str::from_utf8(bytes) {
            Err(_) => Some(JournalProblem::InvalidRecord),
            Ok(text) => check.lines(text),
        }
    };
    let problem = match problem {
        Some(problem) => Some(problem),
        None if check.summary.terminal.is_some() => None,
        None => Some(JournalProblem::Unfinished),
    };
    let mut summary = check.summary;
    if let Some((_, id, name, identity)) = check.pending {
        summary.uncertain.push(UncertainItem {
            candidate_id: id,
            name,
            identity: Some(identity),
            reason: UncertainReason::NoOutcome,
        });
    }
    if problem.is_some() {
        // Only a coherent `finish` makes the terminal state trustworthy.
        summary.terminal = None;
    }
    summary.problem = problem;
    summary
}

/// Records as read back. Unknown fields or types are schema errors.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
enum Stored {
    #[serde(rename_all = "camelCase")]
    Begin {
        plan_id: String,
        #[allow(dead_code)]
        scan_session_id: String,
        mode: ExecutionMode,
        started_at: u64,
        files: u32,
        estimated_logical_bytes: u64,
        estimated_allocated_bytes: u64,
    },
    #[serde(rename_all = "camelCase")]
    Intent {
        index: u32,
        candidate_id: String,
        name: String,
        identity: RecordedIdentity,
    },
    #[serde(rename_all = "camelCase")]
    Outcome { index: u32, outcome: StoredOutcome },
    #[serde(rename_all = "camelCase")]
    Skip {
        index: u32,
        candidate_id: String,
        name: String,
        #[allow(dead_code)]
        category: CategoryId,
        reason: OutcomeReason,
        blocked: Option<BlockReason>,
        #[serde(default)]
        production_blocked: Option<ProductionBlock>,
    },
    #[serde(rename_all = "camelCase")]
    Finish {
        state: ExecutionState,
        finished_at: u64,
        deleted: u32,
        skipped: u32,
        failed: u32,
        deleted_logical_bytes: u64,
        deleted_allocated_bytes: u64,
        free_space_before: Option<u64>,
        free_space_after: Option<u64>,
    },
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[allow(dead_code)]
struct StoredOutcome {
    candidate_id: String,
    name: String,
    category: CategoryId,
    outcome: Outcome,
    reason: Option<OutcomeReason>,
    blocked: Option<BlockReason>,
    logical_bytes: u64,
    allocated_bytes: u64,
}

struct Validator<'a> {
    plan_id: &'a str,
    records: u32,
    /// Lowest index the next intent may have.
    next_index: u32,
    /// Intent written, outcome not yet: index, id, name, identity.
    pending: Option<(u32, String, String, RecordedIdentity)>,
    seen: HashSet<String>,
    answered: HashSet<String>,
    /// Mode recorded by `begin`.
    mode: Option<ExecutionMode>,
    summary: Summary,
}

impl<'a> Validator<'a> {
    fn new(plan_id: &'a str) -> Self {
        Self {
            plan_id,
            records: 0,
            next_index: 0,
            pending: None,
            seen: HashSet::new(),
            answered: HashSet::new(),
            mode: None,
            summary: Summary::default(),
        }
    }

    /// Feeds every line; the first problem stops the reading.
    fn lines(&mut self, text: &str) -> Option<JournalProblem> {
        if text.is_empty() {
            return Some(JournalProblem::Empty);
        }
        // Every record ends with a newline: a last line without one was cut.
        let complete = text.ends_with('\n');
        let lines: Vec<&str> = text.split_terminator('\n').collect();
        for (position, line) in lines.iter().enumerate() {
            if !complete && position + 1 == lines.len() {
                return Some(JournalProblem::Truncated);
            }
            let Ok(record) = serde_json::from_str::<Stored>(line) else {
                return Some(JournalProblem::InvalidRecord);
            };
            if let Err(problem) = self.feed(record) {
                return Some(problem);
            }
        }
        None
    }

    fn feed(&mut self, record: Stored) -> Result<(), JournalProblem> {
        if self.summary.terminal.is_some() {
            return Err(JournalProblem::RecordAfterFinish);
        }
        self.records += 1;
        if let Stored::Begin {
            plan_id,
            mode,
            started_at,
            files,
            estimated_logical_bytes,
            estimated_allocated_bytes,
            ..
        } = &record
        {
            if self.summary.files.is_some() {
                return Err(JournalProblem::DuplicateBegin);
            }
            if self.records != 1 {
                return Err(JournalProblem::MissingBegin);
            }
            if plan_id != self.plan_id {
                return Err(JournalProblem::PlanMismatch);
            }
            // Only real executions are journaled.
            if !matches!(
                mode,
                ExecutionMode::FixtureDeletion | ExecutionMode::Production
            ) {
                return Err(JournalProblem::InvalidRecord);
            }
            self.mode = Some(*mode);
            self.summary.files = Some(*files);
            self.summary.started_at = Some(*started_at);
            self.summary.estimated_logical_bytes = Some(*estimated_logical_bytes);
            self.summary.estimated_allocated_bytes = Some(*estimated_allocated_bytes);
            return Ok(());
        }
        let files = self.summary.files.ok_or(JournalProblem::MissingBegin)?;
        match record {
            Stored::Begin { .. } => Err(JournalProblem::DuplicateBegin),
            Stored::Intent {
                index,
                candidate_id,
                name,
                identity,
            } => {
                if self.pending.is_some() {
                    return Err(JournalProblem::IntentWithoutOutcome);
                }
                let valid = !candidate_id.is_empty()
                    && candidate_id.len() <= MAX_ID_LEN
                    && !name.is_empty()
                    && name.chars().count() <= MAX_NAME_CHARS
                    && identity.is_valid();
                if !valid {
                    return Err(JournalProblem::InvalidRecord);
                }
                if self.seen.contains(&candidate_id) {
                    return Err(JournalProblem::DuplicateOperation);
                }
                if index >= files || index < self.next_index {
                    return Err(JournalProblem::OutOfOrder);
                }
                self.next_index = index + 1;
                self.seen.insert(candidate_id.clone());
                self.pending = Some((index, candidate_id, name, identity));
                self.summary.intents += 1;
                Ok(())
            }
            Stored::Outcome { index, outcome } => {
                let Some((pending_index, pending_id, _, identity)) = &self.pending else {
                    return Err(if self.answered.contains(&outcome.candidate_id) {
                        JournalProblem::DuplicateOperation
                    } else {
                        JournalProblem::OutcomeWithoutIntent
                    });
                };
                if *pending_index != index || *pending_id != outcome.candidate_id {
                    return Err(JournalProblem::OutcomeWithoutIntent);
                }
                let summary = &mut self.summary;
                match outcome.outcome {
                    Outcome::Deleted => {
                        summary.deleted += 1;
                        summary.deleted_logical_bytes = summary
                            .deleted_logical_bytes
                            .saturating_add(outcome.logical_bytes);
                        summary.deleted_allocated_bytes = summary
                            .deleted_allocated_bytes
                            .saturating_add(outcome.allocated_bytes);
                    }
                    Outcome::Skipped => summary.skipped += 1,
                    Outcome::Failed => summary.failed += 1,
                    Outcome::WouldDelete => return Err(JournalProblem::InvalidRecord),
                }
                if outcome.reason == Some(OutcomeReason::DeleteUncertain) {
                    summary.uncertain.push(UncertainItem {
                        candidate_id: outcome.candidate_id.clone(),
                        name: outcome.name.clone(),
                        identity: Some(identity.clone()),
                        reason: UncertainReason::DeleteUncertain,
                    });
                }
                self.answered.insert(outcome.candidate_id);
                self.pending = None;
                summary.outcomes += 1;
                Ok(())
            }
            Stored::Skip {
                index,
                candidate_id,
                name,
                reason,
                blocked,
                production_blocked,
                ..
            } => {
                if self.mode != Some(ExecutionMode::Production) {
                    return Err(JournalProblem::InvalidRecord);
                }
                if self.pending.is_some() {
                    return Err(JournalProblem::IntentWithoutOutcome);
                }
                let valid = !candidate_id.is_empty()
                    && candidate_id.len() <= MAX_ID_LEN
                    && !name.is_empty()
                    && name.chars().count() <= MAX_NAME_CHARS
                    && skippable(reason)
                    && production_blocked.is_some()
                        == (reason == OutcomeReason::ProductionRejected);
                if !valid {
                    return Err(JournalProblem::InvalidRecord);
                }
                if self.seen.contains(&candidate_id) {
                    return Err(JournalProblem::DuplicateOperation);
                }
                if index >= files || index < self.next_index {
                    return Err(JournalProblem::OutOfOrder);
                }
                self.next_index = index + 1;
                self.seen.insert(candidate_id.clone());
                self.answered.insert(candidate_id.clone());
                self.summary.skipped += 1;
                self.summary.rejections.push(RejectedItem {
                    candidate_id,
                    name,
                    reason,
                    blocked,
                    production_blocked,
                });
                Ok(())
            }
            Stored::Finish {
                state,
                finished_at,
                deleted,
                skipped,
                failed,
                deleted_logical_bytes,
                deleted_allocated_bytes,
                free_space_before,
                free_space_after,
            } => {
                if self.pending.is_some() {
                    return Err(JournalProblem::IntentWithoutOutcome);
                }
                let summary = &mut self.summary;
                let total = u64::from(deleted) + u64::from(skipped) + u64::from(failed);
                let consistent = deleted == summary.deleted
                    && failed == summary.failed
                    && skipped >= summary.skipped
                    && total == u64::from(files)
                    && deleted_logical_bytes == summary.deleted_logical_bytes
                    && deleted_allocated_bytes == summary.deleted_allocated_bytes;
                if !consistent {
                    return Err(JournalProblem::CountMismatch);
                }
                // Items never reached are skipped in `finish` only.
                summary.skipped = skipped;
                summary.terminal = Some(state);
                summary.finished_at = Some(finished_at);
                summary.free_space_before = free_space_before;
                summary.free_space_after = free_space_after;
                Ok(())
            }
        }
    }
}
