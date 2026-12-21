//! Cleanup plans: immutable, single-use snapshots built and kept by Rust
//! (`docs/CLEANUP.md`, "Ciclo de vida de los planes").

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Serialize;

use super::policy::{BlockReason, Rule};
use crate::scanner::{CategoryId, FileIdentity, FileTimes, Found, RootLocation, safe_bytes};

/// Files one plan may hold. A selection is made by hand, page by page; this
/// bounds memory (one `PlanItem` is well under 1 KiB) and the time a single
/// execution can hold the file-system gate.
pub const MAX_PLAN_ITEMS: usize = 1_000;
/// Ids one request may carry (also bounds the work of a rejected request).
pub const MAX_SELECTION: usize = MAX_PLAN_ITEMS;
/// Longest candidate id accepted before any lookup.
pub const MAX_ID_LEN: usize = 64;
/// How long a plan stays executable after it was built. Long enough to read a
/// full preview, short enough that what was reviewed still describes the
/// disk; the executor revalidates every file anyway, so expiry limits how
/// stale a confirmation can be, not what gets checked.
pub const PLAN_TTL: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PlanState {
    /// Built and waiting for a confirmation.
    Ready,
    /// Consumed by a confirmation; the execution is running.
    Executing,
    /// The execution finished (whatever its outcome). Never runs again.
    Executed,
    /// Discarded by the user.
    Invalidated,
    /// Replaced by a newer plan.
    Superseded,
    /// Its time-to-live passed before a confirmation.
    Expired,
}

impl PlanState {
    pub fn can_become(self, next: PlanState) -> bool {
        use PlanState::*;
        matches!(
            (self, next),
            (Ready, Executing)
                | (Ready, Invalidated)
                | (Ready, Superseded)
                | (Ready, Expired)
                | (Executing, Executed)
        )
    }
}

/// One authorized file, with everything the executor needs to find it again
/// and prove it is still the same, unchanged object.
#[derive(Debug, Clone)]
pub struct PlanItem {
    pub candidate_id: String,
    pub identity: FileIdentity,
    pub category: CategoryId,
    pub rule: Rule,
    pub location: RootLocation,
    pub root: Arc<str>,
    pub path: String,
    pub name: String,
    pub depth: u8,
    pub logical_bytes: u64,
    pub allocated_bytes: u64,
    pub times: FileTimes,
    pub attributes: u32,
    /// Identity of the root folder when the plan was built, for locations
    /// with a strict production rule. `None` if it could not be read.
    pub root_identity: Option<FileIdentity>,
}

impl PlanItem {
    /// Only from a backend scan result that passed the policy.
    pub fn new(candidate_id: String, found: &Found, rule: Rule) -> Option<Self> {
        Some(Self {
            candidate_id,
            identity: found.identity,
            category: found.category,
            rule,
            location: found.location,
            root: Arc::clone(&found.root),
            path: found.path.clone(),
            name: found.name.clone(),
            depth: found.depth,
            logical_bytes: found.logical_bytes,
            allocated_bytes: found.allocated_bytes?,
            times: found.times,
            attributes: found.attributes?,
            root_identity: None,
        })
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Rejected {
    pub candidate_id: String,
    /// `null` when the id names nothing.
    pub name: Option<String>,
    pub reason: BlockReason,
}

#[derive(Debug, Clone)]
pub struct Plan {
    pub id: String,
    pub session_id: String,
    /// Must come back with the confirmation: binds it to this exact plan.
    pub confirmation: String,
    pub items: Arc<[PlanItem]>,
    pub rejected: Vec<Rejected>,
    pub duplicates: u32,
    pub created: Instant,
    pub created_at_ms: u64,
    pub state: PlanState,
}

impl Plan {
    pub fn expires(&self) -> Instant {
        self.created + PLAN_TTL
    }

    pub fn transition(&mut self, next: PlanState) -> bool {
        let allowed = self.state.can_become(next);
        if allowed {
            self.state = next;
        }
        allowed
    }

    /// Moves a ready plan past its deadline to `Expired`.
    pub fn refresh(&mut self, now: Instant) {
        if self.state == PlanState::Ready && now >= self.expires() {
            self.state = PlanState::Expired;
        }
    }

    pub fn preview(&self) -> PlanPreview {
        let mut by_category: BTreeMap<usize, CategoryTotal> = BTreeMap::new();
        let mut totals = PlanTotals::default();
        for item in self.items.iter() {
            totals.files += 1;
            totals.logical_bytes = totals.logical_bytes.saturating_add(item.logical_bytes);
            totals.allocated_bytes = totals.allocated_bytes.saturating_add(item.allocated_bytes);
            let entry = by_category
                .entry(item.category.index())
                .or_insert(CategoryTotal {
                    category: item.category,
                    files: 0,
                    allocated_bytes: 0,
                });
            entry.files += 1;
            entry.allocated_bytes = entry.allocated_bytes.saturating_add(item.allocated_bytes);
        }
        totals.logical_bytes = safe_bytes(totals.logical_bytes);
        totals.allocated_bytes = safe_bytes(totals.allocated_bytes);
        let ttl_ms = u64::try_from(PLAN_TTL.as_millis()).unwrap_or(u64::MAX);
        PlanPreview {
            plan_id: self.id.clone(),
            scan_session_id: self.session_id.clone(),
            state: self.state,
            confirmation: self.confirmation.clone(),
            created_at: self.created_at_ms,
            expires_at: self.created_at_ms.saturating_add(ttl_ms),
            items: self
                .items
                .iter()
                .map(|item| PreviewItem {
                    candidate_id: item.candidate_id.clone(),
                    category: item.category,
                    rule: item.rule,
                    name: item.name.clone(),
                    display_path: item.path.clone(),
                    logical_bytes: safe_bytes(item.logical_bytes),
                    allocated_bytes: safe_bytes(item.allocated_bytes),
                })
                .collect(),
            rejected: self.rejected.clone(),
            duplicates: self.duplicates,
            totals,
            categories: by_category
                .into_values()
                .map(|mut total| {
                    total.allocated_bytes = safe_bytes(total.allocated_bytes);
                    total
                })
                .collect(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewItem {
    pub candidate_id: String,
    pub category: CategoryId,
    pub rule: Rule,
    pub name: String,
    pub display_path: String,
    pub logical_bytes: u64,
    pub allocated_bytes: u64,
}

#[derive(Debug, Clone, Copy, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanTotals {
    pub files: u32,
    pub logical_bytes: u64,
    /// Estimate: space the files occupy now, not space a removal frees.
    pub allocated_bytes: u64,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryTotal {
    pub category: CategoryId,
    pub files: u32,
    pub allocated_bytes: u64,
}

/// What the confirmation screen shows. It contains the exact plan id and the
/// confirmation code the execution must echo.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanPreview {
    pub plan_id: String,
    pub scan_session_id: String,
    pub state: PlanState,
    pub confirmation: String,
    /// Milliseconds since the Unix epoch.
    pub created_at: u64,
    pub expires_at: u64,
    pub items: Vec<PreviewItem>,
    pub rejected: Vec<Rejected>,
    /// Ids repeated in the request, counted once.
    pub duplicates: u32,
    pub totals: PlanTotals,
    pub categories: Vec<CategoryTotal>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_states_only_move_forward_and_only_ready_plans_execute() {
        use PlanState::*;
        let all = [Ready, Executing, Executed, Invalidated, Superseded, Expired];
        for from in all {
            for to in all {
                let allowed = from.can_become(to);
                let expected = matches!(
                    (from, to),
                    (Ready, Executing | Invalidated | Superseded | Expired) | (Executing, Executed)
                );
                assert_eq!(allowed, expected, "{from:?} -> {to:?}");
            }
        }
    }
}
