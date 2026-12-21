//! Production authorization (`docs/CLEANUP-PRODUCTION-DESIGN.md`, "Política
//! productiva por categoría").
//!
//! Separate from `policy`, which authorizes plans and simulations. A real
//! execution would need both. Today no category can be executed for real:
//!
//! - The policy table below is closed and compiled in. No configuration,
//!   flag, argument or environment variable changes it.
//! - `ProductionCategory` has no variants, so no value of it can exist and
//!   `authorize` can never succeed. Enabling a category is a reviewed change
//!   that adds exactly one variant and flips exactly one row.
//!
//! The strict thumbnail rule (`check_thumbnail`) is evaluated during
//! simulations as information only: it never changes a simulation's result
//! and it authorizes nothing.

use serde::{Deserialize, Serialize};

use crate::scanner::{Eligibility, FileIdentity, FsError, RootLocation};

const MIB: u64 = 1024 * 1024;

/// What a category may take part in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CategoryMode {
    /// Shown by the scan; never enters a plan.
    AnalysisOnly,
    /// Plans and simulations only.
    Simulation,
    /// Could run for real under its production rule. No row uses it: a
    /// reviewed change that also adds a `ProductionCategory` variant will.
    #[allow(dead_code)]
    Production,
    /// Never enters a plan (protected, needs review or not verifiable).
    Protected,
}

/// Categories that may be executed for real. Deliberately empty: with no
/// variants, no value exists and no production permit can be built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProductionCategory {}

/// One row per location the scanner knows. Today: what `policy` already
/// allows is `Simulation`, everything else `AnalysisOnly`.
const POLICY: [(RootLocation, CategoryMode); 7] = [
    (RootLocation::UserTemp, CategoryMode::Simulation),
    (RootLocation::ExplorerCache, CategoryMode::Simulation),
    (RootLocation::UserReportArchive, CategoryMode::Simulation),
    (RootLocation::WindowsTemp, CategoryMode::AnalysisOnly),
    (RootLocation::UserReportQueue, CategoryMode::AnalysisOnly),
    (RootLocation::SystemReportQueue, CategoryMode::AnalysisOnly),
    (
        RootLocation::SystemReportArchive,
        CategoryMode::AnalysisOnly,
    ),
];

/// Mode of a location; a location missing from the table is analysis only.
pub fn mode(location: RootLocation) -> CategoryMode {
    POLICY
        .iter()
        .find(|(known, _)| *known == location)
        .map_or(CategoryMode::AnalysisOnly, |(_, mode)| *mode)
}

/// Mode of one scanned file: anything the scan did not find eligible is
/// protected, whatever its location.
pub fn mode_of(eligibility: Eligibility, location: RootLocation) -> CategoryMode {
    if eligibility == Eligibility::Eligible {
        mode(location)
    } else {
        CategoryMode::Protected
    }
}

impl CategoryMode {
    /// Whether a plan (and so a simulation) may include such a file.
    pub fn allows_simulation(self) -> bool {
        matches!(self, CategoryMode::Simulation | CategoryMode::Production)
    }
}

/// Whether a plan may include eligible files of this location.
#[cfg(test)]
pub fn allows_simulation(location: RootLocation) -> bool {
    mode(location).allows_simulation()
}

/// Why a file could not be executed for real. Stable codes shown to the user,
/// and persisted in production records (`skip`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProductionBlock {
    /// No category is enabled for real execution.
    CategoryNotEnabled,
    /// Not where the rule applies (location or depth).
    OutsideRuleScope,
    /// Not one of the closed list of names (`thumbcache_idx.db` included).
    NameNotAuthorized,
    IdentityChanged,
    HardLinked,
    AttributesNotAllowed,
    UnknownMetadata,
    TooRecent,
    TooLarge,
    /// The plan has no recorded identity for the root.
    RootUnverified,
    /// The root opened now is not the folder the plan recorded.
    RootIdentityMismatch,
    /// Not an NTFS volume on a fixed local drive.
    UnsupportedVolume,
    /// The header could not be read through the file's handle.
    HeaderUnreadable,
    /// Fewer bytes than a complete header.
    HeaderTruncated,
    /// The header is not the known thumbnail cache format for that name.
    FormatNotRecognized,
}

/// What the strict rule says about one file, attached to simulation items.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProductionVerdict {
    /// The strict rule accepts the file.
    pub rule_satisfied: bool,
    /// The first reason a real execution would not delete it.
    pub blocked: Option<ProductionBlock>,
    /// A real execution is available for this file. Always `false` today.
    pub available: bool,
}

impl ProductionVerdict {
    pub fn new(
        rule: Result<(), ProductionBlock>,
        category: Result<ProductionCategory, ProductionBlock>,
    ) -> Self {
        match (rule, category) {
            (Err(block), _) => Self {
                rule_satisfied: false,
                blocked: Some(block),
                available: false,
            },
            (Ok(()), Err(block)) => Self {
                rule_satisfied: true,
                blocked: Some(block),
                available: false,
            },
            (Ok(()), Ok(category)) => match category {},
        }
    }
}

/// Production authorization of a location. Fails for every location: the
/// table has no `Production` row and `ProductionCategory` has no variants.
pub fn authorize(location: RootLocation) -> Result<ProductionCategory, ProductionBlock> {
    match mode(location) {
        CategoryMode::Production => {
            category_for(location).ok_or(ProductionBlock::CategoryNotEnabled)
        }
        _ => Err(ProductionBlock::CategoryNotEnabled),
    }
}

/// The production category of a location. None exists.
fn category_for(_location: RootLocation) -> Option<ProductionCategory> {
    None
}

/// Locations with a strict production rule (evaluated in simulations).
pub fn has_production_rule(location: RootLocation) -> bool {
    location == RootLocation::ExplorerCache
}

/// The part of the strict rule known when a plan is consumed, before any
/// file is opened: location, depth and the closed list of names. The rest is
/// checked through each file's handle during the execution.
pub fn within_rule_scope(location: RootLocation, depth: u8, name: &str) -> bool {
    has_production_rule(location) && depth == 0 && expected_cache_type(name).is_some()
}

/// Bytes read from the start of a thumbnail cache file. Nothing after them.
pub const HEADER_LEN: usize = 24;

/// The closed list of thumbnail cache names (`thumbcache_idx.db` excluded)
/// and the cache type each one's header carries in format version 32.
pub const THUMBNAIL_NAMES: [(&str, u32); 14] = [
    ("thumbcache_16.db", 0),
    ("thumbcache_32.db", 1),
    ("thumbcache_48.db", 2),
    ("thumbcache_96.db", 3),
    ("thumbcache_256.db", 4),
    ("thumbcache_768.db", 5),
    ("thumbcache_1280.db", 6),
    ("thumbcache_1920.db", 7),
    ("thumbcache_2560.db", 8),
    ("thumbcache_sr.db", 9),
    ("thumbcache_wide.db", 10),
    ("thumbcache_exif.db", 11),
    ("thumbcache_wide_alternate.db", 12),
    ("thumbcache_custom_stream.db", 13),
];

const SIGNATURE: &[u8; 4] = b"CMMM";
/// Windows 10 and 11. Any other version is not recognized.
const FORMAT_VERSION: u32 = 32;
const MIN_AGE_DAYS: u32 = 7;
const MAX_BYTES: u64 = 512 * MIB;
const ARCHIVE: u32 = 0x20;
const NORMAL: u32 = 0x80;
const NOT_CONTENT_INDEXED: u32 = 0x2000;

/// The verified root folder, read from its own handle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RootFacts {
    pub identity: FileIdentity,
    /// The volume's file system is exactly `NTFS`.
    pub ntfs: bool,
    /// A fixed local drive (not removable, network or `subst`).
    pub local_fixed: bool,
}

/// Everything the strict rule looks at, read through the file's handle.
#[derive(Debug, Clone, Copy)]
pub struct ThumbnailFacts<'a> {
    pub location: RootLocation,
    pub name: &'a str,
    pub depth: u8,
    pub identity_matches: bool,
    pub links: u32,
    pub attributes: u32,
    pub logical_bytes: Option<u64>,
    pub allocated_bytes: Option<u64>,
    pub age_days: Option<u32>,
    /// Root identity recorded when the plan was built.
    pub recorded_root: Option<FileIdentity>,
    pub root: Result<RootFacts, FsError>,
    /// The first bytes of the file (up to `HEADER_LEN`).
    pub header: Result<&'a [u8], FsError>,
}

/// Cache type a name's header must carry, if the name is on the list.
pub fn expected_cache_type(name: &str) -> Option<u32> {
    THUMBNAIL_NAMES
        .iter()
        .find(|(known, _)| known.eq_ignore_ascii_case(name))
        .map(|(_, cache_type)| *cache_type)
}

/// The strict production rule for the thumbnail cache. Anything unknown
/// blocks.
pub fn check_thumbnail(facts: &ThumbnailFacts<'_>) -> Result<(), ProductionBlock> {
    if facts.location != RootLocation::ExplorerCache || facts.depth != 0 {
        return Err(ProductionBlock::OutsideRuleScope);
    }
    let cache_type = expected_cache_type(facts.name).ok_or(ProductionBlock::NameNotAuthorized)?;
    if !facts.identity_matches {
        return Err(ProductionBlock::IdentityChanged);
    }
    if facts.links != 1 {
        return Err(ProductionBlock::HardLinked);
    }
    if !attributes_allowed(facts.attributes) {
        return Err(ProductionBlock::AttributesNotAllowed);
    }
    let (Some(logical), Some(_), Some(age)) =
        (facts.logical_bytes, facts.allocated_bytes, facts.age_days)
    else {
        return Err(ProductionBlock::UnknownMetadata);
    };
    if age < MIN_AGE_DAYS {
        return Err(ProductionBlock::TooRecent);
    }
    if logical > MAX_BYTES {
        return Err(ProductionBlock::TooLarge);
    }
    let recorded = facts.recorded_root.ok_or(ProductionBlock::RootUnverified)?;
    let root = facts.root.map_err(|_| ProductionBlock::RootUnverified)?;
    if root.identity != recorded {
        return Err(ProductionBlock::RootIdentityMismatch);
    }
    if !root.ntfs || !root.local_fixed {
        return Err(ProductionBlock::UnsupportedVolume);
    }
    let header = facts
        .header
        .map_err(|_| ProductionBlock::HeaderUnreadable)?;
    check_header(cache_type, header, logical)
}

/// Only bits of `ARCHIVE | NOT_CONTENT_INDEXED` (at least one), or exactly
/// `NORMAL`. Everything else (hidden, system, read-only, reparse, offline,
/// cloud, temporary, compressed, encrypted...) blocks.
fn attributes_allowed(attributes: u32) -> bool {
    let known = ARCHIVE | NOT_CONTENT_INDEXED;
    attributes == NORMAL || (attributes != 0 && attributes & !known == 0)
}

/// Validates a 24-byte format-32 header (`docs/CLEANUP-PRODUCTION-DESIGN.md`,
/// "Reconocimiento del formato"). Signature, version and cache type follow
/// public reverse-engineering documentation; the last three fields are
/// checked against the values observed on Windows 11 build 26300, not
/// against a specification. A valid header does not prove legitimacy: it
/// only rules out files that are clearly something else.
pub fn check_header(cache_type: u32, header: &[u8], logical: u64) -> Result<(), ProductionBlock> {
    if header.len() < HEADER_LEN || logical < HEADER_LEN as u64 {
        return Err(ProductionBlock::HeaderTruncated);
    }
    let field = |offset: usize| {
        let mut bytes = [0u8; 4];
        bytes.copy_from_slice(&header[offset..offset + 4]);
        u32::from_le_bytes(bytes)
    };
    let header_len = HEADER_LEN as u32;
    let recognized = &header[..4] == SIGNATURE
        && field(4) == FORMAT_VERSION
        && field(8) == cache_type
        && field(12) == 0
        && field(16) == header_len
        && field(20) >= header_len
        && u64::from(field(20)) <= logical;
    if recognized {
        Ok(())
    } else {
        Err(ProductionBlock::FormatNotRecognized)
    }
}

#[cfg(test)]
pub fn thumbnail_header(cache_type: u32, used: u32) -> [u8; HEADER_LEN] {
    let mut header = [0u8; HEADER_LEN];
    header[..4].copy_from_slice(SIGNATURE);
    header[4..8].copy_from_slice(&FORMAT_VERSION.to_le_bytes());
    header[8..12].copy_from_slice(&cache_type.to_le_bytes());
    header[16..20].copy_from_slice(&(HEADER_LEN as u32).to_le_bytes());
    header[20..24].copy_from_slice(&used.to_le_bytes());
    header
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cleanup::policy::{self, Facts};
    use crate::scanner::DetectionReason;

    const ROOT: FileIdentity = FileIdentity {
        volume_serial: 9,
        file_id: [1; 16],
    };

    fn root() -> Result<RootFacts, FsError> {
        Ok(RootFacts {
            identity: ROOT,
            ntfs: true,
            local_fixed: true,
        })
    }

    fn facts<'a>(name: &'a str, header: &'a [u8]) -> ThumbnailFacts<'a> {
        ThumbnailFacts {
            location: RootLocation::ExplorerCache,
            name,
            depth: 0,
            identity_matches: true,
            links: 1,
            attributes: ARCHIVE | NOT_CONTENT_INDEXED,
            logical_bytes: Some(4096),
            allocated_bytes: Some(4096),
            age_days: Some(30),
            recorded_root: Some(ROOT),
            root: root(),
            header: Ok(header),
        }
    }

    /// Compiles only while `ProductionCategory` has no variants: adding one
    /// breaks this test on purpose, so enabling a category is never silent.
    #[test]
    fn production_category_has_no_variants() {
        fn absurd(category: ProductionCategory) -> ! {
            match category {}
        }
        let _ = absurd;
        assert_eq!(size_of::<ProductionCategory>(), 0);
    }

    #[test]
    fn files_the_scan_did_not_find_eligible_are_protected() {
        for eligibility in [
            Eligibility::NeedsReview,
            Eligibility::Protected,
            Eligibility::NotVerifiable,
        ] {
            let mode = mode_of(eligibility, RootLocation::UserTemp);
            assert_eq!(mode, CategoryMode::Protected);
            assert!(!mode.allows_simulation());
        }
        assert!(mode_of(Eligibility::Eligible, RootLocation::UserTemp).allows_simulation());
        assert!(!mode_of(Eligibility::Eligible, RootLocation::WindowsTemp).allows_simulation());
    }

    #[test]
    fn no_location_is_production_and_none_can_be_authorized() {
        for (location, mode) in POLICY {
            assert_ne!(mode, CategoryMode::Production, "{location:?}");
            assert_eq!(
                authorize(location).err(),
                Some(ProductionBlock::CategoryNotEnabled)
            );
        }
    }

    #[test]
    fn the_table_keeps_todays_behavior_for_every_location() {
        let locations = [
            RootLocation::UserTemp,
            RootLocation::WindowsTemp,
            RootLocation::ExplorerCache,
            RootLocation::UserReportArchive,
            RootLocation::UserReportQueue,
            RootLocation::SystemReportArchive,
            RootLocation::SystemReportQueue,
        ];
        for location in locations {
            assert_eq!(
                POLICY
                    .iter()
                    .filter(|(known, _)| *known == location)
                    .count(),
                1,
                "{location:?}"
            );
            // A location the simulation policy can authorize is exactly one
            // the table lets into plans.
            let spec = location.spec().expect("spec");
            let name = match location {
                RootLocation::UserTemp | RootLocation::WindowsTemp => "a.tmp",
                RootLocation::ExplorerCache => "thumbcache_256.db",
                _ => "report.wer",
            };
            let depth = u8::from(matches!(
                location,
                RootLocation::UserReportArchive
                    | RootLocation::SystemReportArchive
                    | RootLocation::UserReportQueue
                    | RootLocation::SystemReportQueue
            ));
            let verdict = policy::evaluate(&Facts {
                location,
                reason: spec.rule.reason,
                eligibility: Eligibility::Eligible,
                name,
                depth,
                logical_bytes: 10,
                allocated_bytes: Some(10),
                links: Some(1),
                attributes: Some(ARCHIVE),
                age_days: Some(60),
            });
            assert_eq!(verdict.is_ok(), allows_simulation(location), "{location:?}");
        }
        assert_eq!(spec_reason(), DetectionReason::ThumbnailCacheFile);
    }

    fn spec_reason() -> DetectionReason {
        RootLocation::ExplorerCache
            .spec()
            .expect("spec")
            .rule
            .reason
    }

    #[test]
    fn recognizes_every_listed_name_with_its_own_cache_type() {
        for (name, cache_type) in THUMBNAIL_NAMES {
            let header = thumbnail_header(cache_type, 2048);
            assert_eq!(check_thumbnail(&facts(name, &header)), Ok(()), "{name}");
            let upper = name.to_uppercase();
            assert_eq!(check_thumbnail(&facts(&upper, &header)), Ok(()), "{name}");
            // Another name's header is another format for this name.
            let other = thumbnail_header((cache_type + 1) % 14, 2048);
            assert_eq!(
                check_thumbnail(&facts(name, &other)),
                Err(ProductionBlock::FormatNotRecognized),
                "{name}"
            );
        }
    }

    #[test]
    fn the_index_and_unlisted_names_are_not_authorized() {
        let header = thumbnail_header(4, 24);
        for name in [
            "thumbcache_idx.db",
            "thumbcache_1024.db",
            "thumbcache_256.db.bak",
            "thumbcache_.db",
            "iconcache_256.db",
            "thumbcache_256",
            "ExplorerStartupLog.etl",
        ] {
            assert_eq!(
                check_thumbnail(&facts(name, &header)),
                Err(ProductionBlock::NameNotAuthorized),
                "{name}"
            );
        }
        assert_eq!(expected_cache_type("thumbcache_idx.db"), None);
    }

    #[test]
    fn truncated_and_unknown_headers_are_refused() {
        let good = thumbnail_header(4, 24);
        let cases: Vec<(Vec<u8>, ProductionBlock)> = vec![
            (Vec::new(), ProductionBlock::HeaderTruncated),
            (good[..23].to_vec(), ProductionBlock::HeaderTruncated),
            (b"IMMM".repeat(6), ProductionBlock::FormatNotRecognized),
            (
                b"PK\x03\x04".repeat(6),
                ProductionBlock::FormatNotRecognized,
            ),
        ];
        for (header, expected) in cases {
            assert_eq!(
                check_thumbnail(&facts("thumbcache_256.db", &header)),
                Err(expected)
            );
        }
        let mutate = |offset: usize, value: u32| {
            let mut header = good;
            header[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
            header
        };
        for header in [
            mutate(4, 31),    // Windows 8.1 format: no evidence, not recognized
            mutate(4, 33),    // unknown future version
            mutate(12, 24),   // observed always 0
            mutate(16, 0),    // observed always 24
            mutate(20, 23),   // inside the header
            mutate(20, 4097), // past the end of the file
        ] {
            assert_eq!(
                check_thumbnail(&facts("thumbcache_256.db", &header)),
                Err(ProductionBlock::FormatNotRecognized)
            );
        }
        // A file shorter than its header.
        let mut short = facts("thumbcache_256.db", &good);
        short.logical_bytes = Some(10);
        assert_eq!(
            check_thumbnail(&short),
            Err(ProductionBlock::HeaderTruncated)
        );
        let mut unreadable = facts("thumbcache_256.db", &good);
        unreadable.header = Err(FsError::InUse);
        assert_eq!(
            check_thumbnail(&unreadable),
            Err(ProductionBlock::HeaderUnreadable)
        );
    }

    #[test]
    fn wrong_roots_identities_and_volumes_are_refused() {
        let header = thumbnail_header(4, 24);
        let base = facts("thumbcache_256.db", &header);
        let other = FileIdentity {
            volume_serial: 9,
            file_id: [2; 16],
        };
        let cases = [
            (
                ThumbnailFacts {
                    recorded_root: None,
                    ..base
                },
                ProductionBlock::RootUnverified,
            ),
            (
                ThumbnailFacts {
                    root: Err(FsError::ReparsePoint),
                    ..base
                },
                ProductionBlock::RootUnverified,
            ),
            (
                ThumbnailFacts {
                    recorded_root: Some(other),
                    ..base
                },
                ProductionBlock::RootIdentityMismatch,
            ),
            (
                ThumbnailFacts {
                    root: Ok(RootFacts {
                        identity: ROOT,
                        ntfs: false,
                        local_fixed: true,
                    }),
                    ..base
                },
                ProductionBlock::UnsupportedVolume,
            ),
            (
                ThumbnailFacts {
                    root: Ok(RootFacts {
                        identity: ROOT,
                        ntfs: true,
                        local_fixed: false,
                    }),
                    ..base
                },
                ProductionBlock::UnsupportedVolume,
            ),
            (
                ThumbnailFacts {
                    identity_matches: false,
                    ..base
                },
                ProductionBlock::IdentityChanged,
            ),
            (
                ThumbnailFacts {
                    location: RootLocation::UserTemp,
                    ..base
                },
                ProductionBlock::OutsideRuleScope,
            ),
            (
                ThumbnailFacts { depth: 1, ..base },
                ProductionBlock::OutsideRuleScope,
            ),
        ];
        for (facts, expected) in cases {
            assert_eq!(check_thumbnail(&facts), Err(expected));
        }
    }

    #[test]
    fn attributes_links_age_and_size_follow_the_strict_rule() {
        let header = thumbnail_header(4, 24);
        let base = facts("thumbcache_256.db", &header);
        for attributes in [ARCHIVE, NOT_CONTENT_INDEXED, NORMAL] {
            assert_eq!(
                check_thumbnail(&ThumbnailFacts { attributes, ..base }),
                Ok(())
            );
        }
        for attributes in [
            0,
            0x1,                 // read-only
            0x2 | ARCHIVE,       // hidden
            0x4 | ARCHIVE,       // system
            0x100 | ARCHIVE,     // temporary
            0x800 | ARCHIVE,     // compressed
            0x4000 | ARCHIVE,    // encrypted
            0x40_0000 | ARCHIVE, // recall on data access
            NORMAL | ARCHIVE,
        ] {
            assert_eq!(
                check_thumbnail(&ThumbnailFacts { attributes, ..base }),
                Err(ProductionBlock::AttributesNotAllowed),
                "{attributes:#x}"
            );
        }
        let cases = [
            (
                ThumbnailFacts { links: 2, ..base },
                ProductionBlock::HardLinked,
            ),
            (
                ThumbnailFacts {
                    age_days: Some(6),
                    ..base
                },
                ProductionBlock::TooRecent,
            ),
            (
                ThumbnailFacts {
                    age_days: None,
                    ..base
                },
                ProductionBlock::UnknownMetadata,
            ),
            (
                ThumbnailFacts {
                    allocated_bytes: None,
                    ..base
                },
                ProductionBlock::UnknownMetadata,
            ),
            (
                ThumbnailFacts {
                    logical_bytes: Some(MAX_BYTES + 1),
                    ..base
                },
                ProductionBlock::TooLarge,
            ),
        ];
        for (facts, expected) in cases {
            assert_eq!(check_thumbnail(&facts), Err(expected));
        }
    }

    #[test]
    fn a_satisfied_rule_is_still_not_available() {
        let verdict = ProductionVerdict::new(Ok(()), authorize(RootLocation::ExplorerCache));
        assert_eq!(
            verdict,
            ProductionVerdict {
                rule_satisfied: true,
                blocked: Some(ProductionBlock::CategoryNotEnabled),
                available: false,
            }
        );
        let verdict = ProductionVerdict::new(
            Err(ProductionBlock::TooRecent),
            authorize(RootLocation::ExplorerCache),
        );
        assert!(!verdict.rule_satisfied && !verdict.available);
        assert_eq!(verdict.blocked, Some(ProductionBlock::TooRecent));
    }
}
