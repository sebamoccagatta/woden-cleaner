//! Destructive authorization policy (`docs/CLEANUP.md`, "Política de
//! autorización destructiva").
//!
//! Independent of the scanner's classification: `Eligible` is only one of the
//! inputs, and every rule is re-evaluated here from facts (name, location,
//! depth, links, attributes, size, age). The planner applies it to scan
//! results; the executor applies it again to what the file's own handle
//! reports right before acting. Anything uncertain is blocked.
//!
//! Contents are never read, so a sensitive file renamed to look disposable
//! cannot be told apart from a real one. The rules compensate by being
//! narrower than the scanner's: one extension for user temporary files, an
//! older age, a size cap, single-link files only, and no shared locations.

use serde::{Deserialize, Serialize};

use crate::safety::{AttributeVerdict, ProtectionReason, classify_file, protection_for};
use crate::scanner::{DetectionReason, Eligibility, Found, RootLocation};

const MIB: u64 = 1024 * 1024;

/// A justified rule under which a file may enter a cleanup plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Rule {
    /// `*.tmp` in the user's own temporary folder, 14 days or older.
    UserTempFile,
    /// `thumbcache_*.db` at the top of the user's Explorer cache folder.
    ThumbnailCache,
    /// A file inside one archived report folder of the user's own Windows
    /// Error Reporting archive.
    ArchivedErrorReport,
}

impl Rule {
    /// Minimum age, in days, measured on the newest of the creation, write and
    /// change times.
    pub fn min_age_days(self) -> u32 {
        match self {
            Rule::UserTempFile => 14,
            Rule::ThumbnailCache | Rule::ArchivedErrorReport => 7,
        }
    }

    /// Largest logical size accepted. Large files are more likely to be
    /// something a person still wants (a download, an export).
    pub fn max_bytes(self) -> u64 {
        match self {
            Rule::UserTempFile | Rule::ThumbnailCache => 512 * MIB,
            // Full crash dumps can be large and are still disposable reports.
            Rule::ArchivedErrorReport => 4096 * MIB,
        }
    }
}

/// Why a file cannot enter a plan. Shown to the user; stable codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BlockReason {
    NeedsReview,
    Protected,
    NotVerifiable,
    /// The category is not part of this phase (Windows temporary files).
    CategoryDeferred,
    /// Error reports still in the queue may not have been sent yet.
    QueuedReport,
    /// A location shared by every account (`ProgramData`).
    SharedLocation,
    /// The rule only accepts specific names or extensions.
    TypeNotAuthorized,
    /// Not where the rule applies (wrong folder depth).
    OutsideRuleScope,
    TooRecent,
    TooLarge,
    HardLinked,
    AttributesNotAllowed,
    /// Size, links, attributes or age could not be confirmed.
    UnknownMetadata,
    /// The id does not name an entry of the session.
    UnknownCandidate,
}

/// What the frontend displays for a candidate. Decided here, never received.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Authorization {
    pub authorizable: bool,
    pub rule: Option<Rule>,
    pub blocked: Option<BlockReason>,
}

impl From<Result<Rule, BlockReason>> for Authorization {
    fn from(verdict: Result<Rule, BlockReason>) -> Self {
        match verdict {
            Ok(rule) => Self {
                authorizable: true,
                rule: Some(rule),
                blocked: None,
            },
            Err(reason) => Self {
                authorizable: false,
                rule: None,
                blocked: Some(reason),
            },
        }
    }
}

/// The facts a decision is made from. Built from a scan result, or from what
/// a handle reports when the executor revalidates.
#[derive(Debug, Clone, Copy)]
pub struct Facts<'a> {
    pub location: RootLocation,
    pub reason: DetectionReason,
    pub eligibility: Eligibility,
    pub name: &'a str,
    /// Levels below the authorized root of the folder holding the file.
    pub depth: u8,
    pub logical_bytes: u64,
    pub allocated_bytes: Option<u64>,
    pub links: Option<u32>,
    pub attributes: Option<u32>,
    pub age_days: Option<u32>,
}

impl<'a> Facts<'a> {
    pub fn of(found: &'a Found) -> Self {
        Self {
            location: found.location,
            reason: found.reason,
            eligibility: found.eligibility,
            name: &found.name,
            depth: found.depth,
            logical_bytes: found.logical_bytes,
            allocated_bytes: found.allocated_bytes,
            links: found.links,
            attributes: found.attributes,
            age_days: found.age_days,
        }
    }
}

pub fn authorization(found: &Found) -> Authorization {
    evaluate(&Facts::of(found)).into()
}

/// Settles whether a file may be removed and under which rule.
pub fn evaluate(facts: &Facts<'_>) -> Result<Rule, BlockReason> {
    match facts.eligibility {
        Eligibility::Eligible => {}
        Eligibility::NeedsReview => return Err(BlockReason::NeedsReview),
        Eligibility::Protected => return Err(BlockReason::Protected),
        Eligibility::NotVerifiable => return Err(BlockReason::NotVerifiable),
    }
    let rule = rule_for(facts)?;
    // Name protection is re-applied here instead of trusting the scanner.
    // Only the thumbnail rule may override one family, the one its exact
    // pattern justifies.
    if let Some(reason) = protection_for(facts.name) {
        let justified = rule == Rule::ThumbnailCache && reason == ProtectionReason::Database;
        if !justified {
            return Err(BlockReason::Protected);
        }
    }
    match facts.links {
        Some(1) => {}
        Some(_) => return Err(BlockReason::HardLinked),
        None => return Err(BlockReason::UnknownMetadata),
    }
    if facts.allocated_bytes.is_none() {
        return Err(BlockReason::UnknownMetadata);
    }
    match facts.attributes.map(|bits| classify_file(bits, 0)) {
        Some(AttributeVerdict::Allowed) => {}
        Some(_) => return Err(BlockReason::AttributesNotAllowed),
        None => return Err(BlockReason::UnknownMetadata),
    }
    match facts.age_days {
        Some(days) if days >= rule.min_age_days() => {}
        Some(_) => return Err(BlockReason::TooRecent),
        None => return Err(BlockReason::UnknownMetadata),
    }
    if facts.logical_bytes > rule.max_bytes() {
        return Err(BlockReason::TooLarge);
    }
    Ok(rule)
}

/// The only rule a location and name can fall under, if any.
fn rule_for(facts: &Facts<'_>) -> Result<Rule, BlockReason> {
    let lower = facts.name.to_lowercase();
    match facts.location {
        RootLocation::UserTemp => {
            if facts.reason != DetectionReason::StaleTemporaryFile {
                return Err(BlockReason::OutsideRuleScope);
            }
            // Only `.tmp`: logs, `.old` backups or `.chk` recovery files may
            // still hold something a person wants.
            if last_extension(&lower) != Some("tmp") {
                return Err(BlockReason::TypeNotAuthorized);
            }
            Ok(Rule::UserTempFile)
        }
        RootLocation::ExplorerCache => {
            let stem = lower
                .strip_prefix("thumbcache_")
                .and_then(|rest| rest.strip_suffix(".db"));
            if facts.depth != 0 || facts.reason != DetectionReason::ThumbnailCacheFile {
                return Err(BlockReason::OutsideRuleScope);
            }
            match stem {
                Some(stem)
                    if !stem.is_empty()
                        && stem.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') =>
                {
                    Ok(Rule::ThumbnailCache)
                }
                _ => Err(BlockReason::TypeNotAuthorized),
            }
        }
        RootLocation::UserReportArchive => {
            // Files live in one report folder directly under the archive.
            if facts.depth != 1 || facts.reason != DetectionReason::ArchivedErrorReport {
                return Err(BlockReason::OutsideRuleScope);
            }
            match last_extension(&lower) {
                Some(ext) if REPORT_EXTENSIONS.contains(&ext) => Ok(Rule::ArchivedErrorReport),
                _ => Err(BlockReason::TypeNotAuthorized),
            }
        }
        RootLocation::WindowsTemp => Err(BlockReason::CategoryDeferred),
        RootLocation::UserReportQueue | RootLocation::SystemReportQueue => {
            Err(BlockReason::QueuedReport)
        }
        RootLocation::SystemReportArchive => Err(BlockReason::SharedLocation),
    }
}

/// Files Windows Error Reporting writes inside a report folder.
const REPORT_EXTENSIONS: &[&str] = &[
    "wer", "dmp", "mdmp", "hdmp", "xml", "txt", "csv", "etl", "log",
];

/// Last extension of a lowercase name; a leading dot marks a hidden name,
/// not an extension.
fn last_extension(lower: &str) -> Option<&str> {
    let visible = lower.strip_prefix('.').unwrap_or(lower);
    visible
        .rsplit_once('.')
        .map(|(_, ext)| ext)
        .filter(|ext| !ext.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    const NORMAL: u32 = 0x20;

    fn facts(location: RootLocation, name: &str) -> Facts<'_> {
        let reason = match location {
            RootLocation::UserTemp => DetectionReason::StaleTemporaryFile,
            RootLocation::WindowsTemp => DetectionReason::StaleSystemTemporaryFile,
            RootLocation::ExplorerCache => DetectionReason::ThumbnailCacheFile,
            RootLocation::UserReportArchive | RootLocation::SystemReportArchive => {
                DetectionReason::ArchivedErrorReport
            }
            RootLocation::UserReportQueue | RootLocation::SystemReportQueue => {
                DetectionReason::QueuedErrorReport
            }
        };
        let depth = u8::from(matches!(
            location,
            RootLocation::UserReportArchive
                | RootLocation::SystemReportArchive
                | RootLocation::UserReportQueue
                | RootLocation::SystemReportQueue
        ));
        Facts {
            location,
            reason,
            eligibility: Eligibility::Eligible,
            name,
            depth,
            logical_bytes: 4096,
            allocated_bytes: Some(4096),
            links: Some(1),
            attributes: Some(NORMAL),
            age_days: Some(30),
        }
    }

    #[test]
    fn each_mvp_rule_authorizes_only_its_own_shape() {
        assert_eq!(
            evaluate(&facts(RootLocation::UserTemp, "~DF12AB.TMP")),
            Ok(Rule::UserTempFile)
        );
        assert_eq!(
            evaluate(&facts(RootLocation::ExplorerCache, "thumbcache_256.db")),
            Ok(Rule::ThumbnailCache)
        );
        assert_eq!(
            evaluate(&facts(RootLocation::UserReportArchive, "Report.wer")),
            Ok(Rule::ArchivedErrorReport)
        );
    }

    #[test]
    fn user_temp_accepts_tmp_only_not_every_scanner_extension() {
        for name in [
            "a.log",
            "a.etl",
            "a.old",
            "a.chk",
            "a.temp",
            "a",
            "a.tmp.bak",
        ] {
            assert_eq!(
                evaluate(&facts(RootLocation::UserTemp, name)),
                Err(BlockReason::TypeNotAuthorized),
                "{name}"
            );
        }
    }

    #[test]
    fn extension_and_age_alone_are_not_enough() {
        // Same name and age, but a protected segment, a second link, unknown
        // metadata, forbidden attributes or a large size each block it.
        assert_eq!(
            evaluate(&facts(RootLocation::UserTemp, "disk.vhdx.tmp")),
            Err(BlockReason::Protected)
        );
        let mut linked = facts(RootLocation::UserTemp, "a.tmp");
        linked.links = Some(2);
        assert_eq!(evaluate(&linked), Err(BlockReason::HardLinked));
        let mut unknown = facts(RootLocation::UserTemp, "a.tmp");
        unknown.links = None;
        assert_eq!(evaluate(&unknown), Err(BlockReason::UnknownMetadata));
        let mut no_size = facts(RootLocation::UserTemp, "a.tmp");
        no_size.allocated_bytes = None;
        assert_eq!(evaluate(&no_size), Err(BlockReason::UnknownMetadata));
        for bits in [0x1, 0x4, 0x400, 0x1000, 0x40_0000] {
            let mut flagged = facts(RootLocation::UserTemp, "a.tmp");
            flagged.attributes = Some(NORMAL | bits);
            assert_eq!(evaluate(&flagged), Err(BlockReason::AttributesNotAllowed));
        }
        let mut no_attributes = facts(RootLocation::UserTemp, "a.tmp");
        no_attributes.attributes = None;
        assert_eq!(evaluate(&no_attributes), Err(BlockReason::UnknownMetadata));
        let mut big = facts(RootLocation::UserTemp, "a.tmp");
        big.logical_bytes = 512 * MIB + 1;
        assert_eq!(evaluate(&big), Err(BlockReason::TooLarge));
    }

    #[test]
    fn the_destructive_age_is_stricter_than_the_scanner_window() {
        let mut eight_days = facts(RootLocation::UserTemp, "a.tmp");
        eight_days.age_days = Some(8);
        assert_eq!(evaluate(&eight_days), Err(BlockReason::TooRecent));
        eight_days.age_days = Some(14);
        assert_eq!(evaluate(&eight_days), Ok(Rule::UserTempFile));
        let mut unknown = facts(RootLocation::ExplorerCache, "thumbcache_32.db");
        unknown.age_days = None;
        assert_eq!(evaluate(&unknown), Err(BlockReason::UnknownMetadata));
    }

    #[test]
    fn scanner_states_other_than_eligible_are_never_authorized() {
        for (eligibility, reason) in [
            (Eligibility::NeedsReview, BlockReason::NeedsReview),
            (Eligibility::Protected, BlockReason::Protected),
            (Eligibility::NotVerifiable, BlockReason::NotVerifiable),
        ] {
            let mut entry = facts(RootLocation::UserTemp, "a.tmp");
            entry.eligibility = eligibility;
            assert_eq!(evaluate(&entry), Err(reason));
        }
    }

    #[test]
    fn deferred_locations_are_blocked_whatever_the_file() {
        assert_eq!(
            evaluate(&facts(RootLocation::WindowsTemp, "a.tmp")),
            Err(BlockReason::CategoryDeferred)
        );
        assert_eq!(
            evaluate(&facts(RootLocation::UserReportQueue, "Report.wer")),
            Err(BlockReason::QueuedReport)
        );
        assert_eq!(
            evaluate(&facts(RootLocation::SystemReportQueue, "Report.wer")),
            Err(BlockReason::QueuedReport)
        );
        assert_eq!(
            evaluate(&facts(RootLocation::SystemReportArchive, "Report.wer")),
            Err(BlockReason::SharedLocation)
        );
    }

    #[test]
    fn rules_are_bound_to_their_folder_depth_and_pattern() {
        let mut nested = facts(RootLocation::ExplorerCache, "thumbcache_256.db");
        nested.depth = 1;
        assert_eq!(evaluate(&nested), Err(BlockReason::OutsideRuleScope));
        for name in [
            "thumbcache_.db",
            "thumbcache_x.y.db",
            "iconcache_32.db",
            "other.db",
        ] {
            assert_ne!(
                evaluate(&facts(RootLocation::ExplorerCache, name)),
                Ok(Rule::ThumbnailCache),
                "{name}"
            );
        }
        let mut loose = facts(RootLocation::UserReportArchive, "Report.wer");
        loose.depth = 0;
        assert_eq!(evaluate(&loose), Err(BlockReason::OutsideRuleScope));
        assert_eq!(
            evaluate(&facts(RootLocation::UserReportArchive, "memory.bin")),
            Err(BlockReason::TypeNotAuthorized)
        );
        // The database exemption belongs to the thumbnail rule only.
        assert_eq!(
            evaluate(&facts(RootLocation::UserTemp, "cache.db.tmp")),
            Err(BlockReason::Protected)
        );
    }

    #[test]
    fn a_renamed_sensitive_file_with_a_tmp_name_is_a_documented_limit() {
        // Contents are never read: `customers.tmp` holding a database passes.
        // The narrower rules (size, age, single link) only reduce the exposure.
        assert_eq!(
            evaluate(&facts(RootLocation::UserTemp, "customers.tmp")),
            Ok(Rule::UserTempFile)
        );
    }
}
