//! Protected locations (see "Raíces protegidas" in `docs/SECURITY.md`).
//!
//! Category roots are allowlists, so the scanner never walks outside them. This
//! list is an independent second barrier: if a protected folder ends up inside
//! an authorized root (for example, a redirected known folder), nothing under
//! it is ever reported.

use super::paths::{is_within, same_path};

#[derive(Debug, Clone, Default)]
pub struct ProtectedRoots {
    /// Folders protected themselves but whose authorized subfolders may be
    /// scanned (the user profile, `%LOCALAPPDATA%`, `%ProgramData%`, Windows).
    exact: Vec<String>,
    /// Folders protected together with everything below them (Documents,
    /// Desktop, OneDrive, Program Files, the app's own data, ...).
    subtree: Vec<String>,
}

impl ProtectedRoots {
    pub fn new(exact: Vec<String>, subtree: Vec<String>) -> Self {
        Self { exact, subtree }
    }

    /// `true` for volume roots, any exact entry, and anything at or below a
    /// subtree entry.
    pub fn contains(&self, path: &str) -> bool {
        is_volume_root(path)
            || self.exact.iter().any(|root| same_path(path, root))
            || self
                .subtree
                .iter()
                .any(|root| same_path(path, root) || is_within(path, root))
    }
}

fn is_volume_root(path: &str) -> bool {
    let path = path.strip_prefix(r"\\?\").unwrap_or(path);
    let bytes = path.as_bytes();
    bytes.len() <= 3
        && bytes.len() >= 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes.len() == 2 || bytes[2] == b'\\')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roots() -> ProtectedRoots {
        ProtectedRoots::new(
            vec![r"C:\Users\Ana".into(), r"C:\Users\Ana\AppData\Local".into()],
            vec![
                r"C:\Users\Ana\Documents".into(),
                r"C:\Users\Ana\OneDrive".into(),
            ],
        )
    }

    #[test]
    fn exact_entries_protect_only_the_folder_itself() {
        let roots = roots();
        assert!(roots.contains(r"C:\Users\Ana"));
        assert!(roots.contains(r"c:\users\ana\appdata\local"));
        assert!(!roots.contains(r"C:\Users\Ana\AppData\Local\Temp"));
        assert!(!roots.contains(r"C:\Users\Ana\AppData\Local\Temp\a.tmp"));
    }

    #[test]
    fn subtree_entries_protect_everything_below() {
        let roots = roots();
        assert!(roots.contains(r"C:\Users\Ana\Documents"));
        assert!(roots.contains(r"C:\Users\Ana\Documents\x\y.docx"));
        assert!(roots.contains(r"\\?\C:\Users\Ana\OneDrive\a.tmp"));
        assert!(!roots.contains(r"C:\Users\Ana\Documents2\a.tmp"));
    }

    #[test]
    fn volume_roots_are_always_protected() {
        let roots = ProtectedRoots::default();
        assert!(roots.contains(r"C:\"));
        assert!(roots.contains("D:"));
        assert!(roots.contains(r"\\?\E:\"));
        assert!(!roots.contains(r"C:\Temp"));
    }
}
