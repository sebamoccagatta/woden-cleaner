//! Category definitions. Each category is an allowlist: a fixed set of roots
//! resolved by the operating system plus a rule that decides which files under
//! them can be reported. Categories are independent: none reads another's state.
//!
//! Age criteria (justified in `docs/SCAN.md`, "Criterios de antigüedad"):
//! a file is recent if its creation, last write *or* metadata change time is
//! newer than the threshold. Last access time is ignored on purpose: Windows may
//! not update it, and indexers or antivirus can touch it without real use.

use serde::{Deserialize, Serialize};

use super::models::{DetectionReason, RiskLevel};
use super::port::KnownBase;
use crate::safety::{ProtectionReason, protection_for};

/// 100 ns ticks per day.
const DAY: i64 = 864_000_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CategoryId {
    UserTemp,
    WindowsTemp,
    ThumbnailCache,
    ErrorReports,
}

impl CategoryId {
    /// Every category, in display and scan order.
    pub const ALL: [CategoryId; 4] = [
        CategoryId::UserTemp,
        CategoryId::WindowsTemp,
        CategoryId::ThumbnailCache,
        CategoryId::ErrorReports,
    ];

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|id| id.code() == code)
    }

    pub fn code(self) -> &'static str {
        match self {
            CategoryId::UserTemp => "user-temp",
            CategoryId::WindowsTemp => "windows-temp",
            CategoryId::ThumbnailCache => "thumbnail-cache",
            CategoryId::ErrorReports => "error-reports",
        }
    }

    pub fn index(self) -> usize {
        match self {
            CategoryId::UserTemp => 0,
            CategoryId::WindowsTemp => 1,
            CategoryId::ThumbnailCache => 2,
            CategoryId::ErrorReports => 3,
        }
    }

    pub fn roots(self) -> &'static [RootSpec] {
        match self {
            CategoryId::UserTemp => &USER_TEMP,
            CategoryId::WindowsTemp => &WINDOWS_TEMP,
            CategoryId::ThumbnailCache => &THUMBNAIL_CACHE,
            CategoryId::ErrorReports => &ERROR_REPORTS,
        }
    }
}

/// Stable code of each authorized location, shown by the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RootLocation {
    UserTemp,
    WindowsTemp,
    ExplorerCache,
    UserReportArchive,
    UserReportQueue,
    SystemReportArchive,
    SystemReportQueue,
}

impl RootLocation {
    /// The root specification this location names. Every location belongs to
    /// exactly one category, so the lookup always succeeds for known values.
    pub fn spec(self) -> Option<&'static RootSpec> {
        CategoryId::ALL
            .into_iter()
            .flat_map(|category| category.roots().iter())
            .find(|spec| spec.location == self)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Matcher {
    /// Any regular file under the root.
    AnyFile,
    /// File names `prefix*suffix`, compared case-insensitively.
    Pattern {
        prefix: &'static str,
        suffix: &'static str,
    },
    /// Files whose extension is in the list (case-insensitive).
    Extensions(&'static [&'static str]),
}

impl Matcher {
    pub fn matches(self, name: &str) -> bool {
        let lower = name.to_lowercase();
        match self {
            Matcher::AnyFile => true,
            Matcher::Pattern { prefix, suffix } => {
                lower.len() > prefix.len() + suffix.len()
                    && lower.starts_with(prefix)
                    && lower.ends_with(suffix)
            }
            Matcher::Extensions(list) => extension(&lower).is_some_and(|ext| list.contains(&ext)),
        }
    }
}

fn extension(lower_name: &str) -> Option<&str> {
    lower_name
        .rsplit_once('.')
        .map(|(_, ext)| ext)
        .filter(|ext| !ext.is_empty())
        .filter(|_| !lower_name.starts_with('.') || lower_name.matches('.').count() > 1)
}

#[derive(Debug, Clone, Copy)]
pub struct Rule {
    pub matcher: Matcher,
    pub min_age_days: u16,
    /// Levels of subdirectories walked below the root (0 = root only).
    pub max_depth: u8,
    pub reason: DetectionReason,
    /// Risk of the files the rule recognizes.
    pub risk: RiskLevel,
    /// Generic rules (`AnyFile`) only: extensions of well-known disposable
    /// formats. Any other file needs individual review.
    pub disposable_extensions: &'static [&'static str],
    /// A protection family the rule's own pattern justifies overriding, e.g.
    /// `.db` for `thumbcache_*.db` in the Explorer cache folder.
    pub exempt: Option<ProtectionReason>,
}

/// What a file name means for a rule, before any metadata is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameVerdict {
    /// Never disposable in a generic category (virtual disk, code, secrets...).
    Protected(ProtectionReason),
    /// Identified by the rule: a known disposable format or a specific pattern.
    Recognized,
    /// Allowed by the location, but its type says nothing: review individually.
    Unrecognized,
}

impl Rule {
    pub fn min_age_ticks(&self) -> i64 {
        i64::from(self.min_age_days) * DAY
    }

    /// Classifies by name only. Contents are never read, so this is a
    /// heuristic, not a proof of what the file holds: a sensitive file renamed
    /// with a known disposable extension (`dump.tmp`) is `Recognized`.
    /// `Recognized` is one input to eligibility; neither authorizes deletion.
    pub fn classify_name(&self, name: &str) -> NameVerdict {
        if let Some(reason) = protection_for(name).filter(|reason| Some(*reason) != self.exempt) {
            return NameVerdict::Protected(reason);
        }
        match self.matcher {
            Matcher::AnyFile => {
                let lower = name.to_lowercase();
                if extension(&lower).is_some_and(|ext| self.disposable_extensions.contains(&ext)) {
                    NameVerdict::Recognized
                } else {
                    NameVerdict::Unrecognized
                }
            }
            Matcher::Pattern { .. } | Matcher::Extensions(_) => NameVerdict::Recognized,
        }
    }

    pub fn risk_for(&self, verdict: NameVerdict) -> RiskLevel {
        match verdict {
            NameVerdict::Protected(_) => RiskLevel::High,
            NameVerdict::Recognized => self.risk,
            NameVerdict::Unrecognized => self.risk.max(RiskLevel::Medium),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct RootSpec {
    pub location: RootLocation,
    pub base: KnownBase,
    pub relative: &'static [&'static str],
    pub rule: Rule,
}

/// Formats temporary files are commonly written in.
const TEMP_EXTENSIONS: &[&str] = &["tmp", "temp", "log", "etl", "old", "chk"];
/// Files Windows Error Reporting writes inside a report folder.
const REPORT_EXTENSIONS: &[&str] = &[
    "wer", "dmp", "mdmp", "hdmp", "xml", "txt", "csv", "etl", "log",
];

/// Disk Cleanup removes temporary files older than 7 days; the same window is
/// used here, measured on creation, write and change times.
static USER_TEMP: [RootSpec; 1] = [RootSpec {
    location: RootLocation::UserTemp,
    base: KnownBase::LocalAppData,
    relative: &["Temp"],
    rule: Rule {
        matcher: Matcher::AnyFile,
        min_age_days: 7,
        max_depth: 12,
        reason: DetectionReason::StaleTemporaryFile,
        risk: RiskLevel::Low,
        disposable_extensions: TEMP_EXTENSIONS,
        exempt: None,
    },
}];

/// Shared by every account and by services: always medium risk. A standard
/// user usually cannot list it; that is reported, never worked around.
static WINDOWS_TEMP: [RootSpec; 1] = [RootSpec {
    location: RootLocation::WindowsTemp,
    base: KnownBase::Windows,
    relative: &["Temp"],
    rule: Rule {
        matcher: Matcher::AnyFile,
        min_age_days: 7,
        max_depth: 12,
        reason: DetectionReason::StaleSystemTemporaryFile,
        risk: RiskLevel::Medium,
        disposable_extensions: TEMP_EXTENSIONS,
        exempt: None,
    },
}];

/// Only the thumbnail databases at the top of the Explorer cache folder.
/// Explorer rewrites them while in use, so the same 7-day window keeps the
/// active ones out.
static THUMBNAIL_CACHE: [RootSpec; 1] = [RootSpec {
    location: RootLocation::ExplorerCache,
    base: KnownBase::LocalAppData,
    relative: &["Microsoft", "Windows", "Explorer"],
    rule: Rule {
        matcher: Matcher::Pattern {
            prefix: "thumbcache_",
            suffix: ".db",
        },
        min_age_days: 7,
        max_depth: 0,
        reason: DetectionReason::ThumbnailCacheFile,
        risk: RiskLevel::Low,
        disposable_extensions: &[],
        // Justified exception: Windows regenerates these databases, and they are
        // recognized by both location and exact name pattern.
        exempt: Some(ProtectionReason::Database),
    },
}];

/// Archived reports were already processed; queued ones may still be waiting
/// to be sent, so they need twice the age and carry medium risk.
static ERROR_REPORTS: [RootSpec; 4] = [
    report_root(
        RootLocation::UserReportArchive,
        KnownBase::LocalAppData,
        ARCHIVE,
        false,
    ),
    report_root(
        RootLocation::UserReportQueue,
        KnownBase::LocalAppData,
        QUEUE,
        true,
    ),
    report_root(
        RootLocation::SystemReportArchive,
        KnownBase::ProgramData,
        ARCHIVE,
        false,
    ),
    report_root(
        RootLocation::SystemReportQueue,
        KnownBase::ProgramData,
        QUEUE,
        true,
    ),
];

const ARCHIVE: &[&str] = &["Microsoft", "Windows", "WER", "ReportArchive"];
const QUEUE: &[&str] = &["Microsoft", "Windows", "WER", "ReportQueue"];

const fn report_root(
    location: RootLocation,
    base: KnownBase,
    relative: &'static [&'static str],
    queued: bool,
) -> RootSpec {
    RootSpec {
        location,
        base,
        relative,
        rule: Rule {
            matcher: Matcher::Extensions(REPORT_EXTENSIONS),
            min_age_days: if queued { 14 } else { 7 },
            max_depth: 1,
            reason: if queued {
                DetectionReason::QueuedErrorReport
            } else {
                DetectionReason::ArchivedErrorReport
            },
            risk: if queued {
                RiskLevel::Medium
            } else {
                RiskLevel::Low
            },
            disposable_extensions: &[],
            exempt: None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_round_trip_and_unknown_codes_are_rejected() {
        for id in CategoryId::ALL {
            assert_eq!(CategoryId::from_code(id.code()), Some(id));
            assert_eq!(CategoryId::ALL[id.index()], id);
            assert_eq!(
                serde_json::to_value(id).expect("serializes"),
                serde_json::Value::String(id.code().to_owned())
            );
        }
        for code in ["", "USER-TEMP", "browsers", "docker", "user-temp ", "../x"] {
            assert_eq!(CategoryId::from_code(code), None, "{code}");
        }
    }

    #[test]
    fn every_root_is_a_relative_allowlist_entry_with_valid_names() {
        for id in CategoryId::ALL {
            assert!(!id.roots().is_empty());
            for root in id.roots() {
                assert!(!root.relative.is_empty());
                for part in root.relative {
                    assert_eq!(crate::safety::validate_component(part), Ok(()));
                }
                assert!(root.rule.min_age_days >= 7);
            }
        }
    }

    #[test]
    fn report_roots_point_to_the_right_folders() {
        let paths: Vec<_> = ERROR_REPORTS
            .iter()
            .map(|root| {
                (
                    root.location,
                    root.relative.join("\\"),
                    root.rule.min_age_days,
                )
            })
            .collect();
        assert_eq!(
            paths,
            vec![
                (
                    RootLocation::UserReportArchive,
                    r"Microsoft\Windows\WER\ReportArchive".to_owned(),
                    7
                ),
                (
                    RootLocation::UserReportQueue,
                    r"Microsoft\Windows\WER\ReportQueue".to_owned(),
                    14
                ),
                (
                    RootLocation::SystemReportArchive,
                    r"Microsoft\Windows\WER\ReportArchive".to_owned(),
                    7
                ),
                (
                    RootLocation::SystemReportQueue,
                    r"Microsoft\Windows\WER\ReportQueue".to_owned(),
                    14
                ),
            ]
        );
    }

    #[test]
    fn thumbnail_pattern_matches_only_cache_databases() {
        let matcher = THUMBNAIL_CACHE[0].rule.matcher;
        for name in [
            "thumbcache_256.db",
            "THUMBCACHE_IDX.DB",
            "thumbcache_wide_alternate.db",
        ] {
            assert!(matcher.matches(name), "{name}");
        }
        for name in [
            "thumbcache_.db",
            "iconcache_256.db",
            "thumbcache_256.db.bak",
            "x.db",
        ] {
            assert!(!matcher.matches(name), "{name}");
        }
    }

    #[test]
    fn report_extensions_are_an_allowlist() {
        let matcher = ERROR_REPORTS[0].rule.matcher;
        assert!(matcher.matches("Report.wer"));
        assert!(matcher.matches("memory.HDMP"));
        assert!(!matcher.matches("tool.exe"));
        assert!(!matcher.matches("noextension"));
        assert!(!matcher.matches(".wer"));
    }

    #[test]
    fn generic_rules_separate_recognized_unrecognized_and_protected_names() {
        let rule = USER_TEMP[0].rule;
        assert_eq!(rule.classify_name("a.TMP"), NameVerdict::Recognized);
        assert_eq!(rule.classify_name("trace.etl"), NameVerdict::Recognized);
        assert_eq!(rule.classify_name("noext"), NameVerdict::Unrecognized);
        assert_eq!(rule.classify_name("photo.jpg"), NameVerdict::Unrecognized);
        assert_eq!(
            rule.classify_name("swap.vhdx"),
            NameVerdict::Protected(ProtectionReason::VirtualDisk)
        );
        assert_eq!(
            rule.classify_name("x.dll.tmp"),
            NameVerdict::Protected(ProtectionReason::Executable)
        );
        assert_eq!(rule.risk_for(NameVerdict::Recognized), RiskLevel::Low);
        assert_eq!(rule.risk_for(NameVerdict::Unrecognized), RiskLevel::Medium);
        assert_eq!(
            rule.risk_for(NameVerdict::Protected(ProtectionReason::Database)),
            RiskLevel::High
        );
        assert_eq!(
            WINDOWS_TEMP[0].rule.risk_for(NameVerdict::Recognized),
            RiskLevel::Medium
        );
        assert_eq!(rule.min_age_ticks(), 7 * DAY);
    }

    #[test]
    fn category_exceptions_are_narrow() {
        let thumbs = THUMBNAIL_CACHE[0].rule;
        // The thumbnail pattern overrides only the database family.
        assert_eq!(
            thumbs.classify_name("thumbcache_256.db"),
            NameVerdict::Recognized
        );
        assert_eq!(
            USER_TEMP[0].rule.classify_name("thumbcache_256.db"),
            NameVerdict::Protected(ProtectionReason::Database)
        );
        let reports = ERROR_REPORTS[0].rule;
        assert_eq!(reports.classify_name("Report.wer"), NameVerdict::Recognized);
        assert_eq!(
            reports.classify_name("passwords.txt"),
            NameVerdict::Protected(ProtectionReason::Credential)
        );
    }
}
