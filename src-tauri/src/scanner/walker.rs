//! Read-only traversal of one authorized root.
//!
//! Directories are listed through an open handle and children are only
//! reached by opening them again and proving they are the same object the
//! listing described (volume serial + file ID, plus final path). Nothing is
//! followed: reparse points are skipped, never resolved. The walk is
//! depth-first with an explicit stack, keeps a single directory handle open at
//! a time, and checks the cancel flag on every entry and before every pending
//! directory is opened, and the entry budget on every entry.
//!
//! Pending directories cost one path (at most 32,767 UTF-16 units) plus an
//! identity each. Every pending entry was counted against `max_entries` when
//! it was listed, so the stack is bounded by that limit, not by the tree.

use std::ops::ControlFlow;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use super::categories::{CategoryId, NameVerdict, RootLocation, RootSpec, Rule};
use super::models::{CategoryReport, Eligibility, EligibilityReason, RootStatus, SkipReason};
use super::port::{DirEntry, FileIdentity, FileTimes, FsError, ScanPlatform};
use super::store::{Found, Offer};
use crate::safety::{
    AttributeVerdict, ProtectedRoots, attr, classify_directory, classify_file, join,
    validate_component,
};

/// 100 ns ticks per day.
const DAY: i64 = 864_000_000_000;

/// Session-wide counters, read by status polls without taking any lock.
#[derive(Debug, Default)]
pub struct Progress {
    pub entries: AtomicU64,
    pub files: AtomicU64,
    pub directories: AtomicU64,
    pub candidates: AtomicU64,
    pub reclaimable: AtomicU64,
}

impl Progress {
    fn bump(counter: &AtomicU64, amount: u64) {
        counter.fetch_add(amount, Ordering::Relaxed);
    }
}

/// Why a walk stopped before the end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    Cancelled,
    EntryLimit,
    CandidateLimit,
}

pub struct Context<'a> {
    pub cancel: &'a AtomicBool,
    pub progress: &'a Progress,
    pub max_entries: u64,
    pub now: i64,
    pub protected: &'a ProtectedRoots,
}

impl Context<'_> {
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

/// One authorized root of a category, ready to walk.
pub struct RootTask<'a> {
    pub category: CategoryId,
    pub spec: &'a RootSpec,
    /// Position of the root in `CategoryReport::roots`.
    pub index: usize,
    pub path: &'a str,
}

struct Pending {
    path: String,
    identity: FileIdentity,
    depth: u8,
}

/// Walks one root with the rule of its spec. Fills `report` (including the
/// root's entry) and hands every surviving file to `offer`.
pub fn scan_root<P: ScanPlatform>(
    platform: &P,
    task: &RootTask<'_>,
    ctx: &Context<'_>,
    report: &mut CategoryReport,
    offer: &mut dyn FnMut(Found) -> Offer,
) -> (RootStatus, Option<Stop>) {
    let opened = match platform.open_root(task.path) {
        Ok(opened) => opened,
        Err(FsError::NotFound) => return (RootStatus::Missing, None),
        Err(FsError::AccessDenied | FsError::InUse) => return (RootStatus::Inaccessible, None),
        Err(_) => return (RootStatus::Unverifiable, None),
    };
    if let Some(root) = report.roots.get_mut(task.index) {
        root.path = Some(opened.canonical.clone());
    }
    if ctx.protected.contains(&opened.canonical) {
        return (RootStatus::Protected, None);
    }

    let rule = &task.spec.rule;
    let category = task.category;
    let root: Arc<str> = Arc::from(opened.canonical.as_str());
    let mut partial = false;
    let mut stack: Vec<Pending> = Vec::new();
    let mut current = Some((
        opened.dir,
        opened.canonical,
        opened.identity.volume_serial,
        0u8,
    ));

    while let Some((mut dir, dir_path, volume, depth)) = current.take() {
        if ctx.cancelled() {
            return (RootStatus::Cancelled, Some(Stop::Cancelled));
        }
        report.directories_examined += 1;
        Progress::bump(&ctx.progress.directories, 1);

        let mut stop = None;
        let listing = platform.read_dir(&mut dir, &mut |entry| {
            if ctx.cancelled() {
                stop = Some(Stop::Cancelled);
                return ControlFlow::Break(());
            }
            if ctx.progress.entries.load(Ordering::Relaxed) >= ctx.max_entries {
                stop = Some(Stop::EntryLimit);
                return ControlFlow::Break(());
            }
            Progress::bump(&ctx.progress.entries, 1);

            if entry.attributes & attr::DIRECTORY != 0 {
                if let Some(next) =
                    child_directory(&entry, &dir_path, volume, depth, rule, ctx, report)
                {
                    stack.push(next);
                }
                return ControlFlow::Continue(());
            }

            report.files_examined += 1;
            Progress::bump(&ctx.progress.files, 1);
            let place = Place {
                category,
                rule,
                location: task.spec.location,
                root: &root,
                dir_path: &dir_path,
                volume,
                depth,
            };
            let found = match evaluate_file(platform, &place, &entry, ctx) {
                Ok(found) => found,
                Err(reason) => {
                    report.skipped.bump(reason);
                    return ControlFlow::Continue(());
                }
            };
            let (eligibility, logical, reclaimable) = (
                found.eligibility,
                found.logical_bytes,
                found.reclaimable_bytes(),
            );
            match offer(found) {
                Offer::Accepted => {
                    report.tally.record(eligibility, logical, reclaimable);
                    if eligibility.counts_toward_space() {
                        Progress::bump(&ctx.progress.candidates, 1);
                    }
                    if eligibility == Eligibility::Eligible {
                        Progress::bump(&ctx.progress.reclaimable, reclaimable.unwrap_or(0));
                    }
                    ControlFlow::Continue(())
                }
                Offer::Duplicate => {
                    report.skipped.bump(SkipReason::Duplicate);
                    ControlFlow::Continue(())
                }
                Offer::Full => {
                    stop = Some(Stop::CandidateLimit);
                    ControlFlow::Break(())
                }
            }
        });
        drop(dir);

        if listing.is_err() {
            report.inaccessible_directories += 1;
            partial = true;
        }
        if let Some(stop) = stop {
            let status = if stop == Stop::Cancelled {
                RootStatus::Cancelled
            } else {
                RootStatus::Partial
            };
            return (status, Some(stop));
        }

        while let Some(next) = stack.pop() {
            // Checked before every open: a run of failing opens must not keep
            // consuming the queue after a cancel. An open already in progress
            // is not interrupted; it finishes and its result is discarded.
            if ctx.cancelled() {
                return (RootStatus::Cancelled, Some(Stop::Cancelled));
            }
            let opened = platform.open_dir(&next.path, next.identity);
            if ctx.cancelled() {
                return (RootStatus::Cancelled, Some(Stop::Cancelled));
            }
            match opened {
                Ok(opened) => {
                    // The listing's attributes may be stale: re-apply the
                    // directory policy to what the handle reports.
                    let verdict = classify_directory(opened.attributes, 0);
                    if let Some(reason) = verdict_skip(verdict) {
                        report.skipped.bump(reason);
                        continue;
                    }
                    current = Some((
                        opened.dir,
                        next.path,
                        next.identity.volume_serial,
                        next.depth,
                    ));
                    break;
                }
                Err(FsError::NotFound) => report.skipped.bump(SkipReason::Vanished),
                Err(FsError::IdentityMismatch | FsError::PathMismatch | FsError::NotADirectory) => {
                    report.skipped.bump(SkipReason::ChangedDuringScan);
                }
                Err(FsError::ReparsePoint) => report.skipped.bump(SkipReason::ReparsePoint),
                Err(_) => {
                    report.inaccessible_directories += 1;
                    partial = true;
                }
            }
        }
    }

    let status = if partial {
        RootStatus::Partial
    } else {
        RootStatus::Scanned
    };
    (status, None)
}

fn child_directory(
    entry: &DirEntry,
    dir_path: &str,
    volume: u64,
    depth: u8,
    rule: &Rule,
    ctx: &Context<'_>,
    report: &mut CategoryReport,
) -> Option<Pending> {
    let Some(name) = entry
        .name
        .as_deref()
        .filter(|name| validate_component(name).is_ok())
    else {
        report.skipped.bump(SkipReason::InvalidName);
        return None;
    };
    if let Some(reason) = verdict_skip(classify_directory(entry.attributes, entry.reparse_tag)) {
        report.skipped.bump(reason);
        return None;
    }
    if depth >= rule.max_depth {
        // Below the category's scope: only a real limit when the category
        // walks subdirectories at all.
        if rule.max_depth > 0 {
            report.depth_limited_directories += 1;
        }
        return None;
    }
    let path = join(dir_path, name);
    if ctx.protected.contains(&path) {
        report.skipped.bump(SkipReason::Protected);
        return None;
    }
    Some(Pending {
        path,
        identity: FileIdentity {
            volume_serial: volume,
            file_id: entry.file_id,
        },
        depth: depth + 1,
    })
}

/// Where a listed file lives: what `evaluate_file` needs besides the entry.
#[derive(Clone, Copy)]
struct Place<'a> {
    category: CategoryId,
    rule: &'a Rule,
    location: RootLocation,
    /// Canonical path of the authorized root the walk started from.
    root: &'a Arc<str>,
    dir_path: &'a str,
    volume: u64,
    /// Levels below the root of the directory holding the file (0 = root).
    depth: u8,
}

/// Applies every read-only check to a file and settles its eligibility.
///
/// Order matters: the cheap checks on the listing run first (name, attributes,
/// allowlist, age). Files whose name is protected are reported as `Protected`
/// without ever being opened. Only the rest are opened (for attributes only)
/// to confirm identity, path, link count and allocation; anything that cannot
/// be confirmed becomes `NotVerifiable` instead of being assumed safe. Files
/// that vanished or changed are skipped: they are no longer what was listed.
fn evaluate_file<P: ScanPlatform>(
    platform: &P,
    place: &Place<'_>,
    entry: &DirEntry,
    ctx: &Context<'_>,
) -> Result<Found, SkipReason> {
    let Place {
        category,
        rule,
        dir_path,
        volume,
        ..
    } = *place;
    let name = entry
        .name
        .as_deref()
        .filter(|name| validate_component(name).is_ok())
        .ok_or(SkipReason::InvalidName)?;
    if let Some(reason) = verdict_skip(classify_file(entry.attributes, entry.reparse_tag)) {
        return Err(reason);
    }
    if !rule.matcher.matches(name) {
        return Err(SkipReason::NotAllowlisted);
    }
    let logical = entry.logical_size.ok_or(SkipReason::UncertainMetadata)?;
    let listed_newest = check_age(entry.times, rule, ctx.now)?;

    let path = join(dir_path, name);
    if ctx.protected.contains(&path) {
        return Err(SkipReason::Protected);
    }

    let verdict = rule.classify_name(name);
    let expected = FileIdentity {
        volume_serial: volume,
        file_id: entry.file_id,
    };
    let mut found = Found {
        identity: expected,
        category,
        name: name.to_owned(),
        path,
        logical_bytes: logical,
        allocated_bytes: None,
        links: None,
        times: entry.times,
        attributes: None,
        location: place.location,
        root: Arc::clone(place.root),
        depth: place.depth,
        age_days: listed_newest.map(|newest| age_in_days(ctx.now, newest)),
        reason: rule.reason,
        risk: rule.risk_for(verdict),
        eligibility: Eligibility::NotVerifiable,
        eligibility_reason: None,
    };
    if let NameVerdict::Protected(reason) = verdict {
        found.eligibility = Eligibility::Protected;
        found.eligibility_reason = Some(reason.into());
        return Ok(found);
    }
    if listed_newest.is_none() {
        found.eligibility_reason = Some(EligibilityReason::UncertainTimestamps);
        return Ok(found);
    }

    let details = match platform.inspect_file(&found.path, expected) {
        Ok(details) => details,
        Err(FsError::AccessDenied | FsError::InUse) => {
            found.eligibility_reason = Some(EligibilityReason::Inaccessible);
            return Ok(found);
        }
        Err(FsError::Unsupported | FsError::Other) => {
            found.eligibility_reason = Some(EligibilityReason::UnreadableMetadata);
            return Ok(found);
        }
        Err(FsError::NotFound) => return Err(SkipReason::Vanished),
        Err(FsError::IdentityMismatch | FsError::PathMismatch | FsError::NotADirectory) => {
            return Err(SkipReason::ChangedDuringScan);
        }
        Err(FsError::ReparsePoint) => return Err(SkipReason::ReparsePoint),
        Err(FsError::NotLocal) => return Err(SkipReason::CloudOrOffline),
    };
    if details.delete_pending {
        return Err(SkipReason::Vanished);
    }
    if details.identity != expected
        || details.logical_size != Some(logical)
        || details.times.written != entry.times.written
        || classify_file(details.attributes, 0) != AttributeVerdict::Allowed
    {
        return Err(SkipReason::ChangedDuringScan);
    }
    found.links = Some(details.links);
    found.allocated_bytes = details.allocated_size;
    found.times = details.times;
    found.attributes = Some(details.attributes);

    // The handle is authoritative: recheck the age with its timestamps.
    let Some(newest) = check_age(details.times, rule, ctx.now)? else {
        found.age_days = None;
        found.eligibility_reason = Some(EligibilityReason::UncertainTimestamps);
        return Ok(found);
    };
    found.age_days = Some(age_in_days(ctx.now, newest));

    // `Eligible` means every check on name, location, attributes and metadata
    // passed. It says nothing about contents (never read) and is not an
    // authorization to delete: a future cleanup needs its own policies and an
    // independent revalidation right before acting.
    (found.eligibility, found.eligibility_reason) = if details.allocated_size.is_none() {
        (
            Eligibility::NotVerifiable,
            Some(EligibilityReason::UnknownAllocation),
        )
    } else if details.links > 1 {
        (
            Eligibility::NeedsReview,
            Some(EligibilityReason::HardLinked),
        )
    } else if verdict == NameVerdict::Unrecognized {
        (
            Eligibility::NeedsReview,
            Some(EligibilityReason::UnrecognizedType),
        )
    } else {
        (Eligibility::Eligible, None)
    };
    Ok(found)
}

fn age_in_days(now: i64, newest: i64) -> u32 {
    u32::try_from((now - newest) / DAY).unwrap_or(u32::MAX)
}

/// Returns the newest timestamp when the file is old enough, `None` when its
/// age cannot be known, and `Recent` as soon as any trustworthy timestamp is
/// inside the window. Unset or pre-1601 timestamps (<= 0) are untrustworthy;
/// future ones count as recent.
fn check_age(times: FileTimes, rule: &Rule, now: i64) -> Result<Option<i64>, SkipReason> {
    let threshold = now.saturating_sub(rule.min_age_ticks());
    let stamps = [times.created, times.written, times.changed];
    if stamps.iter().any(|stamp| *stamp > threshold) {
        return Err(SkipReason::Recent);
    }
    if stamps.iter().any(|stamp| *stamp <= 0) {
        return Ok(None);
    }
    Ok(stamps.into_iter().max())
}

fn verdict_skip(verdict: AttributeVerdict) -> Option<SkipReason> {
    match verdict {
        AttributeVerdict::Allowed => None,
        AttributeVerdict::ReparsePoint => Some(SkipReason::ReparsePoint),
        AttributeVerdict::CloudOrOffline => Some(SkipReason::CloudOrOffline),
        AttributeVerdict::Protected => Some(SkipReason::Protected),
        AttributeVerdict::Unsupported => Some(SkipReason::Unsupported),
    }
}
