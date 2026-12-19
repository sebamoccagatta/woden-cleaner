//! Path validation. Paths handled by the scanner are always built by the
//! backend from a verified root plus names returned by the file system, and
//! every component is checked here before it is used.

/// Longest name NTFS accepts for one component, in UTF-16 units.
const MAX_COMPONENT_UNITS: usize = 255;
/// Extended-length prefix returned by `GetFinalPathNameByHandleW`.
const VERBATIM_PREFIX: &str = r"\\?\";
/// Reserved DOS device names, which Win32 resolves to devices even with an extension.
const DEVICE_NAMES: [&str; 4] = ["CON", "PRN", "AUX", "NUL"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathRejection {
    Empty,
    /// `.` or `..`.
    Relative,
    /// Separators, wildcards, control characters or `:` (alternate data streams).
    InvalidCharacter,
    /// Win32 silently strips trailing dots and spaces, so the name would point elsewhere.
    TrailingDotOrSpace,
    DeviceName,
    TooLong,
    /// Not a `X:\...` path on a drive letter (UNC, device, relative or verbatim paths).
    NotDriveAbsolute,
}

/// Checks one name exactly as returned by the file system.
pub fn validate_component(name: &str) -> Result<(), PathRejection> {
    if name.is_empty() {
        return Err(PathRejection::Empty);
    }
    if name == "." || name == ".." {
        return Err(PathRejection::Relative);
    }
    if name.encode_utf16().count() > MAX_COMPONENT_UNITS {
        return Err(PathRejection::TooLong);
    }
    if name.chars().any(|character| {
        u32::from(character) < 0x20
            || matches!(
                character,
                '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'
            )
    }) {
        return Err(PathRejection::InvalidCharacter);
    }
    if name.ends_with('.') || name.ends_with(' ') {
        return Err(PathRejection::TrailingDotOrSpace);
    }
    if is_device_name(name) {
        return Err(PathRejection::DeviceName);
    }
    Ok(())
}

fn is_device_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let upper = stem.to_ascii_uppercase();
    if DEVICE_NAMES.contains(&upper.as_str()) {
        return true;
    }
    let bytes = upper.as_bytes();
    bytes.len() == 4
        && (upper.starts_with("COM") || upper.starts_with("LPT"))
        && bytes[3].is_ascii_digit()
}

/// Accepts only absolute paths on a drive letter whose components are all
/// valid: `C:\Users\Name\AppData\Local\Temp`. A trailing separator is accepted
/// only for the volume root itself.
pub fn validate_root(path: &str) -> Result<(), PathRejection> {
    let bytes = path.as_bytes();
    if bytes.len() < 3 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' || bytes[2] != b'\\' {
        return Err(PathRejection::NotDriveAbsolute);
    }
    let rest = &path[3..];
    if rest.is_empty() {
        return Ok(());
    }
    rest.split('\\').try_for_each(validate_component)
}

/// `dir\name`, without doubling the separator after a volume root.
pub fn join(dir: &str, name: &str) -> String {
    let mut path = String::with_capacity(dir.len() + name.len() + 1);
    path.push_str(dir);
    if !dir.ends_with('\\') {
        path.push('\\');
    }
    path.push_str(name);
    path
}

/// Case-insensitive comparison of two absolute paths, ignoring the verbatim
/// `\\?\` prefix. Characters are folded one to one, like the NTFS upcase
/// table does; anything else must match exactly. Separators are not
/// normalized: `/` never equals `\`.
pub fn same_path(left: &str, right: &str) -> bool {
    let left = strip_verbatim(left);
    let right = strip_verbatim(right);
    left.chars().count() == right.chars().count()
        && left
            .chars()
            .zip(right.chars())
            .all(|(a, b)| fold(a) == fold(b))
}

/// `true` when `path` is strictly inside `root`.
pub fn is_within(path: &str, root: &str) -> bool {
    let path = strip_verbatim(path);
    let root = strip_verbatim(root).trim_end_matches('\\');
    let root_len = root.chars().count();
    let mut chars = path.chars();
    let prefix: String = chars.by_ref().take(root_len).collect();
    same_path(&prefix, root) && chars.next() == Some('\\') && chars.next().is_some()
}

/// `true` when `path` names an entry directly inside `parent`: one non-empty
/// component below it, compared like [`same_path`]. Used to bind each opened
/// component of a root to the already verified component above it.
pub fn is_direct_child(path: &str, parent: &str) -> bool {
    let path = strip_verbatim(path);
    let parent = strip_verbatim(parent).trim_end_matches('\\');
    path.rsplit_once('\\')
        .is_some_and(|(head, name)| !name.is_empty() && same_path(head, parent))
}

fn strip_verbatim(path: &str) -> &str {
    path.strip_prefix(VERBATIM_PREFIX).unwrap_or(path)
}

fn fold(character: char) -> char {
    let mut upper = character.to_uppercase();
    match (upper.next(), upper.next()) {
        (Some(single), None) => single,
        _ => character,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_ordinary_names() {
        for name in [
            "a.tmp",
            "~DF12.TMP",
            "thumbcache_256.db",
            "Café ñ",
            ".hidden",
            "a b",
        ] {
            assert_eq!(validate_component(name), Ok(()), "{name}");
        }
    }

    #[test]
    fn rejects_traversal_and_streams() {
        assert_eq!(validate_component(""), Err(PathRejection::Empty));
        assert_eq!(validate_component("."), Err(PathRejection::Relative));
        assert_eq!(validate_component(".."), Err(PathRejection::Relative));
        for name in [
            "a:b",
            "file.txt:Zone.Identifier",
            "a\\b",
            "a/b",
            "a*",
            "a?",
            "a|b",
            "a\u{1}",
        ] {
            assert_eq!(
                validate_component(name),
                Err(PathRejection::InvalidCharacter),
                "{name}"
            );
        }
    }

    #[test]
    fn rejects_trailing_dots_spaces_and_devices() {
        assert_eq!(
            validate_component("a."),
            Err(PathRejection::TrailingDotOrSpace)
        );
        assert_eq!(
            validate_component("a "),
            Err(PathRejection::TrailingDotOrSpace)
        );
        for name in ["CON", "nul.txt", "Com1", "lpt9.log", "aux .tmp"] {
            assert_eq!(
                validate_component(name),
                Err(PathRejection::DeviceName),
                "{name}"
            );
        }
        assert_eq!(validate_component("console"), Ok(()));
        assert_eq!(validate_component("COM10"), Ok(()));
    }

    #[test]
    fn rejects_overlong_names() {
        assert_eq!(validate_component(&"a".repeat(255)), Ok(()));
        assert_eq!(
            validate_component(&"a".repeat(256)),
            Err(PathRejection::TooLong)
        );
    }

    #[test]
    fn roots_must_be_drive_absolute_and_clean() {
        assert_eq!(validate_root(r"C:\"), Ok(()));
        assert_eq!(validate_root(r"C:\Users\Ana\AppData\Local\Temp"), Ok(()));
        for path in [
            r"\\server\share\Temp",
            r"\\?\C:\Temp",
            r"\\.\C:\Temp",
            r"C:Temp",
            r"Temp",
            r"C:/Temp",
            r"1:\Temp",
        ] {
            assert_eq!(
                validate_root(path),
                Err(PathRejection::NotDriveAbsolute),
                "{path}"
            );
        }
        assert_eq!(
            validate_root(r"C:\Users\..\Windows"),
            Err(PathRejection::Relative)
        );
        assert_eq!(validate_root(r"C:\Temp\"), Err(PathRejection::Empty));
        assert_eq!(validate_root(r"C:\Temp\\x"), Err(PathRejection::Empty));
        assert_eq!(
            validate_root(r"C:\Temp/x"),
            Err(PathRejection::InvalidCharacter)
        );
        assert_eq!(
            validate_root(r"C:\Temp\a.txt:s"),
            Err(PathRejection::InvalidCharacter)
        );
        assert_eq!(
            validate_root(r"C:\Temp."),
            Err(PathRejection::TrailingDotOrSpace)
        );
    }

    #[test]
    fn joins_without_doubling_separators() {
        assert_eq!(join(r"C:\", "Temp"), r"C:\Temp");
        assert_eq!(join(r"C:\Temp", "a.tmp"), r"C:\Temp\a.tmp");
    }

    #[test]
    fn compares_paths_case_insensitively_and_ignores_the_verbatim_prefix() {
        assert!(same_path(r"C:\Users\Ana\Temp", r"c:\USERS\ana\temp"));
        assert!(same_path(r"\\?\C:\Users\Ñandú", r"C:\users\ñANDÚ"));
        assert!(!same_path(r"C:\Temp", r"C:/Temp"));
        assert!(!same_path(r"C:\Temp", r"C:\Temp\"));
        assert!(!same_path(r"C:\Temp\a", r"C:\Temp\b"));
        // 8.3 short names are a different spelling and never match the long name.
        assert!(!same_path(r"C:\PROGRA~1", r"C:\Program Files"));
        // Characters whose uppercase is not one character are compared exactly.
        assert!(!same_path("C:\\stra\u{df}e", "C:\\STRASSE"));
    }

    #[test]
    fn containment_requires_a_separator_boundary() {
        let root = r"C:\Users\Ana\AppData\Local\Temp";
        assert!(is_within(r"C:\Users\Ana\AppData\Local\Temp\a.tmp", root));
        assert!(is_within(r"\\?\c:\users\ana\appdata\local\temp\x\y", root));
        assert!(!is_within(root, root));
        assert!(!is_within(r"C:\Users\Ana\AppData\Local\Temp\", root));
        assert!(!is_within(r"C:\Users\Ana\AppData\Local\Temporary\a", root));
        assert!(!is_within(r"C:\Users\Ana\AppData\Local", root));
        assert!(is_within(r"C:\Temp", r"C:\"));
    }

    #[test]
    fn direct_children_are_exactly_one_component_below() {
        assert!(is_direct_child(r"C:\Users", r"C:\"));
        assert!(is_direct_child(r"\\?\c:\users\ana", r"C:\Users"));
        assert!(!is_direct_child(r"C:\Users\Ana\AppData", r"C:\Users"));
        assert!(!is_direct_child(r"C:\Users", r"C:\Users"));
        assert!(!is_direct_child(r"C:\Users\", r"C:\Users"));
        assert!(!is_direct_child(r"D:\Users\Ana", r"C:\Users"));
        // A junction target reports its own location, not the link's.
        assert!(!is_direct_child(r"C:\Outside\b", r"C:\Users\Ana\a"));
        // A short-name spelling is not the verified long parent.
        assert!(!is_direct_child(r"C:\PROGRA~1\App", r"C:\Program Files"));
    }
}
