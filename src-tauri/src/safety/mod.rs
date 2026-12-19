//! Read-only safety rules of the scan engine (see `docs/SECURITY.md`).
//!
//! Every check in this module can only *exclude* something. Passing all of them
//! makes a file a candidate for review; it never authorizes deleting it. Any
//! future destructive step must revalidate identity, path and attributes on its
//! own, right before acting, because the file system keeps changing after a scan.

mod attributes;
mod paths;
mod protected;
mod protection;

pub use attributes::{
    AttributeVerdict, attr, classify_directory, classify_file, classify_root_component,
};
#[cfg(test)]
pub use paths::is_within;
pub use paths::{is_direct_child, join, same_path, validate_component, validate_root};
pub use protected::ProtectedRoots;
pub use protection::{ProtectionReason, protection_for};
