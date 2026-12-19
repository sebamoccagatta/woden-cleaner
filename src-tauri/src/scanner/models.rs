//! Serialized scan contract, mirrored by `src/shared/ipc/scan.ts`. Byte counts
//! are capped at 2^53 - 1 so JavaScript reads them exactly; unknown values are
//! `null`, never zero. Native identity and internal paths are never serialized.

use serde::Serialize;

use super::categories::{CategoryId, RootLocation};
use crate::safety::ProtectionReason;
use crate::system::MAX_SAFE_BYTES;

/// `FILETIME` value of 1970-01-01T00:00:00Z.
const UNIX_EPOCH_FILETIME: i64 = 116_444_736_000_000_000;
const TICKS_PER_MILLISECOND: i64 = 10_000;

/// Caps a byte count at the largest integer JavaScript represents exactly.
pub fn safe_bytes(bytes: u64) -> u64 {
    bytes.min(MAX_SAFE_BYTES)
}

/// Milliseconds since the Unix epoch, or `None` for dates before 1970.
pub fn filetime_to_unix_ms(filetime: i64) -> Option<u64> {
    filetime
        .checked_sub(UNIX_EPOCH_FILETIME)
        .filter(|ticks| *ticks >= 0)
        .and_then(|ticks| u64::try_from(ticks / TICKS_PER_MILLISECOND).ok())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DetectionReason {
    StaleTemporaryFile,
    StaleSystemTemporaryFile,
    ThumbnailCacheFile,
    ArchivedErrorReport,
    QueuedErrorReport,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RiskLevel {
    Low,
    Medium,
    /// Protected types: never disposable in a generic category.
    High,
}

/// Result of the read-only checks. It is a hint for review, not an authorization:
/// any future removal revalidates everything independently.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Eligibility {
    /// Passed every check and is a recognized disposable file.
    Eligible,
    /// Passed every check, but needs a person to look at it: its type is not
    /// recognized, or removing this name would not free its space.
    NeedsReview,
    /// Its type is never disposable in a generic category.
    Protected,
    /// Some check could not be completed; nothing is assumed about it.
    NotVerifiable,
}

impl Eligibility {
    pub const ALL: [Eligibility; 4] = [
        Eligibility::Eligible,
        Eligibility::NeedsReview,
        Eligibility::Protected,
        Eligibility::NotVerifiable,
    ];

    /// Same spelling as the serialized value.
    pub fn code(self) -> &'static str {
        match self {
            Eligibility::Eligible => "eligible",
            Eligibility::NeedsReview => "needsReview",
            Eligibility::Protected => "protected",
            Eligibility::NotVerifiable => "notVerifiable",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|value| value.code() == code)
    }

    /// Only these may ever add to a space estimate.
    pub fn counts_toward_space(self) -> bool {
        matches!(self, Eligibility::Eligible | Eligibility::NeedsReview)
    }
}

/// Why an entry is not simply `Eligible`. Serialized for the UI to explain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum EligibilityReason {
    VirtualDisk,
    Database,
    Credential,
    SensitiveConfig,
    Executable,
    NativeModule,
    Installer,
    UnrecognizedType,
    HardLinked,
    Inaccessible,
    UncertainTimestamps,
    UnknownAllocation,
    UnreadableMetadata,
}

impl From<ProtectionReason> for EligibilityReason {
    fn from(reason: ProtectionReason) -> Self {
        match reason {
            ProtectionReason::VirtualDisk => EligibilityReason::VirtualDisk,
            ProtectionReason::Database => EligibilityReason::Database,
            ProtectionReason::Credential => EligibilityReason::Credential,
            ProtectionReason::SensitiveConfig => EligibilityReason::SensitiveConfig,
            ProtectionReason::Executable => EligibilityReason::Executable,
            ProtectionReason::NativeModule => EligibilityReason::NativeModule,
            ProtectionReason::Installer => EligibilityReason::Installer,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ScanState {
    Idle,
    Running,
    Cancelling,
    Completed,
    Cancelled,
    Failed,
}

impl ScanState {
    /// Valid transitions. A new scan never reuses a session: it creates a new
    /// one that starts in `Running`. `Cancelling -> Completed` covers a cancel
    /// that arrives after the last file was already examined.
    pub fn can_become(self, next: ScanState) -> bool {
        use ScanState::*;
        matches!(
            (self, next),
            (Idle, Running)
                | (Running, Cancelling)
                | (Running, Completed)
                | (Running, Failed)
                | (Cancelling, Cancelled)
                | (Cancelling, Completed)
                | (Cancelling, Failed)
        )
    }

    pub fn is_active(self) -> bool {
        matches!(self, ScanState::Running | ScanState::Cancelling)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CategoryStatus {
    Pending,
    Running,
    Completed,
    /// Finished, but some location, directory or file could not be examined.
    Partial,
    /// No authorized location of the category could be opened.
    Unavailable,
    Cancelled,
    /// Not started because a session limit was reached first.
    Skipped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RootStatus {
    Pending,
    Scanned,
    Partial,
    Missing,
    Inaccessible,
    /// The path could not be proven safe (reparse point in the chain, not local,
    /// or it resolves somewhere else).
    Unverifiable,
    Protected,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum IncompleteReason {
    Cancelled,
    EntryLimit,
    CandidateLimit,
    DepthLimit,
    InaccessibleLocations,
    SkippedItems,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkipReason {
    Recent,
    NotAllowlisted,
    ReparsePoint,
    CloudOrOffline,
    Protected,
    InvalidName,
    UncertainMetadata,
    Vanished,
    ChangedDuringScan,
    Duplicate,
    Unsupported,
}

/// How many entries were left out, by reason.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkipCounts {
    pub recent: u64,
    pub not_allowlisted: u64,
    pub reparse_point: u64,
    pub cloud_or_offline: u64,
    pub protected: u64,
    pub invalid_name: u64,
    pub uncertain_metadata: u64,
    pub vanished: u64,
    pub changed_during_scan: u64,
    pub duplicate: u64,
    pub unsupported: u64,
}

impl SkipCounts {
    pub fn bump(&mut self, reason: SkipReason) {
        let slot = match reason {
            SkipReason::Recent => &mut self.recent,
            SkipReason::NotAllowlisted => &mut self.not_allowlisted,
            SkipReason::ReparsePoint => &mut self.reparse_point,
            SkipReason::CloudOrOffline => &mut self.cloud_or_offline,
            SkipReason::Protected => &mut self.protected,
            SkipReason::InvalidName => &mut self.invalid_name,
            SkipReason::UncertainMetadata => &mut self.uncertain_metadata,
            SkipReason::Vanished => &mut self.vanished,
            SkipReason::ChangedDuringScan => &mut self.changed_during_scan,
            SkipReason::Duplicate => &mut self.duplicate,
            SkipReason::Unsupported => &mut self.unsupported,
        };
        *slot = slot.saturating_add(1);
    }

    /// Skips caused by something the scan could not verify, as opposed to
    /// files that are simply not candidates (recent, not allowlisted, ...).
    pub fn unverified(&self) -> u64 {
        self.uncertain_metadata
            .saturating_add(self.changed_during_scan)
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    /// Opaque, generated by the backend, valid only within its session.
    pub id: String,
    pub session_id: String,
    pub category: CategoryId,
    pub name: String,
    pub display_path: String,
    pub logical_bytes: u64,
    /// `null` when it could not be determined (or was never read, for
    /// protected entries, which are not opened at all).
    pub allocated_bytes: Option<u64>,
    /// Space removing this name would free: zero with other hard links,
    /// `null` for protected and not verifiable entries, which never count.
    pub reclaimable_bytes: Option<u64>,
    /// Last write time, in milliseconds since the Unix epoch.
    pub last_modified: Option<u64>,
    /// `null` when the timestamps could not be trusted.
    pub age_days: Option<u32>,
    pub reason: DetectionReason,
    pub risk: RiskLevel,
    pub eligibility: Eligibility,
    /// `null` only for plain `Eligible` entries.
    pub eligibility_reason: Option<EligibilityReason>,
    pub hard_links: Option<u32>,
    /// Decided by the destructive policy in the backend; the frontend only
    /// displays it and never sends it back.
    pub cleanup: crate::cleanup::Authorization,
}

/// Entries and space of a category or of the whole session, by eligibility.
/// Only `Eligible` entries add to `reclaimable_bytes`; `NeedsReview` entries
/// have their own estimate; protected and not verifiable entries never add to
/// any estimate (their size is only informative, in `excluded_bytes`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntryTally {
    /// `eligible + needs_review`: the actual candidates.
    pub candidates: u64,
    pub eligible: u64,
    pub needs_review: u64,
    pub protected: u64,
    pub not_verifiable: u64,
    /// Logical size of the candidates.
    pub logical_bytes: u64,
    pub reclaimable_bytes: u64,
    pub review_bytes: u64,
    /// Logical size of protected and not verifiable entries.
    pub excluded_bytes: u64,
}

impl EntryTally {
    pub fn record(&mut self, eligibility: Eligibility, logical: u64, reclaimable: Option<u64>) {
        let add = |total: &mut u64, bytes: u64| *total = safe_bytes(total.saturating_add(bytes));
        match eligibility {
            Eligibility::Eligible => self.eligible += 1,
            Eligibility::NeedsReview => self.needs_review += 1,
            Eligibility::Protected => self.protected += 1,
            Eligibility::NotVerifiable => self.not_verifiable += 1,
        }
        if !eligibility.counts_toward_space() {
            add(&mut self.excluded_bytes, logical);
            return;
        }
        self.candidates += 1;
        add(&mut self.logical_bytes, logical);
        let bytes = reclaimable.unwrap_or(0);
        if eligibility == Eligibility::Eligible {
            add(&mut self.reclaimable_bytes, bytes);
        } else {
            add(&mut self.review_bytes, bytes);
        }
    }

    pub fn merge(&mut self, other: &EntryTally) {
        let add = |total: &mut u64, bytes: u64| *total = safe_bytes(total.saturating_add(bytes));
        self.candidates += other.candidates;
        self.eligible += other.eligible;
        self.needs_review += other.needs_review;
        self.protected += other.protected;
        self.not_verifiable += other.not_verifiable;
        add(&mut self.logical_bytes, other.logical_bytes);
        add(&mut self.reclaimable_bytes, other.reclaimable_bytes);
        add(&mut self.review_bytes, other.review_bytes);
        add(&mut self.excluded_bytes, other.excluded_bytes);
    }
}

/// What `get_scan_candidates` orders by. Every key breaks ties by discovery
/// order, so pages are stable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortKey {
    /// Logical size.
    Size,
    /// Days since the newest timestamp; unknown ages always go last.
    Age,
    Risk,
}

impl SortKey {
    pub fn from_code(code: &str) -> Option<Self> {
        match code {
            "size" => Some(SortKey::Size),
            "age" => Some(SortKey::Age),
            "risk" => Some(SortKey::Risk),
            _ => None,
        }
    }
}

/// Longest search text accepted, in characters.
pub const MAX_SEARCH_CHARS: usize = 200;

/// Search, filter and order applied by the backend to the *whole* result set
/// of a category before paging.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CandidateQuery {
    /// Lowercase text matched against the name and the path; empty matches all.
    pub search: String,
    pub eligibility: Option<Eligibility>,
    pub sort: SortKey,
    pub descending: bool,
}

impl Default for CandidateQuery {
    fn default() -> Self {
        Self {
            search: String::new(),
            eligibility: None,
            sort: SortKey::Size,
            descending: true,
        }
    }
}

impl CandidateQuery {
    /// Builds a query from untrusted input. `None` if anything is unknown, too
    /// long or contains control characters.
    pub fn parse(
        search: Option<&str>,
        eligibility: Option<&str>,
        sort: &str,
        order: &str,
    ) -> Option<Self> {
        let search = search.unwrap_or("").trim();
        if search.chars().count() > MAX_SEARCH_CHARS || search.chars().any(char::is_control) {
            return None;
        }
        let eligibility = match eligibility {
            None => None,
            Some(code) => Some(Eligibility::from_code(code)?),
        };
        let descending = match order {
            "asc" => false,
            "desc" => true,
            _ => return None,
        };
        Some(Self {
            search: search.to_lowercase(),
            eligibility,
            sort: SortKey::from_code(sort)?,
            descending,
        })
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CandidatePage {
    pub items: Vec<Candidate>,
    /// Entries matching the query, across every page.
    pub total: u32,
    pub offset: u32,
    pub limit: u32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RootReport {
    pub location: RootLocation,
    /// Canonical path once resolved; `null` if the system did not provide one.
    pub path: Option<String>,
    pub status: RootStatus,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryReport {
    pub category: CategoryId,
    pub status: CategoryStatus,
    pub files_examined: u64,
    pub directories_examined: u64,
    #[serde(flatten)]
    pub tally: EntryTally,
    pub inaccessible_directories: u64,
    pub depth_limited_directories: u64,
    pub skipped: SkipCounts,
    pub roots: Vec<RootReport>,
}

impl CategoryReport {
    pub fn new(category: CategoryId) -> Self {
        Self {
            category,
            status: CategoryStatus::Pending,
            files_examined: 0,
            directories_examined: 0,
            tally: EntryTally::default(),
            inaccessible_directories: 0,
            depth_limited_directories: 0,
            skipped: SkipCounts::default(),
            roots: category
                .roots()
                .iter()
                .map(|root| RootReport {
                    location: root.location,
                    path: None,
                    status: RootStatus::Pending,
                })
                .collect(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanTotals {
    pub files_examined: u64,
    #[serde(flatten)]
    pub tally: EntryTally,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanLimits {
    pub max_entries: u64,
    pub max_candidates: u32,
}

/// Lightweight snapshot polled by the UI while a scan runs.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanStatus {
    pub session_id: Option<String>,
    pub state: ScanState,
    pub categories: Vec<CategoryId>,
    pub current_category: Option<CategoryId>,
    pub files_examined: u64,
    pub directories_examined: u64,
    /// Eligible and needs-review entries found so far.
    pub candidates_found: u64,
    /// Estimate over `Eligible` entries only.
    pub reclaimable_bytes: u64,
    pub elapsed_ms: u64,
}

impl ScanStatus {
    pub fn idle() -> Self {
        Self {
            session_id: None,
            state: ScanState::Idle,
            categories: Vec::new(),
            current_category: None,
            files_examined: 0,
            directories_examined: 0,
            candidates_found: 0,
            reclaimable_bytes: 0,
            elapsed_ms: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanSummary {
    pub session_id: String,
    pub state: ScanState,
    /// Milliseconds since the Unix epoch.
    pub started_at: u64,
    pub duration_ms: u64,
    pub categories: Vec<CategoryReport>,
    pub totals: ScanTotals,
    /// Empty only when every selected category was examined completely.
    pub incomplete_reasons: Vec<IncompleteReason>,
    pub limits: ScanLimits,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_transitions_follow_the_session_lifecycle() {
        use ScanState::*;
        let all = [Idle, Running, Cancelling, Completed, Cancelled, Failed];
        let valid = [
            (Idle, Running),
            (Running, Cancelling),
            (Running, Completed),
            (Running, Failed),
            (Cancelling, Cancelled),
            (Cancelling, Completed),
            (Cancelling, Failed),
        ];
        for from in all {
            for to in all {
                assert_eq!(
                    from.can_become(to),
                    valid.contains(&(from, to)),
                    "{from:?} -> {to:?}"
                );
            }
        }
        assert!(Running.is_active() && Cancelling.is_active());
        assert!(
            !Idle.is_active()
                && !Completed.is_active()
                && !Cancelled.is_active()
                && !Failed.is_active()
        );
    }

    #[test]
    fn converts_filetimes_to_unix_milliseconds() {
        assert_eq!(filetime_to_unix_ms(UNIX_EPOCH_FILETIME), Some(0));
        assert_eq!(
            filetime_to_unix_ms(UNIX_EPOCH_FILETIME + 10_000_000),
            Some(1_000)
        );
        assert_eq!(filetime_to_unix_ms(UNIX_EPOCH_FILETIME - 1), None);
        assert_eq!(filetime_to_unix_ms(i64::MIN), None);
        assert!(filetime_to_unix_ms(i64::MAX).is_some());
    }

    #[test]
    fn caps_byte_counts_for_javascript() {
        assert_eq!(safe_bytes(42), 42);
        assert_eq!(safe_bytes(u64::MAX), MAX_SAFE_BYTES);
    }

    #[test]
    fn skip_counts_serialize_every_reason_in_camel_case() {
        let mut counts = SkipCounts::default();
        counts.bump(SkipReason::ChangedDuringScan);
        counts.bump(SkipReason::UncertainMetadata);
        counts.bump(SkipReason::Recent);
        assert_eq!(counts.unverified(), 2);
        let json = serde_json::to_value(&counts).expect("serializes");
        assert_eq!(json["changedDuringScan"], 1);
        assert_eq!(json["recent"], 1);
        assert_eq!(json.as_object().map(|object| object.len()), Some(11));
    }

    #[test]
    fn candidates_serialize_without_internal_identity_or_paths() {
        let candidate = Candidate {
            id: "c1".into(),
            session_id: "s".into(),
            category: CategoryId::UserTemp,
            name: "a.tmp".into(),
            display_path: r"C:\Temp\a.tmp".into(),
            logical_bytes: 10,
            allocated_bytes: None,
            reclaimable_bytes: None,
            last_modified: Some(5),
            age_days: Some(9),
            reason: DetectionReason::StaleTemporaryFile,
            risk: RiskLevel::Low,
            eligibility: Eligibility::NeedsReview,
            eligibility_reason: Some(EligibilityReason::HardLinked),
            hard_links: Some(2),
            cleanup: crate::cleanup::Authorization {
                authorizable: false,
                rule: None,
                blocked: None,
            },
        };
        let json = serde_json::to_value(&candidate).expect("serializes");
        assert_eq!(json["category"], "user-temp");
        assert_eq!(json["cleanup"]["authorizable"], false);
        assert_eq!(json["eligibility"], "needsReview");
        assert_eq!(json["eligibilityReason"], "hardLinked");
        assert_eq!(json["reason"], "staleTemporaryFile");
        assert!(json["allocatedBytes"].is_null());
        let keys: Vec<_> = json
            .as_object()
            .map(|o| o.keys().cloned().collect())
            .unwrap_or_default();
        assert!(
            !keys
                .iter()
                .any(|key| key.contains("identity") || key.contains("fileId"))
        );
    }
}
