//! In-memory entry store of one session. It deduplicates by native identity
//! (hard links of the same physical file are kept once), enforces the entry
//! limit, and answers search/filter/sort queries over the *whole* result set of
//! a category before cutting a page.

use std::cmp::{Ordering, Reverse};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use super::categories::{CategoryId, RootLocation};
use super::models::{
    Candidate, CandidatePage, CandidateQuery, DetectionReason, Eligibility, EligibilityReason,
    RiskLevel, SortKey, filetime_to_unix_ms, safe_bytes,
};
use super::port::{FileIdentity, FileTimes};

/// A file the walker decided to report, with its eligibility already settled.
#[derive(Debug, Clone)]
pub struct Found {
    pub identity: FileIdentity,
    pub category: CategoryId,
    pub name: String,
    pub path: String,
    pub logical_bytes: u64,
    /// `None` when unknown or never read (protected entries are not opened).
    pub allocated_bytes: Option<u64>,
    /// `None` when the file was not opened.
    pub links: Option<u32>,
    /// From the file's own handle when it was opened, else from the listing.
    pub times: FileTimes,
    /// Attributes read through the file's handle; `None` when not opened.
    pub attributes: Option<u32>,
    /// Authorized root the file was found under, and its canonical path.
    pub location: RootLocation,
    pub root: Arc<str>,
    /// Levels below the root of the directory holding the file (0 = root).
    pub depth: u8,
    /// `None` when the timestamps could not be trusted.
    pub age_days: Option<u32>,
    pub reason: DetectionReason,
    pub risk: RiskLevel,
    pub eligibility: Eligibility,
    pub eligibility_reason: Option<EligibilityReason>,
}

impl Found {
    /// Space removing this name would free. Removing one name of a
    /// multiply-linked file frees nothing; protected and not verifiable
    /// entries never count, so they have no estimate at all.
    pub fn reclaimable_bytes(&self) -> Option<u64> {
        if !self.eligibility.counts_toward_space() {
            None
        } else if self.links.is_some_and(|links| links > 1) {
            Some(0)
        } else {
            self.allocated_bytes
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Offer {
    Accepted,
    Duplicate,
    Full,
}

struct Stored {
    sequence: u32,
    /// Lowercase path (it ends with the name), searched by queries.
    haystack: String,
    found: Found,
}

pub struct CandidateStore {
    tag: String,
    capacity: usize,
    len: usize,
    seen: HashSet<FileIdentity>,
    lists: [Vec<Stored>; CategoryId::ALL.len()],
    /// Sequence -> (category index, position), rebuilt once the order is final.
    index: HashMap<u32, (usize, usize)>,
}

impl CandidateStore {
    pub fn new(tag: String, capacity: usize) -> Self {
        Self {
            tag,
            capacity,
            len: 0,
            seen: HashSet::new(),
            lists: Default::default(),
            index: HashMap::new(),
        }
    }

    pub fn offer(&mut self, found: Found) -> Offer {
        if self.seen.contains(&found.identity) {
            return Offer::Duplicate;
        }
        if self.len >= self.capacity {
            return Offer::Full;
        }
        let Ok(sequence) = u32::try_from(self.len) else {
            return Offer::Full;
        };
        self.seen.insert(found.identity);
        self.len += 1;
        let haystack = found.path.to_lowercase();
        self.lists[found.category.index()].push(Stored {
            sequence,
            haystack,
            found,
        });
        Offer::Accepted
    }

    /// Keeps the default order (largest first) ready, so the common query
    /// only filters.
    /// Drops every entry and the dedup set, releasing their memory. Used when
    /// a session fails and its partial results cannot be trusted.
    pub fn clear(&mut self) {
        self.len = 0;
        self.seen = HashSet::new();
        self.index = HashMap::new();
        for list in &mut self.lists {
            *list = Vec::new();
        }
    }

    pub fn sort_for_review(&mut self) {
        for list in &mut self.lists {
            list.sort_by_key(|stored| (Reverse(stored.found.logical_bytes), stored.sequence));
        }
        self.index = self
            .lists
            .iter()
            .enumerate()
            .flat_map(|(category, list)| {
                list.iter()
                    .enumerate()
                    .map(move |(position, stored)| (stored.sequence, (category, position)))
            })
            .collect();
    }

    /// The entry an opaque candidate id names, if it belongs to this store.
    /// Ids are `tag + hex sequence`; anything else, or an unknown sequence,
    /// is `None`. Only valid once the order is final (`sort_for_review`).
    pub fn lookup(&self, id: &str) -> Option<&Found> {
        let hex = id.strip_prefix(self.tag.as_str())?;
        if hex.is_empty() || hex.len() > 8 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let sequence = u32::from_str_radix(hex, 16).ok()?;
        let (category, position) = *self.index.get(&sequence)?;
        let stored = self.lists.get(category)?.get(position)?;
        (stored.sequence == sequence).then_some(&stored.found)
    }

    fn id_of(&self, stored: &Stored) -> String {
        format!("{}{:x}", self.tag, stored.sequence)
    }

    /// Entries matching `query` in a category, across every page.
    #[cfg(test)]
    pub fn count(&self, category: CategoryId, query: &CandidateQuery) -> usize {
        self.lists[category.index()]
            .iter()
            .filter(|stored| matches(stored, query))
            .count()
    }

    /// Filters the whole category, orders the survivors and cuts one page.
    /// Only indices are sorted: entries are never copied until serialized.
    pub fn page(
        &self,
        session_id: &str,
        category: CategoryId,
        query: &CandidateQuery,
        offset: u32,
        limit: u32,
    ) -> CandidatePage {
        let list = &self.lists[category.index()];
        let mut selected: Vec<&Stored> = list
            .iter()
            .filter(|stored| matches(stored, query))
            .collect();
        selected.sort_by(|a, b| compare(a, b, query));
        let total = u32::try_from(selected.len()).unwrap_or(u32::MAX);
        let items = selected
            .into_iter()
            .skip(offset as usize)
            .take(limit as usize)
            .map(|stored| self.to_candidate(session_id, stored))
            .collect();
        CandidatePage {
            items,
            total,
            offset,
            limit,
        }
    }

    fn to_candidate(&self, session_id: &str, stored: &Stored) -> Candidate {
        let found = &stored.found;
        Candidate {
            id: self.id_of(stored),
            session_id: session_id.to_owned(),
            category: found.category,
            name: found.name.clone(),
            display_path: found.path.clone(),
            logical_bytes: safe_bytes(found.logical_bytes),
            allocated_bytes: found.allocated_bytes.map(safe_bytes),
            reclaimable_bytes: found.reclaimable_bytes().map(safe_bytes),
            last_modified: filetime_to_unix_ms(found.times.written),
            age_days: found.age_days,
            reason: found.reason,
            risk: found.risk,
            eligibility: found.eligibility,
            eligibility_reason: found.eligibility_reason,
            hard_links: found.links,
            cleanup: crate::cleanup::authorization(found),
        }
    }
}

fn matches(stored: &Stored, query: &CandidateQuery) -> bool {
    query
        .eligibility
        .is_none_or(|wanted| stored.found.eligibility == wanted)
        && (query.search.is_empty() || stored.haystack.contains(&query.search))
}

fn compare(a: &Stored, b: &Stored, query: &CandidateQuery) -> Ordering {
    let directed = |ordering: Ordering| {
        if query.descending {
            ordering.reverse()
        } else {
            ordering
        }
    };
    let primary = match query.sort {
        SortKey::Size => directed(a.found.logical_bytes.cmp(&b.found.logical_bytes)),
        SortKey::Risk => directed(a.found.risk.cmp(&b.found.risk))
            .then_with(|| b.found.logical_bytes.cmp(&a.found.logical_bytes)),
        // Unknown ages go last in both directions: they are not "newest" nor
        // "oldest", only unknown.
        SortKey::Age => match (a.found.age_days, b.found.age_days) {
            (Some(x), Some(y)) => directed(x.cmp(&y)),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        },
    };
    primary.then_with(|| a.sequence.cmp(&b.sequence))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn found(id: u8, category: CategoryId, allocated: Option<u64>, links: u32) -> Found {
        Found {
            identity: FileIdentity {
                volume_serial: 7,
                file_id: [id; 16],
            },
            category,
            name: format!("f{id}.tmp"),
            path: format!(r"C:\Temp\f{id}.tmp"),
            logical_bytes: u64::from(id) * 10,
            allocated_bytes: allocated,
            links: Some(links),
            times: FileTimes::default(),
            attributes: Some(0x20),
            location: RootLocation::UserTemp,
            root: Arc::from(r"C:\Temp"),
            depth: 0,
            age_days: Some(30),
            reason: DetectionReason::StaleTemporaryFile,
            risk: RiskLevel::Low,
            eligibility: if links > 1 {
                Eligibility::NeedsReview
            } else {
                Eligibility::Eligible
            },
            eligibility_reason: (links > 1).then_some(EligibilityReason::HardLinked),
        }
    }

    fn all() -> CandidateQuery {
        CandidateQuery::default()
    }

    fn names(page: &CandidatePage) -> Vec<&str> {
        page.items.iter().map(|c| c.name.as_str()).collect()
    }

    #[test]
    fn deduplicates_the_same_physical_file() {
        let mut store = CandidateStore::new("t-".into(), 10);
        assert_eq!(
            store.offer(found(1, CategoryId::UserTemp, Some(4096), 1)),
            Offer::Accepted
        );
        let mut alias = found(1, CategoryId::UserTemp, Some(4096), 1);
        alias.path = r"C:\Temp\other-name.tmp".into();
        assert_eq!(store.offer(alias), Offer::Duplicate);
        // Same file ID on another volume is a different file.
        let mut other_volume = found(1, CategoryId::UserTemp, Some(4096), 1);
        other_volume.identity.volume_serial = 8;
        assert_eq!(store.offer(other_volume), Offer::Accepted);
        assert_eq!(store.count(CategoryId::UserTemp, &all()), 2);
    }

    #[test]
    fn stops_accepting_at_the_capacity_limit() {
        let mut store = CandidateStore::new("t-".into(), 2);
        assert_eq!(
            store.offer(found(1, CategoryId::UserTemp, None, 1)),
            Offer::Accepted
        );
        assert_eq!(
            store.offer(found(2, CategoryId::ErrorReports, None, 1)),
            Offer::Accepted
        );
        assert_eq!(
            store.offer(found(3, CategoryId::UserTemp, None, 1)),
            Offer::Full
        );
        assert_eq!(store.count(CategoryId::UserTemp, &all()), 1);
    }

    #[test]
    fn pages_are_bounded_and_ordered_by_size() {
        let mut store = CandidateStore::new("t-".into(), 100);
        for id in 1..=7 {
            store.offer(found(id, CategoryId::UserTemp, Some(4096), 1));
        }
        store.sort_for_review();

        let first = store.page("s", CategoryId::UserTemp, &all(), 0, 2);
        assert_eq!(first.total, 7);
        assert_eq!((first.offset, first.limit), (0, 2));
        assert_eq!(names(&first), ["f7.tmp", "f6.tmp"]);

        let last = store.page("s", CategoryId::UserTemp, &all(), 5, 10);
        assert_eq!(names(&last), ["f2.tmp", "f1.tmp"]);
        assert!(
            store
                .page("s", CategoryId::UserTemp, &all(), 7, 10)
                .items
                .is_empty()
        );
        assert!(
            store
                .page("s", CategoryId::UserTemp, &all(), u32::MAX, 10)
                .items
                .is_empty()
        );
        assert_eq!(
            store
                .page("s", CategoryId::ThumbnailCache, &all(), 0, 10)
                .total,
            0
        );
    }

    #[test]
    fn search_filter_and_sort_apply_to_the_whole_set_before_paging() {
        let mut store = CandidateStore::new("t-".into(), 100);
        for id in 1..=60 {
            let mut entry = found(id, CategoryId::UserTemp, Some(4096), 1);
            entry.age_days = Some(u32::from(id));
            if id % 10 == 0 {
                entry.name = format!("Report-{id}.LOG");
                entry.path = format!(r"C:\Temp\Logs\Report-{id}.LOG");
            }
            if id % 3 == 0 {
                entry.eligibility = Eligibility::Protected;
                entry.eligibility_reason = Some(EligibilityReason::Executable);
                entry.risk = RiskLevel::High;
            }
            store.offer(entry);
        }
        store.sort_for_review();

        // Case-insensitive search over name and path, across all 60 entries
        // even though a page holds 2.
        let search = CandidateQuery {
            search: "logs\\report".into(),
            ..all()
        };
        let page = store.page("s", CategoryId::UserTemp, &search, 0, 2);
        assert_eq!(page.total, 6);
        assert_eq!(names(&page), ["Report-60.LOG", "Report-50.LOG"]);

        // Eligibility filter.
        let protected = CandidateQuery {
            eligibility: Some(Eligibility::Protected),
            ..all()
        };
        assert_eq!(store.count(CategoryId::UserTemp, &protected), 20);
        assert!(
            store
                .page("s", CategoryId::UserTemp, &protected, 0, 100)
                .items
                .iter()
                .all(|c| c.eligibility == Eligibility::Protected && c.reclaimable_bytes.is_none())
        );

        // Search + filter combined.
        let both = CandidateQuery {
            search: "report".into(),
            eligibility: Some(Eligibility::Protected),
            ..all()
        };
        let page = store.page("s", CategoryId::UserTemp, &both, 0, 10);
        assert_eq!(names(&page), ["Report-60.LOG", "Report-30.LOG"]);

        // Oldest first and newest first.
        let oldest = CandidateQuery {
            sort: SortKey::Age,
            ..all()
        };
        assert_eq!(
            store.page("s", CategoryId::UserTemp, &oldest, 0, 1).items[0].age_days,
            Some(60)
        );
        let newest = CandidateQuery {
            descending: false,
            ..oldest.clone()
        };
        assert_eq!(
            store.page("s", CategoryId::UserTemp, &newest, 0, 1).items[0].age_days,
            Some(1)
        );

        // Highest risk first, then largest.
        let risk = CandidateQuery {
            sort: SortKey::Risk,
            ..all()
        };
        let page = store.page("s", CategoryId::UserTemp, &risk, 0, 2);
        assert_eq!(names(&page), ["Report-60.LOG", "f57.tmp"]);
        assert!(page.items.iter().all(|c| c.risk == RiskLevel::High));

        // No match.
        let none = CandidateQuery {
            search: "nothing-like-this".into(),
            ..all()
        };
        assert_eq!(store.page("s", CategoryId::UserTemp, &none, 0, 10).total, 0);
    }

    #[test]
    fn unknown_ages_sort_last_in_both_directions() {
        let mut store = CandidateStore::new("t-".into(), 10);
        let mut unknown = found(1, CategoryId::UserTemp, None, 1);
        unknown.age_days = None;
        unknown.eligibility = Eligibility::NotVerifiable;
        store.offer(unknown);
        let mut young = found(2, CategoryId::UserTemp, Some(1), 1);
        young.age_days = Some(8);
        store.offer(young);
        let mut old = found(3, CategoryId::UserTemp, Some(1), 1);
        old.age_days = Some(90);
        store.offer(old);
        for descending in [true, false] {
            let query = CandidateQuery {
                sort: SortKey::Age,
                descending,
                ..all()
            };
            let page = store.page("s", CategoryId::UserTemp, &query, 0, 10);
            assert_eq!(page.items[2].name, "f1.tmp", "descending: {descending}");
        }
    }

    #[test]
    fn hard_linked_files_need_review_and_free_nothing() {
        let mut store = CandidateStore::new("t-".into(), 10);
        store.offer(found(1, CategoryId::UserTemp, Some(8192), 2));
        store.offer(found(2, CategoryId::UserTemp, Some(8192), 1));
        let page = store.page("session-1", CategoryId::UserTemp, &all(), 0, 10);
        let linked = page
            .items
            .iter()
            .find(|c| c.name == "f1.tmp")
            .expect("present");
        assert_eq!(linked.eligibility, Eligibility::NeedsReview);
        assert_eq!(
            linked.eligibility_reason,
            Some(EligibilityReason::HardLinked)
        );
        assert_eq!(linked.reclaimable_bytes, Some(0));
        assert_eq!(linked.allocated_bytes, Some(8192));
        let single = page
            .items
            .iter()
            .find(|c| c.name == "f2.tmp")
            .expect("present");
        assert_eq!(single.eligibility, Eligibility::Eligible);
        assert_eq!(single.eligibility_reason, None);
        assert_eq!(single.reclaimable_bytes, Some(8192));
        assert_eq!(single.session_id, "session-1");
    }

    #[test]
    fn protected_and_unverifiable_entries_have_no_estimate() {
        let mut protected = found(1, CategoryId::UserTemp, Some(1 << 30), 1);
        protected.eligibility = Eligibility::Protected;
        assert_eq!(protected.reclaimable_bytes(), None);
        let mut unverified = found(2, CategoryId::UserTemp, Some(4096), 1);
        unverified.eligibility = Eligibility::NotVerifiable;
        assert_eq!(unverified.reclaimable_bytes(), None);
    }

    #[test]
    fn ids_are_opaque_unique_and_extreme_sizes_are_capped() {
        let mut store = CandidateStore::new("ab12-".into(), 10);
        let mut huge = found(1, CategoryId::UserTemp, Some(u64::MAX), 1);
        huge.logical_bytes = u64::MAX;
        store.offer(huge);
        store.offer(found(2, CategoryId::UserTemp, Some(0), 1));
        store.sort_for_review();
        let page = store.page("s", CategoryId::UserTemp, &all(), 0, 10);
        let ids: HashSet<_> = page.items.iter().map(|c| c.id.clone()).collect();
        assert_eq!(ids.len(), 2);
        assert!(
            page.items
                .iter()
                .all(|c| c.id.starts_with("ab12-") && !c.id.contains('\\'))
        );
        assert_eq!(page.items[0].logical_bytes, crate::system::MAX_SAFE_BYTES);
        assert_eq!(
            page.items[0].reclaimable_bytes,
            Some(crate::system::MAX_SAFE_BYTES)
        );
    }
}
