//! Scan sessions: one active session at a time, run on a dedicated worker
//! thread, with cooperative cancellation and bounded memory.
//!
//! Lock order is always `slot` then a session's `inner`; the worker only ever
//! takes `inner`, so commands and the worker cannot deadlock. Progress counters
//! are atomics, so status polls never wait for the walker.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hash, Hasher};
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use super::categories::CategoryId;
use super::models::{
    CandidatePage, CandidateQuery, CategoryReport, CategoryStatus, IncompleteReason, RootStatus,
    ScanLimits, ScanState, ScanStatus, ScanSummary, ScanTotals, safe_bytes,
};
use super::port::ScanPlatform;
use super::store::{CandidateStore, Found, Offer};
use super::walker::{Context, Progress, RootTask, Stop, scan_root};
use crate::activity::{Activity, Gate};
use crate::safety::{join, validate_root};

/// Largest page of candidates a single call may return.
pub const MAX_PAGE: u32 = 100;
/// Longest session id accepted from the frontend before comparing.
const MAX_SESSION_ID_LEN: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Directory entries (files and folders) examined per session.
    pub max_entries: u64,
    /// Candidates kept in memory per session.
    pub max_candidates: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_entries: 500_000,
            max_candidates: 50_000,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanError {
    AlreadyRunning,
    /// The session id is unknown or belongs to a replaced session.
    StaleSession,
    InvalidArgument,
    /// Candidates are served only once the session has finished.
    InProgress,
    /// A cleanup execution holds the file-system gate.
    CleanupRunning,
    Internal,
}

pub struct ScanManager<P: ScanPlatform> {
    platform: Arc<P>,
    limits: Limits,
    slot: Mutex<Option<Arc<Session>>>,
    sequence: AtomicU64,
    gate: Arc<Gate>,
}

struct Session {
    id: String,
    categories: Vec<CategoryId>,
    cancel: AtomicBool,
    progress: Progress,
    started: Instant,
    started_at_ms: u64,
    inner: Mutex<Inner>,
}

struct Inner {
    state: ScanState,
    current: Option<CategoryId>,
    reports: Vec<CategoryReport>,
    store: CandidateStore,
    reasons: Vec<IncompleteReason>,
    finished: Option<Instant>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl<P: ScanPlatform> ScanManager<P> {
    #[cfg(test)]
    pub fn new(platform: P, limits: Limits) -> Self {
        Self::with_gate(platform, limits, Gate::new())
    }

    /// Shares `gate` with the cleanup manager so scans and cleanups exclude
    /// each other.
    pub fn with_gate(platform: P, limits: Limits, gate: Arc<Gate>) -> Self {
        Self {
            platform: Arc::new(platform),
            limits,
            slot: Mutex::new(None),
            sequence: AtomicU64::new(0),
            gate,
        }
    }

    /// Starts a new session, replacing (and freeing) any finished one. Fails if
    /// a session is still running or cancelling.
    pub fn start(&self, categories: Vec<CategoryId>) -> Result<ScanStatus, ScanError> {
        if categories.is_empty() {
            return Err(ScanError::InvalidArgument);
        }
        let mut slot = lock(&self.slot);
        if slot
            .as_ref()
            .is_some_and(|session| session.state().is_active())
        {
            return Err(ScanError::AlreadyRunning);
        }
        // Held by the worker until the session ends (dropped on return or unwind).
        let token = match self.gate.begin(Activity::Scan) {
            Ok(token) => token,
            Err(Activity::Scan) => return Err(ScanError::AlreadyRunning),
            Err(Activity::Cleanup) => return Err(ScanError::CleanupRunning),
        };

        let (id, tag) = self.new_ids();
        let session = Arc::new(Session::new(id, tag, categories, self.limits));
        session.transition(ScanState::Running);
        *slot = Some(Arc::clone(&session));

        let platform = Arc::clone(&self.platform);
        let worker = Arc::clone(&session);
        let limits = self.limits;
        let spawned = thread::Builder::new()
            .name("woden-scan".to_owned())
            .spawn(move || {
                let _token = token;
                // With `panic = "unwind"` (dev and test builds) a panic would
                // otherwise leave the session active forever and block new
                // scans. Release builds abort on panic, ending the process.
                let outcome = panic::catch_unwind(AssertUnwindSafe(|| {
                    run(platform.as_ref(), &worker, limits)
                }));
                if outcome.is_err() {
                    worker.fail();
                }
            });
        if spawned.is_err() {
            session.transition(ScanState::Failed);
            lock(&session.inner).finished = Some(Instant::now());
            return Err(ScanError::Internal);
        }
        Ok(session.status())
    }

    #[cfg(test)]
    pub fn platform(&self) -> &P {
        &self.platform
    }

    /// Snapshot of the current session, or `Idle` when there is none.
    pub fn status(&self) -> ScanStatus {
        lock(&self.slot)
            .as_ref()
            .map_or_else(ScanStatus::idle, |session| session.status())
    }

    /// Requests cooperative cancellation. Idempotent: cancelling a session that
    /// is already cancelling or finished just returns its status.
    pub fn cancel(&self, session_id: &str) -> Result<ScanStatus, ScanError> {
        let session = self.find(session_id)?;
        {
            let mut inner = lock(&session.inner);
            if inner.state.can_become(ScanState::Cancelling) {
                inner.state = ScanState::Cancelling;
                session.cancel.store(true, Ordering::Relaxed);
            }
        }
        Ok(session.status())
    }

    /// Id of the session in the slot, finished or not.
    pub fn current_session(&self) -> Option<String> {
        lock(&self.slot).as_ref().map(|session| session.id.clone())
    }

    /// Copies of the entries `ids` name in a finished session, in order;
    /// `None` for ids that are unknown, malformed or from another session.
    /// Nothing the frontend sends besides the ids is used.
    pub fn resolve(
        &self,
        session_id: &str,
        ids: &[String],
    ) -> Result<Vec<Option<Found>>, ScanError> {
        let session = self.find(session_id)?;
        let inner = lock(&session.inner);
        if inner.state.is_active() {
            return Err(ScanError::InProgress);
        }
        Ok(ids
            .iter()
            .map(|id| inner.store.lookup(id).cloned())
            .collect())
    }

    pub fn summary(&self, session_id: &str) -> Result<ScanSummary, ScanError> {
        let session = self.find(session_id)?;
        Ok(session.summary(self.limits))
    }

    /// One page of a category's entries after applying `query` to all of
    /// them. Results are frozen once the session finishes, so pages of the
    /// same query never shift.
    pub fn candidates(
        &self,
        session_id: &str,
        category: CategoryId,
        query: &CandidateQuery,
        offset: u32,
        limit: u32,
    ) -> Result<CandidatePage, ScanError> {
        if limit == 0 || limit > MAX_PAGE {
            return Err(ScanError::InvalidArgument);
        }
        let session = self.find(session_id)?;
        if !session.categories.contains(&category) {
            return Err(ScanError::InvalidArgument);
        }
        let inner = lock(&session.inner);
        if inner.state.is_active() {
            return Err(ScanError::InProgress);
        }
        let page = inner
            .store
            .page(&session.id, category, query, offset, limit);
        if offset > page.total {
            return Err(ScanError::InvalidArgument);
        }
        Ok(page)
    }

    fn find(&self, session_id: &str) -> Result<Arc<Session>, ScanError> {
        if session_id.is_empty() || session_id.len() > MAX_SESSION_ID_LEN {
            return Err(ScanError::StaleSession);
        }
        lock(&self.slot)
            .as_ref()
            .filter(|session| session.id == session_id)
            .cloned()
            .ok_or(ScanError::StaleSession)
    }

    /// Opaque, unpredictable ids. `RandomState` is seeded from the operating
    /// system's randomness; the ids are not security tokens, only handles
    /// that must not repeat or leak paths.
    fn new_ids(&self) -> (String, String) {
        let sequence = self.sequence.fetch_add(1, Ordering::Relaxed);
        let mut first = RandomState::new().build_hasher();
        sequence.hash(&mut first);
        SystemTime::now().hash(&mut first);
        let high = first.finish();
        let mut second = RandomState::new().build_hasher();
        high.hash(&mut second);
        sequence.hash(&mut second);
        let low = second.finish();
        (
            format!("scan-{high:016x}{low:016x}"),
            format!("{:08x}-", low as u32),
        )
    }
}

impl Session {
    fn new(id: String, tag: String, categories: Vec<CategoryId>, limits: Limits) -> Self {
        let started_at_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| {
                u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
            });
        Self {
            id,
            cancel: AtomicBool::new(false),
            progress: Progress::default(),
            started: Instant::now(),
            started_at_ms,
            inner: Mutex::new(Inner {
                state: ScanState::Idle,
                current: None,
                reports: categories
                    .iter()
                    .map(|id| CategoryReport::new(*id))
                    .collect(),
                store: CandidateStore::new(tag, limits.max_candidates),
                reasons: Vec::new(),
                finished: None,
            }),
            categories,
        }
    }

    fn state(&self) -> ScanState {
        lock(&self.inner).state
    }

    fn transition(&self, next: ScanState) -> bool {
        let mut inner = lock(&self.inner);
        let allowed = inner.state.can_become(next);
        if allowed {
            inner.state = next;
        }
        allowed
    }

    fn offer(&self, found: Found) -> Offer {
        lock(&self.inner).store.offer(found)
    }

    fn begin_category(&self, category: CategoryId) {
        let mut inner = lock(&self.inner);
        inner.current = Some(category);
        if let Some(report) = inner.reports.iter_mut().find(|r| r.category == category) {
            report.status = CategoryStatus::Running;
        }
    }

    fn publish(&self, report: CategoryReport) {
        let mut inner = lock(&self.inner);
        if let Some(slot) = inner
            .reports
            .iter_mut()
            .find(|r| r.category == report.category)
        {
            *slot = report;
        }
    }

    fn finish(&self, stop: Option<Stop>) {
        let mut inner = lock(&self.inner);
        // Cancellation acceptance and terminal publication share this lock.
        // Whichever wins determines whether cancellation is still accepted.
        let stop = if inner.state == ScanState::Cancelling {
            Some(Stop::Cancelled)
        } else {
            stop
        };
        inner.store.sort_for_review();
        inner.current = None;
        inner.finished = Some(Instant::now());
        inner.reasons = incomplete_reasons(&inner.reports, stop);
        let next = if stop == Some(Stop::Cancelled) {
            ScanState::Cancelled
        } else {
            ScanState::Completed
        };
        if inner.state.can_become(next) {
            inner.state = next;
        }
    }

    /// Ends a session whose worker panicked: `Failed`, no current category,
    /// and its entries released (they may be incomplete or inconsistent).
    /// Directory handles were already closed by unwinding.
    fn fail(&self) {
        let mut inner = lock(&self.inner);
        if inner.state.can_become(ScanState::Failed) {
            inner.state = ScanState::Failed;
        }
        inner.current = None;
        inner.finished.get_or_insert_with(Instant::now);
        inner.store.clear();
    }

    fn elapsed(&self, finished: Option<Instant>) -> u64 {
        let end = finished.unwrap_or_else(Instant::now);
        let elapsed = end.saturating_duration_since(self.started);
        u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
    }

    fn status(&self) -> ScanStatus {
        let inner = lock(&self.inner);
        let load = |counter: &AtomicU64| counter.load(Ordering::Relaxed);
        ScanStatus {
            session_id: Some(self.id.clone()),
            state: inner.state,
            categories: self.categories.clone(),
            current_category: inner.current,
            files_examined: load(&self.progress.files),
            directories_examined: load(&self.progress.directories),
            candidates_found: load(&self.progress.candidates),
            reclaimable_bytes: safe_bytes(load(&self.progress.reclaimable)),
            elapsed_ms: self.elapsed(inner.finished),
        }
    }

    fn summary(&self, limits: Limits) -> ScanSummary {
        let inner = lock(&self.inner);
        let mut totals = ScanTotals::default();
        for report in &inner.reports {
            totals.files_examined += report.files_examined;
            totals.tally.merge(&report.tally);
        }
        ScanSummary {
            session_id: self.id.clone(),
            state: inner.state,
            started_at: self.started_at_ms,
            duration_ms: self.elapsed(inner.finished),
            categories: inner.reports.clone(),
            totals,
            incomplete_reasons: inner.reasons.clone(),
            limits: ScanLimits {
                max_entries: limits.max_entries,
                max_candidates: u32::try_from(limits.max_candidates).unwrap_or(u32::MAX),
            },
        }
    }
}

/// Worker body. Categories run one after another; within a category, roots
/// run one after another. The only shared state touched is the session.
fn run<P: ScanPlatform>(platform: &P, session: &Session, limits: Limits) {
    let protected = platform.protected_roots();
    let ctx = Context {
        cancel: &session.cancel,
        progress: &session.progress,
        max_entries: limits.max_entries,
        now: platform.now(),
        protected: &protected,
    };
    let mut stop: Option<Stop> = None;

    for &category in &session.categories {
        if stop.is_none() && session.cancel.load(Ordering::Relaxed) {
            stop = Some(Stop::Cancelled);
        }
        let mut report = CategoryReport::new(category);
        if let Some(reason) = stop {
            report.status = untouched_status(reason);
            mark_untouched_roots(&mut report, reason);
            session.publish(report);
            continue;
        }

        session.begin_category(category);
        for (index, spec) in category.roots().iter().enumerate() {
            if let Some(reason) = stop {
                if let Some(root) = report.roots.get_mut(index) {
                    root.status = untouched_root(reason);
                }
                continue;
            }
            let status = match platform.resolve_base(spec.base) {
                None => RootStatus::Unverifiable,
                Some(base) => {
                    let path = spec
                        .relative
                        .iter()
                        .fold(base, |acc, part| join(&acc, part));
                    if validate_root(&path).is_err() {
                        RootStatus::Unverifiable
                    } else {
                        let task = RootTask {
                            category,
                            spec,
                            index,
                            path: &path,
                        };
                        let (status, root_stop) =
                            scan_root(platform, &task, &ctx, &mut report, &mut |found| {
                                session.offer(found)
                            });
                        stop = root_stop;
                        status
                    }
                }
            };
            if let Some(root) = report.roots.get_mut(index) {
                root.status = status;
            }
        }
        report.status = category_status(&report, stop);
        session.publish(report);
    }
    session.finish(stop);
}

fn untouched_status(reason: Stop) -> CategoryStatus {
    if reason == Stop::Cancelled {
        CategoryStatus::Cancelled
    } else {
        CategoryStatus::Skipped
    }
}

fn untouched_root(reason: Stop) -> RootStatus {
    if reason == Stop::Cancelled {
        RootStatus::Cancelled
    } else {
        RootStatus::Pending
    }
}

fn mark_untouched_roots(report: &mut CategoryReport, reason: Stop) {
    for root in &mut report.roots {
        root.status = untouched_root(reason);
    }
}

fn is_problem(status: RootStatus) -> bool {
    matches!(
        status,
        RootStatus::Inaccessible | RootStatus::Unverifiable | RootStatus::Protected
    )
}

fn category_status(report: &CategoryReport, stop: Option<Stop>) -> CategoryStatus {
    if stop == Some(Stop::Cancelled) {
        return CategoryStatus::Cancelled;
    }
    let walked = report
        .roots
        .iter()
        .filter(|root| matches!(root.status, RootStatus::Scanned | RootStatus::Partial))
        .count();
    let problems = report
        .roots
        .iter()
        .filter(|root| is_problem(root.status))
        .count();
    if walked == 0 && problems > 0 {
        return CategoryStatus::Unavailable;
    }
    let partial = problems > 0
        || stop.is_some()
        || report
            .roots
            .iter()
            .any(|root| matches!(root.status, RootStatus::Partial | RootStatus::Pending))
        || report.depth_limited_directories > 0
        || has_unverified(report);
    if partial {
        CategoryStatus::Partial
    } else {
        CategoryStatus::Completed
    }
}

/// Something in the category could not be verified: skipped for that reason
/// or reported as `NotVerifiable`.
fn has_unverified(report: &CategoryReport) -> bool {
    report.skipped.unverified() > 0 || report.tally.not_verifiable > 0
}

fn incomplete_reasons(reports: &[CategoryReport], stop: Option<Stop>) -> Vec<IncompleteReason> {
    let mut reasons = Vec::new();
    match stop {
        Some(Stop::Cancelled) => reasons.push(IncompleteReason::Cancelled),
        Some(Stop::EntryLimit) => reasons.push(IncompleteReason::EntryLimit),
        Some(Stop::CandidateLimit) => reasons.push(IncompleteReason::CandidateLimit),
        None => {}
    }
    if reports.iter().any(|r| r.depth_limited_directories > 0) {
        reasons.push(IncompleteReason::DepthLimit);
    }
    if reports.iter().any(|r| {
        r.inaccessible_directories > 0 || r.roots.iter().any(|root| is_problem(root.status))
    }) {
        reasons.push(IncompleteReason::InaccessibleLocations);
    }
    if reports.iter().any(has_unverified) {
        reasons.push(IncompleteReason::SkippedItems);
    }
    reasons
}

/// Polling helper for tests and diagnostics: waits until the session leaves
/// the active states or the timeout expires.
#[cfg(test)]
pub fn wait_until_idle<P: ScanPlatform>(
    manager: &ScanManager<P>,
    timeout: std::time::Duration,
) -> ScanStatus {
    let deadline = Instant::now() + timeout;
    loop {
        let status = manager.status();
        if !status.state.is_active() || Instant::now() >= deadline {
            return status;
        }
        thread::sleep(std::time::Duration::from_millis(2));
    }
}

#[cfg(test)]
mod cancellation_tests {
    use super::*;

    #[test]
    fn cancellation_and_finish_are_serialized_in_both_orders() {
        for cancel_first in [true, false] {
            let session = Session::new(
                "test".into(),
                "tag".into(),
                vec![CategoryId::UserTemp],
                Limits::default(),
            );
            session.transition(ScanState::Running);
            if !cancel_first {
                session.finish(None);
            }
            let manager =
                ScanManager::new(super::super::fake::FakePlatform::new(), Limits::default());
            let session = Arc::new(session);
            *lock(&manager.slot) = Some(Arc::clone(&session));
            let status = manager.cancel("test").expect("current session");
            assert_eq!(
                status.state,
                if cancel_first {
                    ScanState::Cancelling
                } else {
                    ScanState::Completed
                }
            );
            if cancel_first {
                session.finish(None);
            }
            assert_eq!(
                session.state(),
                if cancel_first {
                    ScanState::Cancelled
                } else {
                    ScanState::Completed
                }
            );
        }
    }
}
