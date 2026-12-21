//! Journal folder of the app (`docs/CLEANUP-PRODUCTION-DESIGN.md`, "Journal
//! persistente").
//!
//! `%LOCALAPPDATA%\com.woden.cleaner\cleanup-journal`, resolved with
//! `SHGetKnownFolderPath`, never from environment variables. AppData is not
//! trusted just because it belongs to the user:
//!
//! - The base and its ancestors are opened like scan roots (fixed local
//!   drive, no reparse points, bound by final path, held without delete
//!   sharing). Each folder of our own is opened with `NtCreateFile` relative
//!   to its parent's handle and `FILE_OPEN_REPARSE_POINT`, then checked from
//!   its handle (a directory, no reparse point, exactly one level below).
//!   Reading never creates folders.
//! - Records (`plan-<32 hex>.jsonl`) are created with `FILE_CREATE`
//!   (exclusive: any existing name fails, reparse points included) and
//!   `FILE_WRITE_THROUGH`, shared for reading only. Every record checks the
//!   free-space margin and the 4 MiB cap, is written in full and flushed
//!   (`FlushFileBuffers`) before returning.
//! - `cleanup.lock` is held without sharing (plus the folder chain) for a
//!   whole real execution. It must be a plain, empty, single-link file.
//! - Reading a record opens it shared for reading only: success proves no
//!   writer holds it, and none can open it while it is read. A record held
//!   by someone else has unknown activity: a sharing conflict (on the record
//!   or on `cleanup.lock`) cannot identify the holder, so it is never
//!   attributed to another execution.
//! - Acknowledgements are empty files in `acknowledged\`, never a change to
//!   the record they acknowledge. Only a record read and inspected in a
//!   fresh listing can be acknowledged; otherwise no marker is created.
//!
//! Nothing here deletes anything. Records are never removed in this stage.

use std::collections::HashSet;
use std::io;
use std::ops::ControlFlow;

use windows_sys::Wdk::Storage::FileSystem::{
    FILE_CREATE, FILE_DIRECTORY_FILE, FILE_NON_DIRECTORY_FILE, FILE_OPEN, FILE_OPEN_IF,
    FILE_WRITE_THROUGH,
};
use windows_sys::Win32::Foundation::GENERIC_WRITE;
use windows_sys::Win32::Storage::FileSystem::{
    FILE_READ_ATTRIBUTES, FILE_READ_DATA, FILE_SHARE_READ, FlushFileBuffers, SYNCHRONIZE, WriteFile,
};

use super::cleanup::{HOLD_SHARE, create_relative, free_space, hold_root, observe, read_at_start};
use super::known_folders::{self, APP_IDENTIFIER};
use super::scan::{
    DIRECTORY_ACCESS, DirHandle, Handle, directory_attributes, final_path, last_fs_error, read_dir,
};
use crate::cleanup::history::{
    Acknowledgement, AcknowledgementsState, Activity, LIMITS, Limits, Listing, StorageProblem,
    StorageState, StoredRun, can_acknowledge, is_run_id,
};
use crate::cleanup::journal::{Journal, JournalProblem, MAX_FILE_BYTES, Record, encode};
use crate::cleanup::{JournalError, RunJournal};
use crate::safety::{AttributeVerdict, attr, classify_directory, is_direct_child};
use crate::scanner::{FsError, KnownBase};

const JOURNAL_FOLDER: &str = "cleanup-journal";
const ACK_FOLDER: &str = "acknowledged";
const LOCK_NAME: &str = "cleanup.lock";
const RECORD_SUFFIX: &str = ".jsonl";
const ACK_SUFFIX: &str = ".ack";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreError {
    /// Not a `plan-<32 hex>` id.
    InvalidId,
    /// The folder, a record or the lock could not be opened or validated.
    Unavailable(FsError),
    /// Another instance (or process) holds the instance lock.
    LockHeld,
    /// Nothing more can be recorded safely.
    Exhausted(StorageProblem),
    /// No record with that id needs attention.
    UnknownRun,
    /// The record needs attention but its content was not read and
    /// inspected (held, unreadable, several names or too large).
    NotInspected,
    /// No more acknowledgements can be stored (records are unaffected).
    AcknowledgementsFull,
}

/// The app's journal folder. Cloning copies only its location and limits.
#[derive(Clone)]
pub struct JournalStore {
    base: Option<String>,
    limits: Limits,
}

/// The journal folder and everything held above it, for one operation.
struct Folder {
    dir: DirHandle,
    path: String,
    _chain: Vec<Handle>,
}

impl JournalStore {
    /// The real location, under the user's local application data.
    pub fn new() -> Self {
        Self {
            base: known_folders::base(KnownBase::LocalAppData),
            limits: LIMITS,
        }
    }

    /// A store rooted at a test fixture, with its own limits.
    #[cfg(test)]
    pub fn at(base: &str, limits: Limits) -> Self {
        Self {
            base: Some(base.to_owned()),
            limits,
        }
    }

    /// Opens `base\com.woden.cleaner\cleanup-journal`, creating our two
    /// folders only when `create` is set.
    fn open_folder(&self, create: bool) -> Result<Folder, FsError> {
        let base = self.base.as_deref().ok_or(FsError::NotFound)?;
        let (mut chain, base_path) = hold_root(base)?;
        let (app, app_path) = {
            let parent = chain.last().ok_or(FsError::Other)?;
            child_dir(parent, &base_path, APP_IDENTIFIER, create)?
        };
        chain.push(app);
        let (journal, path) = {
            let parent = chain.last().ok_or(FsError::Other)?;
            child_dir(parent, &app_path, JOURNAL_FOLDER, create)?
        };
        Ok(Folder {
            dir: DirHandle::new(journal),
            path,
            _chain: chain,
        })
    }

    /// Takes the instance lock for a whole real execution.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn lock(&self) -> Result<InstanceLock, StoreError> {
        let folder = self.open_folder(true).map_err(StoreError::Unavailable)?;
        let file = create_relative(
            folder.dir.handle(),
            LOCK_NAME,
            FILE_READ_DATA | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
            0,
            FILE_OPEN_IF,
            FILE_NON_DIRECTORY_FILE,
        )
        .map_err(|error| match error {
            FsError::InUse => StoreError::LockHeld,
            other => StoreError::Unavailable(other),
        })?;
        let seen = observe(&file).map_err(StoreError::Unavailable)?;
        if seen.links != 1 || seen.logical_size != Some(0) {
            return Err(StoreError::Unavailable(FsError::Unsupported));
        }
        Ok(InstanceLock {
            _file: file,
            _folder: folder,
        })
    }

    /// Creates the record of one execution, exclusively, after checking that
    /// it can be stored safely.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn create(&self, plan_id: &str) -> Result<RecordWriter, StoreError> {
        if !is_run_id(plan_id) {
            return Err(StoreError::InvalidId);
        }
        let mut folder = self.open_folder(true).map_err(StoreError::Unavailable)?;
        let census = census(&mut folder.dir, &self.limits);
        let state = self.storage_state(&census);
        if let Some(problem) = state.problem.filter(|_| !state.recordable) {
            return Err(StoreError::Exhausted(problem));
        }
        let file = create_relative(
            folder.dir.handle(),
            &format!("{plan_id}{RECORD_SUFFIX}"),
            // `SYNCHRONIZE` explicitly: `NtCreateFile` checks it for
            // synchronous I/O before mapping `GENERIC_WRITE`
            // (STATUS_INVALID_PARAMETER otherwise).
            GENERIC_WRITE | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
            FILE_SHARE_READ,
            FILE_CREATE,
            FILE_NON_DIRECTORY_FILE | FILE_WRITE_THROUGH,
        )
        .map_err(StoreError::Unavailable)?;
        let seen = observe(&file).map_err(StoreError::Unavailable)?;
        if seen.links != 1 {
            return Err(StoreError::Unavailable(FsError::Unsupported));
        }
        Ok(RecordWriter {
            file,
            written: 0,
            volume: self.base.clone().unwrap_or_default(),
            min_free: self.limits.min_free_bytes,
            _folder: folder,
        })
    }

    /// Whether a new record could be stored safely now, without reading any
    /// record or creating anything. A check, not a reservation: `create`
    /// checks again.
    pub fn capacity(&self) -> Result<(), StoreError> {
        let state = match self.open_folder(false) {
            Ok(mut folder) => self.storage_state(&census(&mut folder.dir, &self.limits)),
            Err(FsError::NotFound) if self.base.is_some() => self.storage_state(&Census {
                records: Vec::new(),
                complete: true,
            }),
            Err(error) => return Err(StoreError::Unavailable(error)),
        };
        match state.problem.filter(|_| !state.recordable) {
            Some(problem) => Err(StoreError::Exhausted(problem)),
            None => Ok(()),
        }
    }

    /// Reads every record within the global limits (read-only).
    pub fn listing(&self) -> Listing {
        let mut folder = match self.open_folder(false) {
            Ok(folder) => folder,
            Err(FsError::NotFound) if self.base.is_some() => {
                let empty = Census {
                    records: Vec::new(),
                    complete: true,
                };
                return Listing {
                    runs: Vec::new(),
                    acknowledged: HashSet::new(),
                    acknowledgements: AcknowledgementsState::Complete,
                    complete: true,
                    storage: self.storage_state(&empty),
                };
            }
            Err(_) => {
                return Listing {
                    runs: Vec::new(),
                    acknowledged: HashSet::new(),
                    acknowledgements: AcknowledgementsState::Unavailable,
                    complete: false,
                    storage: StorageState {
                        recordable: false,
                        problem: Some(StorageProblem::Unavailable),
                    },
                };
            }
        };
        let census = census(&mut folder.dir, &self.limits);
        let storage = self.storage_state(&census);
        let mut complete = census.complete;
        let mut budget = self.limits.total_bytes;
        let mut runs = Vec::new();
        for (plan_id, _) in census.records.iter().take(self.limits.runs) {
            match read_run(&folder, plan_id, &mut budget) {
                Some(run) => runs.push(run),
                None => {
                    complete = false;
                    break;
                }
            }
        }
        if census.records.len() > self.limits.runs {
            complete = false;
        }
        let (acknowledged, acknowledgements) = self.acknowledged(&folder);
        Listing {
            runs,
            acknowledged,
            acknowledgements,
            complete,
            storage,
        }
    }

    /// Records that `plan_id` was acknowledged, in a separate empty file. The
    /// record itself is never modified. Repeating it is harmless.
    pub fn acknowledge(&self, plan_id: &str) -> Result<(), StoreError> {
        self.acknowledge_before_create(plan_id, || {})
    }

    fn acknowledge_before_create(
        &self,
        plan_id: &str,
        before_create: impl FnOnce(),
    ) -> Result<(), StoreError> {
        if !is_run_id(plan_id) {
            return Err(StoreError::InvalidId);
        }
        // A fresh listing, never what was shown: the record must have been
        // read and inspected now, whatever its availability was before.
        let listing = self.listing();
        match can_acknowledge(&listing, plan_id) {
            Acknowledgement::Allowed => {}
            Acknowledgement::NotNeeded => return Err(StoreError::UnknownRun),
            Acknowledgement::NotInspected => return Err(StoreError::NotInspected),
        }
        if listing.acknowledged.contains(plan_id) {
            return Ok(());
        }
        // Only a complete reading of the markers proves there is room (and
        // that this one does not exist already).
        match listing.acknowledgements {
            AcknowledgementsState::Complete => {}
            AcknowledgementsState::LimitReached => return Err(StoreError::AcknowledgementsFull),
            AcknowledgementsState::Unavailable => {
                return Err(StoreError::Unavailable(FsError::Other));
            }
        }
        if listing.acknowledged.len() >= self.limits.acknowledgements {
            return Err(StoreError::AcknowledgementsFull);
        }
        let folder = self.open_folder(false).map_err(StoreError::Unavailable)?;
        let (acks, _) = child_dir(folder.dir.handle(), &folder.path, ACK_FOLDER, true)
            .map_err(StoreError::Unavailable)?;
        before_create();
        let created = create_relative(
            &acks,
            &format!("{plan_id}{ACK_SUFFIX}"),
            FILE_READ_ATTRIBUTES | SYNCHRONIZE,
            FILE_SHARE_READ,
            FILE_CREATE,
            FILE_NON_DIRECTORY_FILE,
        );
        match created {
            Ok(_) => Ok(()),
            Err(error) => {
                // A concurrent acknowledgement may have won FILE_CREATE. Accept
                // only an existing marker validated through its own handle.
                let (acknowledged, _) = self.acknowledged(&folder);
                if acknowledged.contains(plan_id) {
                    Ok(())
                } else {
                    Err(StoreError::Unavailable(error))
                }
            }
        }
    }

    /// Acknowledged ids, and whether every marker was read.
    ///
    /// Only `NotFound` for the folder means "no acknowledgements": any other
    /// failure (access denied, reparse point, sharing conflict, a listing
    /// error) is `Unavailable`, never an empty, complete set.
    ///
    /// One handle: names are collected while listing it, then every marker
    /// is validated relative to that same handle (held without delete
    /// sharing, so the folder cannot be renamed or replaced meanwhile).
    fn acknowledged(&self, folder: &Folder) -> (HashSet<String>, AcknowledgementsState) {
        let mut ids = HashSet::new();
        let (acks, acks_path) =
            match child_dir(folder.dir.handle(), &folder.path, ACK_FOLDER, false) {
                Ok(opened) => opened,
                Err(FsError::NotFound) => return (ids, AcknowledgementsState::Complete),
                Err(_) => return (ids, AcknowledgementsState::Unavailable),
            };
        let mut dir = DirHandle::new(acks);
        let mut state = AcknowledgementsState::Complete;
        let mut entries = 0usize;
        let mut candidates: Vec<(String, [u8; 16])> = Vec::new();
        let listed = read_dir(&mut dir, &mut |entry| {
            entries += 1;
            if entries > self.limits.entries {
                state = AcknowledgementsState::LimitReached;
                return ControlFlow::Break(());
            }
            let plain = entry.attributes & (attr::DIRECTORY | attr::REPARSE_POINT) == 0;
            if let Some(name) = entry
                .name
                .as_deref()
                .filter(|name| plain && name.strip_suffix(ACK_SUFFIX).is_some_and(is_run_id))
            {
                candidates.push((name.to_owned(), entry.file_id));
            }
            ControlFlow::Continue(())
        });
        if listed.is_err() {
            return (ids, AcknowledgementsState::Unavailable);
        }
        for (name, file_id) in &candidates {
            if !valid_acknowledgement(dir.handle(), &acks_path, name, file_id) {
                continue;
            }
            if ids.len() >= self.limits.acknowledgements {
                state = AcknowledgementsState::LimitReached;
                break;
            }
            if let Some(id) = name.strip_suffix(ACK_SUFFIX) {
                ids.insert(id.to_owned());
            }
        }
        (ids, state)
    }

    /// Whether a new record could be stored safely now.
    fn storage_state(&self, census: &Census) -> StorageState {
        let bytes: u64 = census
            .records
            .iter()
            .map(|(_, size)| size.unwrap_or(MAX_FILE_BYTES))
            .fold(0, u64::saturating_add);
        let free = self.base.as_deref().and_then(free_space);
        let problem = if !census.complete || census.records.len() >= self.limits.runs {
            Some(StorageProblem::TooManyRecords)
        } else if bytes.saturating_add(MAX_FILE_BYTES) > self.limits.total_bytes {
            Some(StorageProblem::StorageFull)
        } else if free.is_none_or(|free| free < self.limits.min_free_bytes) {
            Some(StorageProblem::LowDiskSpace)
        } else {
            None
        };
        StorageState {
            recordable: problem.is_none(),
            problem,
        }
    }
}

impl Default for JournalStore {
    fn default() -> Self {
        Self::new()
    }
}

fn run_journal_error(error: StoreError) -> JournalError {
    match error {
        StoreError::LockHeld => JournalError::LockHeld,
        StoreError::Exhausted(_) => JournalError::Exhausted,
        StoreError::InvalidId
        | StoreError::Unavailable(_)
        | StoreError::UnknownRun
        | StoreError::NotInspected
        | StoreError::AcknowledgementsFull => JournalError::Unavailable,
    }
}

/// The store as the cleanup manager uses it for real executions.
impl RunJournal for JournalStore {
    type Lock = InstanceLock;
    type Writer = RecordWriter;

    fn check_capacity(&self) -> Result<(), JournalError> {
        self.capacity().map_err(run_journal_error)
    }

    fn lock(&self) -> Result<InstanceLock, JournalError> {
        JournalStore::lock(self).map_err(run_journal_error)
    }

    fn create(&self, plan_id: &str) -> Result<RecordWriter, JournalError> {
        JournalStore::create(self, plan_id).map_err(run_journal_error)
    }
}

/// Held for a whole real execution: the lock file (no sharing) and the
/// folder chain (no delete sharing).
#[cfg_attr(not(test), allow(dead_code))]
pub struct InstanceLock {
    _file: Handle,
    _folder: Folder,
}

/// One execution's record, open for writing and shared for reading only.
#[cfg_attr(not(test), allow(dead_code))]
pub struct RecordWriter {
    file: Handle,
    written: u64,
    /// A path on the record's volume, for the free-space check.
    volume: String,
    min_free: u64,
    _folder: Folder,
}

impl Journal for RecordWriter {
    /// Fails closed: the margin and the cap are checked before every record,
    /// the line is written in full and flushed before returning.
    fn write(&mut self, record: &Record<'_>) -> io::Result<()> {
        let line = encode(record)?;
        let len = line.len() as u64;
        if self.written.saturating_add(len) > MAX_FILE_BYTES {
            return Err(io::Error::other("record cap reached"));
        }
        if free_space(&self.volume).is_none_or(|free| free < self.min_free) {
            return Err(io::Error::other("free-space margin"));
        }
        let mut done = 0usize;
        while done < line.len() {
            let rest = &line[done..];
            let wanted = u32::try_from(rest.len()).unwrap_or(u32::MAX);
            let mut wrote = 0u32;
            // SAFETY: the handle is valid, synchronous and open for writing;
            // `rest` is readable for `wanted` bytes; `wrote` receives the
            // count; no overlapped structure (writes go to the file pointer).
            let ok = unsafe {
                WriteFile(
                    self.file.0,
                    rest.as_ptr(),
                    wanted,
                    &raw mut wrote,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 || wrote == 0 {
                return Err(io::Error::other(format!("{:?}", last_fs_error())));
            }
            done += wrote as usize;
        }
        // SAFETY: the handle is valid and was opened with `GENERIC_WRITE`, as
        // `FlushFileBuffers` requires.
        if unsafe { FlushFileBuffers(self.file.0) } == 0 {
            return Err(io::Error::other(format!("{:?}", last_fs_error())));
        }
        self.written += len;
        Ok(())
    }
}

/// Record names found in the folder and their sizes.
struct Census {
    records: Vec<(String, Option<u64>)>,
    /// `false` when the entry limit or an error stopped the listing.
    complete: bool,
}

fn census(dir: &mut DirHandle, limits: &Limits) -> Census {
    let mut records = Vec::new();
    let mut entries = 0usize;
    let mut complete = true;
    let listed = read_dir(dir, &mut |entry| {
        entries += 1;
        if entries > limits.entries {
            complete = false;
            return ControlFlow::Break(());
        }
        let plain = entry.attributes & (attr::DIRECTORY | attr::REPARSE_POINT) == 0;
        if let Some(id) = entry
            .name
            .as_deref()
            .and_then(|name| name.strip_suffix(RECORD_SUFFIX))
            .filter(|id| plain && is_run_id(id))
        {
            records.push((id.to_owned(), entry.logical_size));
        }
        ControlFlow::Continue(())
    });
    records.sort();
    Census {
        records,
        complete: complete && listed.is_ok(),
    }
}

/// Reads one record denying writers. `None` when the global read budget is
/// spent (the listing is then incomplete).
fn read_run(folder: &Folder, plan_id: &str, budget: &mut u64) -> Option<StoredRun> {
    let name = format!("{plan_id}{RECORD_SUFFIX}");
    let opened = create_relative(
        folder.dir.handle(),
        &name,
        FILE_READ_DATA | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
        FILE_SHARE_READ,
        FILE_OPEN,
        FILE_NON_DIRECTORY_FILE,
    );
    let run = |activity, content| {
        Some(StoredRun {
            plan_id: plan_id.to_owned(),
            activity,
            content,
        })
    };
    let file = match opened {
        Ok(file) => file,
        Err(FsError::InUse) => {
            let activity = Activity::Unknown;
            return run(activity, Err(JournalProblem::Unreadable));
        }
        Err(_) => return run(Activity::Idle, Err(JournalProblem::Unreadable)),
    };
    let Ok(seen) = observe(&file) else {
        return run(Activity::Idle, Err(JournalProblem::Unreadable));
    };
    if seen.links != 1 {
        return run(Activity::Idle, Err(JournalProblem::Linked));
    }
    let Some(size) = seen.logical_size else {
        return run(Activity::Idle, Err(JournalProblem::Unreadable));
    };
    if size > MAX_FILE_BYTES {
        return run(Activity::Idle, Err(JournalProblem::TooLarge));
    }
    if size > *budget {
        return None;
    }
    *budget -= size;
    let mut bytes = vec![0u8; usize::try_from(size).ok()?];
    match read_at_start(&file, &mut bytes) {
        Ok(read) if read as u64 == size => run(Activity::Idle, Ok(bytes)),
        _ => run(Activity::Idle, Err(JournalProblem::Unreadable)),
    }
}

fn valid_acknowledgement(parent: &Handle, path: &str, name: &str, file_id: &[u8; 16]) -> bool {
    if *file_id == [0; 16] {
        return false;
    }
    let Ok(file) = create_relative(
        parent,
        name,
        FILE_READ_ATTRIBUTES | SYNCHRONIZE,
        FILE_SHARE_READ,
        FILE_OPEN,
        FILE_NON_DIRECTORY_FILE,
    ) else {
        return false;
    };
    let Ok(seen) = observe(&file) else {
        return false;
    };
    seen.logical_size == Some(0)
        && seen.links == 1
        && !seen.delete_pending
        && seen.identity.file_id == *file_id
        && is_direct_child(&seen.final_path, path)
}

/// One of our own folders below `parent`, checked from its handle.
fn child_dir(
    parent: &Handle,
    parent_path: &str,
    name: &str,
    create: bool,
) -> Result<(Handle, String), FsError> {
    let disposition = if create { FILE_OPEN_IF } else { FILE_OPEN };
    let handle = create_relative(
        parent,
        name,
        DIRECTORY_ACCESS,
        HOLD_SHARE,
        disposition,
        FILE_DIRECTORY_FILE,
    )?;
    match classify_directory(directory_attributes(&handle)?, 0) {
        AttributeVerdict::Allowed => {}
        AttributeVerdict::ReparsePoint => return Err(FsError::ReparsePoint),
        AttributeVerdict::CloudOrOffline => return Err(FsError::NotLocal),
        AttributeVerdict::Protected | AttributeVerdict::Unsupported => {
            return Err(FsError::Unsupported);
        }
    }
    let located = final_path(&handle)?;
    if !is_direct_child(&located, parent_path) {
        return Err(FsError::PathMismatch);
    }
    Ok((handle, located))
}

#[cfg(test)]
mod tests;
