//! In-memory doubles for the cleanup engine: a file system the executor can
//! revalidate against, and a candidate source standing in for the scanner.
//! Nothing here touches the real file system.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use super::journal::{Journal, Record};
use super::manager::CandidateSource;
use super::port::{Access, CleanupPlatform, DeleteError, DestructivePermit, Observed, RootFacts};
use super::port::{JournalError, RunJournal, TargetRequest};
use crate::safety::join;
use crate::scanner::{
    CategoryId, DetectionReason, Eligibility, FileIdentity, FileTimes, Found, FsError, KnownBase,
    RiskLevel, RootLocation, ScanError,
};

pub const DAY: i64 = 864_000_000_000;
pub const NOW: i64 = 134_000_000_000_000_000;
pub const LOCAL: &str = r"C:\Users\Ana\AppData\Local";
pub const NORMAL: u32 = 0x20;

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One fake file: what its handle reports and how opening it behaves.
#[derive(Debug, Clone)]
pub struct FakeFile {
    pub observed: Observed,
    /// Returned by every open (vanished, reparse point, path changed...).
    pub open_error: Option<FsError>,
    /// Someone else holds it with data access: only `Access::Delete` fails.
    pub in_use: bool,
}

#[derive(Default)]
pub struct FakeCleanupPlatform {
    files: Mutex<HashMap<String, FakeFile>>,
    /// Overrides the base folders (a missing entry resolves to `LOCAL`).
    bases: Mutex<HashMap<KnownBase, Option<String>>>,
    pub deleted: Mutex<Vec<String>>,
    pub opened: Mutex<Vec<(String, Access)>>,
    /// Paths whose deletion the system refuses.
    pub refuse_delete: Mutex<Vec<String>>,
    /// Runs on every open, before the lookup (to change the disk mid-run).
    #[allow(clippy::type_complexity)]
    pub on_open: Mutex<Option<Box<dyn Fn(&str) + Send>>>,
    /// Runs before the final read through an open handle.
    #[allow(clippy::type_complexity)]
    pub on_observe: Mutex<Option<Box<dyn Fn(&str) + Send>>>,
    /// Runs inside `delete`, once the file is marked (the operation has
    /// started): to change the file or cancel while it is marked.
    #[allow(clippy::type_complexity)]
    pub on_mark: Mutex<Option<Box<dyn Fn(&str) + Send>>>,
    /// Applied to the file once it is marked: another program changing its
    /// metadata through a handle opened before the mark.
    #[allow(clippy::type_complexity)]
    pub mutate_on_mark: Mutex<Option<Box<dyn Fn(&mut Observed) + Send>>>,
    /// Withdrawing a mark fails: a changed file is deleted anyway.
    pub fail_unmark: AtomicBool,
    /// First bytes of each file (by lowercase path); missing means empty.
    pub headers: Mutex<HashMap<String, Vec<u8>>>,
    /// What every root reports (`inspect_root` and `root_facts`).
    pub root: Mutex<Option<Result<RootFacts, FsError>>>,
    /// Paths of roots inspected when plans were built.
    pub inspected_roots: Mutex<Vec<String>>,
    free: AtomicU64,
}

/// Identity every fake root reports unless a test changes it.
pub const ROOT_IDENTITY: FileIdentity = FileIdentity {
    volume_serial: 7,
    file_id: [0xAA; 16],
};

impl FakeCleanupPlatform {
    pub fn new() -> Self {
        let platform = Self::default();
        platform.free.store(10_000_000, Ordering::Relaxed);
        platform
    }

    pub fn add(&self, path: &str, observed: Observed) {
        lock(&self.files).insert(
            path.to_lowercase(),
            FakeFile {
                observed,
                open_error: None,
                in_use: false,
            },
        );
    }

    pub fn update(&self, path: &str, change: impl FnOnce(&mut FakeFile)) {
        if let Some(file) = lock(&self.files).get_mut(&path.to_lowercase()) {
            change(file);
        }
    }

    pub fn remove(&self, path: &str) {
        lock(&self.files).remove(&path.to_lowercase());
    }

    pub fn exists(&self, path: &str) -> bool {
        lock(&self.files).contains_key(&path.to_lowercase())
    }

    pub fn set_base(&self, base: KnownBase, value: Option<&str>) {
        lock(&self.bases).insert(base, value.map(str::to_owned));
    }

    pub fn set_header(&self, path: &str, header: &[u8]) {
        lock(&self.headers).insert(path.to_lowercase(), header.to_vec());
    }

    pub fn set_root(&self, root: Result<RootFacts, FsError>) {
        *lock(&self.root) = Some(root);
    }

    fn root_or_default(&self) -> Result<RootFacts, FsError> {
        lock(&self.root).unwrap_or(Ok(RootFacts {
            identity: ROOT_IDENTITY,
            ntfs: true,
            local_fixed: true,
        }))
    }
}

pub struct FakeTarget {
    path: String,
    access: Access,
}

impl CleanupPlatform for FakeCleanupPlatform {
    type Target = FakeTarget;

    fn resolve_base(&self, base: KnownBase) -> Option<String> {
        lock(&self.bases)
            .get(&base)
            .cloned()
            .unwrap_or_else(|| Some(LOCAL.to_owned()))
    }

    fn now(&self) -> i64 {
        NOW
    }

    fn open_target(
        &self,
        request: &TargetRequest<'_>,
        access: Access,
    ) -> Result<(FakeTarget, Observed), FsError> {
        if !request
            .root_path
            .eq_ignore_ascii_case(request.expected_root)
        {
            return Err(FsError::PathMismatch);
        }
        let path = request
            .components
            .iter()
            .fold(request.root_path.to_owned(), |acc, part| join(&acc, part));
        if let Some(hook) = lock(&self.on_open).as_ref() {
            hook(&path);
        }
        lock(&self.opened).push((path.clone(), access));
        let file = lock(&self.files)
            .get(&path.to_lowercase())
            .cloned()
            .ok_or(FsError::NotFound)?;
        if let Some(error) = file.open_error {
            return Err(error);
        }
        if access.deletes() && file.in_use {
            return Err(FsError::InUse);
        }
        Ok((FakeTarget { path, access }, file.observed))
    }

    fn observe(&self, target: &FakeTarget) -> Result<Observed, FsError> {
        if let Some(hook) = lock(&self.on_observe).as_ref() {
            hook(&target.path);
        }
        lock(&self.files)
            .get(&target.path.to_lowercase())
            .map(|file| file.observed.clone())
            .ok_or(FsError::NotFound)
    }

    fn inspect_root(&self, root_path: &str) -> Result<RootFacts, FsError> {
        lock(&self.inspected_roots).push(root_path.to_owned());
        self.root_or_default()
    }

    fn root_facts(&self, _target: &FakeTarget) -> Result<RootFacts, FsError> {
        self.root_or_default()
    }

    fn read_header(&self, target: &FakeTarget, buffer: &mut [u8]) -> Result<usize, FsError> {
        if !target.access.reads_header() {
            return Err(FsError::Unsupported);
        }
        let headers = lock(&self.headers);
        let bytes = headers
            .get(&target.path.to_lowercase())
            .map_or(&[][..], Vec::as_slice);
        let len = bytes.len().min(buffer.len());
        buffer[..len].copy_from_slice(&bytes[..len]);
        Ok(len)
    }

    fn delete(
        &self,
        target: FakeTarget,
        permit: &DestructivePermit,
        verify: &dyn Fn(&Observed) -> bool,
    ) -> Result<(), DeleteError> {
        if !target.access.deletes() {
            return Err(DeleteError::Refused(FsError::Unsupported));
        }
        if !permit.allows(&target.path) {
            return Err(DeleteError::Refused(FsError::AccessDenied));
        }
        if lock(&self.refuse_delete)
            .iter()
            .any(|path| path.eq_ignore_ascii_case(&target.path))
        {
            return Err(DeleteError::Refused(FsError::AccessDenied));
        }
        if !self.exists(&target.path) {
            return Err(DeleteError::Refused(FsError::NotFound));
        }
        // Marked from here on.
        if let Some(hook) = lock(&self.on_mark).as_ref() {
            hook(&target.path);
        }
        if let Some(mutate) = lock(&self.mutate_on_mark).as_ref()
            && let Some(file) = lock(&self.files).get_mut(&target.path.to_lowercase())
        {
            mutate(&mut file.observed);
        }
        let seen = lock(&self.files)
            .get(&target.path.to_lowercase())
            .map(|file| Observed {
                delete_pending: true,
                ..file.observed.clone()
            });
        let unchanged = seen.is_some_and(|seen| verify(&seen));
        if !unchanged && !self.fail_unmark.load(Ordering::Relaxed) {
            return Err(DeleteError::ChangedAfterMark);
        }
        let removed = lock(&self.files).remove(&target.path.to_lowercase());
        if let Some(file) = removed {
            self.free
                .fetch_add(file.observed.allocated_size.unwrap_or(0), Ordering::Relaxed);
            lock(&self.deleted).push(target.path);
        }
        if unchanged {
            Ok(())
        } else {
            Err(DeleteError::Unreverted)
        }
    }

    fn free_space(&self, _path: &str) -> Option<u64> {
        Some(self.free.load(Ordering::Relaxed))
    }
}

/// Stage of the persistent journal a test makes fail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JournalStage {
    Capacity,
    Lock,
    Create,
    /// The n-th record written (0 = `begin`).
    Write(usize),
}

#[derive(Default)]
pub struct RunJournalState {
    /// Records of each plan, as JSON lines.
    pub records: Mutex<HashMap<String, Vec<serde_json::Value>>>,
    /// Another instance holds the lock.
    pub lock_held: AtomicBool,
    /// Whether the lock is held by a run right now.
    pub locked: AtomicBool,
    pub fail: Mutex<Option<(JournalStage, JournalError)>>,
    /// Runs inside `create`, before the record exists.
    #[allow(clippy::type_complexity)]
    pub on_create: Mutex<Option<Box<dyn Fn() + Send>>>,
    /// Runs after the n-th record (0 = `begin`) was stored.
    #[allow(clippy::type_complexity)]
    pub on_write: Mutex<Option<Box<dyn Fn(usize) + Send>>>,
    /// Runs right after the instance lock was taken.
    #[allow(clippy::type_complexity)]
    pub on_lock: Mutex<Option<Box<dyn Fn() + Send>>>,
}

/// In-memory `RunJournal`: records per plan, an instance lock and failures
/// injectable at each stage. Clones share the same state.
#[derive(Clone, Default)]
pub struct FakeRunJournal {
    pub state: Arc<RunJournalState>,
}

impl FakeRunJournal {
    pub fn fail(&self, stage: JournalStage, error: JournalError) {
        *lock(&self.state.fail) = Some((stage, error));
    }

    fn failure(&self, stage: JournalStage) -> Option<JournalError> {
        lock(&self.state.fail)
            .filter(|(failing, _)| *failing == stage)
            .map(|(_, error)| error)
    }

    pub fn records(&self, plan_id: &str) -> Option<Vec<serde_json::Value>> {
        lock(&self.state.records).get(plan_id).cloned()
    }

    pub fn types(&self, plan_id: &str) -> Vec<String> {
        self.records(plan_id)
            .unwrap_or_default()
            .iter()
            .map(|line| line["type"].as_str().unwrap_or_default().to_owned())
            .collect()
    }
}

pub struct FakeLock {
    state: Arc<RunJournalState>,
}

impl Drop for FakeLock {
    fn drop(&mut self) {
        self.state.locked.store(false, Ordering::SeqCst);
    }
}

pub struct FakeRecord {
    journal: FakeRunJournal,
    plan_id: String,
    writes: usize,
}

impl Journal for FakeRecord {
    fn write(&mut self, record: &Record<'_>) -> std::io::Result<()> {
        let index = self.writes;
        self.writes += 1;
        if self.journal.failure(JournalStage::Write(index)).is_some() {
            return Err(std::io::Error::other("disk full"));
        }
        let line = serde_json::to_value(record).map_err(std::io::Error::other)?;
        lock(&self.journal.state.records)
            .entry(self.plan_id.clone())
            .or_default()
            .push(line);
        if let Some(hook) = lock(&self.journal.state.on_write).as_ref() {
            hook(index);
        }
        Ok(())
    }
}

impl RunJournal for FakeRunJournal {
    type Lock = FakeLock;
    type Writer = FakeRecord;

    fn check_capacity(&self) -> Result<(), JournalError> {
        self.failure(JournalStage::Capacity).map_or(Ok(()), Err)
    }

    fn lock(&self) -> Result<FakeLock, JournalError> {
        if let Some(error) = self.failure(JournalStage::Lock) {
            return Err(error);
        }
        if self.state.lock_held.load(Ordering::SeqCst)
            || self.state.locked.swap(true, Ordering::SeqCst)
        {
            return Err(JournalError::LockHeld);
        }
        if let Some(hook) = lock(&self.state.on_lock).as_ref() {
            hook();
        }
        Ok(FakeLock {
            state: Arc::clone(&self.state),
        })
    }

    fn create(&self, plan_id: &str) -> Result<FakeRecord, JournalError> {
        if let Some(hook) = lock(&self.state.on_create).as_ref() {
            hook();
        }
        if let Some(error) = self.failure(JournalStage::Create) {
            return Err(error);
        }
        let mut records = lock(&self.state.records);
        if records.contains_key(plan_id) {
            return Err(JournalError::Unavailable);
        }
        records.insert(plan_id.to_owned(), Vec::new());
        Ok(FakeRecord {
            journal: self.clone(),
            plan_id: plan_id.to_owned(),
            writes: 0,
        })
    }
}

/// Builds a scan result and the matching fake file for the three MVP rules.
pub struct Sample {
    pub found: Found,
    pub observed: Observed,
}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

pub fn sample(location: RootLocation, relative: &[&str], name: &str) -> Sample {
    let root = location
        .spec()
        .map(|spec| {
            spec.relative
                .iter()
                .fold(LOCAL.to_owned(), |acc, part| join(&acc, part))
        })
        .unwrap_or_default();
    let dir = relative
        .iter()
        .fold(root.clone(), |acc, part| join(&acc, part));
    let path = join(&dir, name);
    let (category, reason) = match location {
        RootLocation::UserTemp => (CategoryId::UserTemp, DetectionReason::StaleTemporaryFile),
        RootLocation::WindowsTemp => (
            CategoryId::WindowsTemp,
            DetectionReason::StaleSystemTemporaryFile,
        ),
        RootLocation::ExplorerCache => (
            CategoryId::ThumbnailCache,
            DetectionReason::ThumbnailCacheFile,
        ),
        RootLocation::UserReportArchive | RootLocation::SystemReportArchive => (
            CategoryId::ErrorReports,
            DetectionReason::ArchivedErrorReport,
        ),
        RootLocation::UserReportQueue | RootLocation::SystemReportQueue => {
            (CategoryId::ErrorReports, DetectionReason::QueuedErrorReport)
        }
    };
    let mut file_id = [0u8; 16];
    file_id[..8].copy_from_slice(&NEXT_ID.fetch_add(1, Ordering::Relaxed).to_le_bytes());
    let identity = FileIdentity {
        volume_serial: 7,
        file_id,
    };
    let times = FileTimes {
        created: NOW - 40 * DAY,
        written: NOW - 30 * DAY,
        changed: NOW - 30 * DAY,
    };
    let found = Found {
        identity,
        category,
        name: name.to_owned(),
        path: path.clone(),
        logical_bytes: 4096,
        allocated_bytes: Some(4096),
        links: Some(1),
        times,
        attributes: Some(NORMAL),
        location,
        root: Arc::from(root.as_str()),
        depth: u8::try_from(relative.len()).unwrap_or(u8::MAX),
        age_days: Some(30),
        reason,
        risk: RiskLevel::Low,
        eligibility: Eligibility::Eligible,
        eligibility_reason: None,
    };
    let observed = Observed {
        identity,
        attributes: NORMAL,
        times,
        logical_size: Some(4096),
        allocated_size: Some(4096),
        links: 1,
        delete_pending: false,
        final_path: path,
    };
    Sample { found, observed }
}

/// Stand-in for the scan manager: a fixed session and its entries by id.
pub struct StubSource {
    pub session: Mutex<Option<String>>,
    pub entries: Mutex<HashMap<String, Found>>,
    pub in_progress: AtomicBool,
}

impl StubSource {
    pub fn new(session: &str) -> Arc<Self> {
        Arc::new(Self {
            session: Mutex::new(Some(session.to_owned())),
            entries: Mutex::new(HashMap::new()),
            in_progress: AtomicBool::new(false),
        })
    }

    pub fn insert(&self, id: &str, found: Found) {
        lock(&self.entries).insert(id.to_owned(), found);
    }

    pub fn replace_session(&self, session: &str) {
        *lock(&self.session) = Some(session.to_owned());
    }
}

impl CandidateSource for StubSource {
    fn current_session(&self) -> Option<String> {
        lock(&self.session).clone()
    }

    fn resolve(&self, session_id: &str, ids: &[String]) -> Result<Vec<Option<Found>>, ScanError> {
        if lock(&self.session).as_deref() != Some(session_id) {
            return Err(ScanError::StaleSession);
        }
        if self.in_progress.load(Ordering::Relaxed) {
            return Err(ScanError::InProgress);
        }
        let entries = lock(&self.entries);
        Ok(ids.iter().map(|id| entries.get(id).cloned()).collect())
    }
}
