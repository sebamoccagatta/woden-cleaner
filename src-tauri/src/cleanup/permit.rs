//! The right to delete (`docs/CLEANUP-PRODUCTION-DESIGN.md`, "Permiso
//! destructivo productivo").
//!
//! A `DestructivePermit` is the only value `CleanupPlatform::delete` accepts.
//! It is never `Clone`, `Copy`, `Default`, `Serialize` or `Deserialize`: it
//! is moved into one execution and dropped with it.
//!
//! Two scopes:
//!
//! - **Fixture** (test builds only): any path inside one fixture root. Used
//!   by the fixture-deletion tests of the executor and the Windows adapter.
//! - **Production**: bound to one consumed plan (plan id, scan session, its
//!   items in order with their native identities, the root folder and its
//!   identity), to a start deadline and to a `Grant`.
//!
//! A `Grant` is what a production permit stands on. In the normal binary its
//! only variant wraps a `ProductionCategory`, an enum without variants: no
//! grant, and therefore no production permit, can exist. Test builds add
//! `Grant::Fixture`, bound to a fixture root, so the very same consumption,
//! issuance, executor and journal code can be exercised on fixtures. No
//! flag, setting, feature or argument creates either.

use std::cell::Cell;
use std::time::Instant;

use super::plan::{Plan, PlanItem};
use super::production::{self, ProductionCategory, RootFacts};
use crate::safety::is_within;
use crate::scanner::FileIdentity;

/// What a production permit stands on.
#[derive(Debug)]
pub enum Grant {
    /// An enabled production category. None exists (no variants).
    Category(ProductionCategory),
    /// Test builds only: a fixture root standing in for an enabled category,
    /// so the production path can be exercised without any real category.
    #[cfg(test)]
    Fixture { root: String },
}

impl Grant {
    /// Both grants authorize the same thing (one category per plan, D-6).
    pub fn same_as(&self, other: &Grant) -> bool {
        match (self, other) {
            (Grant::Category(a), Grant::Category(b)) => a == b,
            #[cfg(test)]
            (Grant::Fixture { root: a }, Grant::Fixture { root: b }) => a.eq_ignore_ascii_case(b),
            #[cfg(test)]
            _ => false,
        }
    }

    /// Whether the grant still covers `item` right now. A category is
    /// authorized again from the closed table; a fixture grant only covers
    /// locations with a strict production rule inside its root.
    fn covers(&self, item: &PlanItem) -> bool {
        match self {
            Grant::Category(category) => {
                production::authorize(item.location).is_ok_and(|now| now == *category)
            }
            #[cfg(test)]
            Grant::Fixture { root } => {
                production::has_production_rule(item.location) && is_within(&item.path, root)
            }
        }
    }
}

/// One file the permit covers, at its position in the plan.
#[derive(Debug)]
struct PermittedItem {
    candidate_id: String,
    identity: FileIdentity,
}

/// Everything a production permit is bound to.
#[derive(Debug)]
struct ProductionScope {
    plan_id: String,
    scan_session_id: String,
    grant: Grant,
    /// Canonical path and native identity of the single root of the plan.
    root_path: String,
    root_identity: FileIdentity,
    items: Box<[PermittedItem]>,
    /// Monotonic deadline to start: it applies until the first operation is
    /// authorized (`Cancellation::authorize_start`), not just until the
    /// `begin` record. Not a per-file expiry: an execution that started is
    /// never cut short by it.
    start_deadline: Instant,
    /// Next position that may be admitted: items go in plan order, once.
    next: Cell<usize>,
}

#[derive(Debug)]
enum Scope {
    #[cfg(test)]
    Fixture {
        root: String,
    },
    Production(ProductionScope),
}

/// The right to delete. See the module documentation.
#[derive(Debug)]
pub struct DestructivePermit {
    scope: Scope,
}

impl DestructivePermit {
    /// Any path inside one fixture root (test builds only).
    #[cfg(test)]
    pub fn for_fixture(root: impl Into<String>) -> Self {
        Self {
            scope: Scope::Fixture { root: root.into() },
        }
    }

    /// Bound to `plan`, which the caller just moved to `Executing`. Only the
    /// production consumption of `CleanupManager` calls this. It needs a
    /// `Grant`, which the normal binary cannot produce.
    pub(super) fn production(
        plan: &Plan,
        grant: Grant,
        root_path: &str,
        root_identity: FileIdentity,
        start_deadline: Instant,
    ) -> Self {
        Self {
            scope: Scope::Production(ProductionScope {
                plan_id: plan.id.clone(),
                scan_session_id: plan.session_id.clone(),
                grant,
                root_path: root_path.to_owned(),
                root_identity,
                items: plan
                    .items
                    .iter()
                    .map(|item| PermittedItem {
                        candidate_id: item.candidate_id.clone(),
                        identity: item.identity,
                    })
                    .collect(),
                start_deadline,
                next: Cell::new(0),
            }),
        }
    }

    fn production_scope(&self) -> Option<&ProductionScope> {
        match &self.scope {
            #[cfg(test)]
            Scope::Fixture { .. } => None,
            Scope::Production(scope) => Some(scope),
        }
    }

    /// `true` for a production permit (bound to a plan).
    pub fn is_production(&self) -> bool {
        self.production_scope().is_some()
    }

    /// Whether `path` lies where the permit allows deleting: strictly inside
    /// the fixture root, or inside the production root (and, for a fixture
    /// grant, inside its fixture root too).
    pub fn allows(&self, path: &str) -> bool {
        match &self.scope {
            #[cfg(test)]
            Scope::Fixture { root } => is_within(path, root),
            Scope::Production(scope) => {
                #[cfg(test)]
                if let Grant::Fixture { root } = &scope.grant
                    && !is_within(path, root)
                {
                    return false;
                }
                is_within(path, &scope.root_path)
            }
        }
    }

    /// The permit belongs to exactly this plan and scan session.
    pub(super) fn binds(&self, plan: &Plan) -> bool {
        self.production_scope().is_none_or(|scope| {
            scope.plan_id == plan.id
                && scope.scan_session_id == plan.session_id
                && scope.items.len() == plan.items.len()
        })
    }

    /// Admits `item` at `index`: it must be the next position, once, with
    /// the candidate id and identity the permit recorded. A fixture permit
    /// admits everything (its root check is `allows`).
    pub(super) fn admit(&self, index: usize, item: &PlanItem) -> bool {
        let Some(scope) = self.production_scope() else {
            return true;
        };
        if scope.next.get() != index {
            return false;
        }
        let Some(permitted) = scope.items.get(index) else {
            return false;
        };
        scope.next.set(index + 1);
        permitted.candidate_id == item.candidate_id && permitted.identity == item.identity
    }

    /// The root opened now is the one the permit was issued for, on a fixed
    /// local NTFS volume.
    pub(super) fn root_matches(&self, facts: &RootFacts) -> bool {
        self.production_scope().is_none_or(|scope| {
            facts.identity == scope.root_identity && facts.ntfs && facts.local_fixed
        })
    }

    /// The grant still covers `item` (authorized again, not remembered).
    pub(super) fn grants(&self, item: &PlanItem) -> bool {
        self.production_scope()
            .is_none_or(|scope| scope.grant.covers(item))
    }

    /// The deadline to start has passed (production permits only).
    pub(super) fn start_expired(&self, now: Instant) -> bool {
        self.start_deadline()
            .is_some_and(|deadline| now >= deadline)
    }

    /// The deadline to start (production permits only), for the executor's
    /// start authorization.
    pub(super) fn start_deadline(&self) -> Option<Instant> {
        self.production_scope().map(|scope| scope.start_deadline)
    }
}
