//! Persistent record of destructive executions (`docs/CLEANUP.md`, "Registro
//! y recuperación ante interrupciones").
//!
//! One JSON-lines file per execution. The `begin` record is written and
//! flushed to disk before anything is deleted; each file gets an `intent`
//! record (its position in the plan and its candidate id) before its
//! deletion starts and an `outcome` record after it; `finish` is written
//! last. Only ids, file names, categories, sizes and outcomes are stored: no
//! contents, no full paths, no credentials.
//!
//! Reading a journal back (`interrupted_runs`) parses every line into a typed
//! record and validates the whole sequence: one `begin` first, for this plan;
//! intents in plan order, each followed by the outcome of that same
//! operation; no duplicates; a `finish` whose counts match the recorded
//! outcomes; nothing after it; every line complete and valid. Anything else
//! is reported as interrupted or corrupt with the reason, never as a
//! success. An intent without an outcome is listed as *unresolved*: its
//! result is unknown and nothing retries it.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use super::executor::{ExecutionMode, ExecutionState, ItemOutcome, Outcome};
use super::plan::MAX_ID_LEN;
use super::policy::BlockReason;
use crate::scanner::CategoryId;

/// Interrupted executions reported at most (newest files are not favored:
/// the list only needs to show that something was interrupted).
const MAX_RUNS: usize = 50;
/// Larger files are reported as interrupted without being parsed.
const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;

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
    Intent { index: u32, candidate_id: &'a str },
    #[serde(rename_all = "camelCase")]
    Outcome {
        index: u32,
        outcome: &'a ItemOutcome,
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

/// Where records go. A write error stops the execution before the next
/// deletion: nothing is deleted without a durable record first.
pub trait Journal {
    fn write(&mut self, record: &Record<'_>) -> io::Result<()>;
}

/// Append-only file, flushed to disk after every record.
pub struct FileJournal {
    file: File,
}

impl FileJournal {
    /// Creates `<dir>/<plan_id>.jsonl`; fails if it already exists, so a plan
    /// can never be recorded twice.
    pub fn create(dir: &Path, plan_id: &str) -> io::Result<Self> {
        if !plan_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "plan id"));
        }
        fs::create_dir_all(dir)?;
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(dir.join(format!("{plan_id}.jsonl")))?;
        Ok(Self { file })
    }
}

impl Journal for FileJournal {
    fn write(&mut self, record: &Record<'_>) -> io::Result<()> {
        let mut line = serde_json::to_vec(record).map_err(io::Error::other)?;
        line.push(b'\n');
        self.file.write_all(&line)?;
        self.file.sync_data()
    }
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
    /// The last line was cut before its end.
    Truncated,
    /// A line is not valid UTF-8 JSON or does not match any record schema.
    InvalidRecord,
    /// The first record is not `begin`, or there is none.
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

/// An execution whose journal does not prove a complete, consistent run.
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

/// Reads the journal folder (read-only) and lists executions that are not
/// proven complete. A missing folder means there were none.
pub fn interrupted_runs(dir: &Path) -> Vec<InterruptedRun> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut runs = Vec::new();
    for entry in entries.flatten() {
        if runs.len() >= MAX_RUNS {
            break;
        }
        let path = entry.path();
        let is_record = path.extension().is_some_and(|ext| ext == "jsonl")
            && entry.file_type().is_ok_and(|kind| kind.is_file());
        if !is_record {
            continue;
        }
        let plan_id = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default();
        if let Some(run) = inspect_file(&path, plan_id) {
            runs.push(run);
        }
    }
    runs.sort_by(|a, b| a.plan_id.cmp(&b.plan_id));
    runs
}

fn inspect_file(path: &Path, plan_id: String) -> Option<InterruptedRun> {
    let problem = |problem| {
        Some(InterruptedRun {
            plan_id: plan_id.clone(),
            started_at: None,
            intents: 0,
            outcomes: 0,
            unresolved: Vec::new(),
            problem,
        })
    };
    let Ok(meta) = fs::metadata(path) else {
        return problem(JournalProblem::Unreadable);
    };
    if meta.len() > MAX_FILE_BYTES {
        return problem(JournalProblem::TooLarge);
    }
    let Ok(mut file) = File::open(path) else {
        return problem(JournalProblem::Unreadable);
    };
    let mut bytes = Vec::new();
    if Read::by_ref(&mut file)
        .take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .is_err()
    {
        return problem(JournalProblem::Unreadable);
    }
    inspect(&bytes, &plan_id)
}

/// `None` only when the bytes are a complete, consistent journal of
/// `plan_id`; otherwise what was read and the first problem found.
pub fn inspect(bytes: &[u8], plan_id: &str) -> Option<InterruptedRun> {
    let mut check = Validator::new(plan_id);
    let problem = match std::str::from_utf8(bytes) {
        Err(_) => Some(JournalProblem::InvalidRecord),
        Ok(text) => check.lines(text),
    };
    let problem = match problem {
        Some(problem) => problem,
        None if check.finished => return None,
        None => JournalProblem::Unfinished,
    };
    Some(InterruptedRun {
        plan_id: plan_id.to_owned(),
        started_at: check.started_at,
        intents: check.intents,
        outcomes: check.outcomes,
        unresolved: check.pending.map(|(_, id)| id).into_iter().collect(),
        problem,
    })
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
        #[allow(dead_code)]
        estimated_logical_bytes: u64,
        #[allow(dead_code)]
        estimated_allocated_bytes: u64,
    },
    #[serde(rename_all = "camelCase")]
    Intent { index: u32, candidate_id: String },
    #[serde(rename_all = "camelCase")]
    Outcome { index: u32, outcome: StoredOutcome },
    #[serde(rename_all = "camelCase")]
    Finish {
        #[allow(dead_code)]
        state: ExecutionState,
        #[allow(dead_code)]
        finished_at: u64,
        deleted: u32,
        skipped: u32,
        failed: u32,
        deleted_logical_bytes: u64,
        deleted_allocated_bytes: u64,
        #[allow(dead_code)]
        free_space_before: Option<u64>,
        #[allow(dead_code)]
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
    reason: Option<super::executor::OutcomeReason>,
    blocked: Option<BlockReason>,
    logical_bytes: u64,
    allocated_bytes: u64,
}

struct Validator<'a> {
    plan_id: &'a str,
    records: u32,
    files: Option<u32>,
    started_at: Option<u64>,
    /// Lowest index the next intent may have.
    next_index: u32,
    /// Intent written, outcome not yet: `(index, candidate id)`.
    pending: Option<(u32, String)>,
    seen: HashSet<String>,
    answered: HashSet<String>,
    intents: u32,
    outcomes: u32,
    deleted: u32,
    skipped: u32,
    failed: u32,
    deleted_logical: u64,
    deleted_allocated: u64,
    finished: bool,
}

impl<'a> Validator<'a> {
    fn new(plan_id: &'a str) -> Self {
        Self {
            plan_id,
            records: 0,
            files: None,
            started_at: None,
            next_index: 0,
            pending: None,
            seen: HashSet::new(),
            answered: HashSet::new(),
            intents: 0,
            outcomes: 0,
            deleted: 0,
            skipped: 0,
            failed: 0,
            deleted_logical: 0,
            deleted_allocated: 0,
            finished: false,
        }
    }

    /// Feeds every line; the first problem stops the reading.
    fn lines(&mut self, text: &str) -> Option<JournalProblem> {
        if text.is_empty() {
            return Some(JournalProblem::MissingBegin);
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
        if self.finished {
            return Err(JournalProblem::RecordAfterFinish);
        }
        self.records += 1;
        if let Stored::Begin {
            plan_id,
            mode,
            started_at,
            files,
            ..
        } = &record
        {
            if self.files.is_some() {
                return Err(JournalProblem::DuplicateBegin);
            }
            if self.records != 1 {
                return Err(JournalProblem::MissingBegin);
            }
            if plan_id != self.plan_id {
                return Err(JournalProblem::PlanMismatch);
            }
            // Only real executions are journaled.
            if *mode != ExecutionMode::FixtureDeletion {
                return Err(JournalProblem::InvalidRecord);
            }
            self.files = Some(*files);
            self.started_at = Some(*started_at);
            return Ok(());
        }
        let files = self.files.ok_or(JournalProblem::MissingBegin)?;
        match record {
            Stored::Begin { .. } => Err(JournalProblem::DuplicateBegin),
            Stored::Intent {
                index,
                candidate_id,
            } => {
                if self.pending.is_some() {
                    return Err(JournalProblem::IntentWithoutOutcome);
                }
                if candidate_id.is_empty() || candidate_id.len() > MAX_ID_LEN {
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
                self.pending = Some((index, candidate_id));
                self.intents += 1;
                Ok(())
            }
            Stored::Outcome { index, outcome } => {
                let Some((pending_index, pending_id)) = &self.pending else {
                    return Err(if self.answered.contains(&outcome.candidate_id) {
                        JournalProblem::DuplicateOperation
                    } else {
                        JournalProblem::OutcomeWithoutIntent
                    });
                };
                if *pending_index != index || *pending_id != outcome.candidate_id {
                    return Err(JournalProblem::OutcomeWithoutIntent);
                }
                match outcome.outcome {
                    Outcome::Deleted => {
                        self.deleted += 1;
                        self.deleted_logical =
                            self.deleted_logical.saturating_add(outcome.logical_bytes);
                        self.deleted_allocated = self
                            .deleted_allocated
                            .saturating_add(outcome.allocated_bytes);
                    }
                    Outcome::Skipped => self.skipped += 1,
                    Outcome::Failed => self.failed += 1,
                    Outcome::WouldDelete => return Err(JournalProblem::InvalidRecord),
                }
                self.answered.insert(outcome.candidate_id);
                self.pending = None;
                self.outcomes += 1;
                Ok(())
            }
            Stored::Finish {
                deleted,
                skipped,
                failed,
                deleted_logical_bytes,
                deleted_allocated_bytes,
                ..
            } => {
                if self.pending.is_some() {
                    return Err(JournalProblem::IntentWithoutOutcome);
                }
                let total = u64::from(deleted) + u64::from(skipped) + u64::from(failed);
                let consistent = deleted == self.deleted
                    && failed == self.failed
                    && skipped >= self.skipped
                    && total == u64::from(files)
                    && deleted_logical_bytes == self.deleted_logical
                    && deleted_allocated_bytes == self.deleted_allocated;
                if !consistent {
                    return Err(JournalProblem::CountMismatch);
                }
                self.finished = true;
                Ok(())
            }
        }
    }
}
