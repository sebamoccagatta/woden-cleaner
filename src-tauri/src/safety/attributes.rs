//! Attribute policy. Values are the documented NTFS/Win32 `FILE_ATTRIBUTE_*`
//! bits, duplicated here so the rules stay platform-independent and testable;
//! `platform::windows` checks that they match the official constants.

pub mod attr {
    pub const READONLY: u32 = 0x1;
    pub const SYSTEM: u32 = 0x4;
    pub const DIRECTORY: u32 = 0x10;
    pub const DEVICE: u32 = 0x40;
    pub const SPARSE_FILE: u32 = 0x200;
    pub const REPARSE_POINT: u32 = 0x400;
    pub const COMPRESSED: u32 = 0x800;
    pub const OFFLINE: u32 = 0x1000;
    pub const RECALL_ON_OPEN: u32 = 0x4_0000;
    pub const PINNED: u32 = 0x8_0000;
    pub const UNPINNED: u32 = 0x10_0000;
    pub const RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;
}

/// Anything that may need the network or a cloud provider to be read, or that
/// is not fully present locally.
const REMOTE_OR_OFFLINE: u32 = attr::OFFLINE
    | attr::RECALL_ON_OPEN
    | attr::RECALL_ON_DATA_ACCESS
    | attr::PINNED
    | attr::UNPINNED;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttributeVerdict {
    Allowed,
    /// Symlinks, junctions, mount points, cloud placeholders, deduplicated or
    /// WOF-compressed files: never followed and never candidates.
    ReparsePoint,
    /// Offline or cloud files: touching them could trigger a download.
    CloudOrOffline,
    /// Read-only or system files would need an attribute change to be removed,
    /// which is a permission change the app never makes on its own.
    Protected,
    /// Device objects and anything that is not a regular file.
    Unsupported,
}

/// Policy for files. A non-zero reparse tag counts even if the attribute bit is
/// missing: the stricter of the two signals wins.
pub fn classify_file(attributes: u32, reparse_tag: u32) -> AttributeVerdict {
    if attributes & attr::REPARSE_POINT != 0 || reparse_tag != 0 {
        AttributeVerdict::ReparsePoint
    } else if attributes & REMOTE_OR_OFFLINE != 0 {
        AttributeVerdict::CloudOrOffline
    } else if attributes & (attr::DEVICE | attr::DIRECTORY) != 0 {
        AttributeVerdict::Unsupported
    } else if attributes & (attr::READONLY | attr::SYSTEM) != 0 {
        AttributeVerdict::Protected
    } else {
        AttributeVerdict::Allowed
    }
}

/// Policy for directories to descend into. Windows sets read-only on folders to
/// mark customized views, so that bit carries no meaning here and is ignored.
pub fn classify_directory(attributes: u32, reparse_tag: u32) -> AttributeVerdict {
    if attributes & attr::REPARSE_POINT != 0 || reparse_tag != 0 {
        AttributeVerdict::ReparsePoint
    } else if attributes & REMOTE_OR_OFFLINE != 0 {
        AttributeVerdict::CloudOrOffline
    } else if attributes & attr::DEVICE != 0 || attributes & attr::DIRECTORY == 0 {
        AttributeVerdict::Unsupported
    } else if attributes & attr::SYSTEM != 0 {
        AttributeVerdict::Protected
    } else {
        AttributeVerdict::Allowed
    }
}

/// Policy for the components of an authorized root path (the root itself and
/// every directory above it). Same as [`classify_directory`] except for one
/// justified exception: the system bit is accepted. Roots are fixed, known
/// locations resolved through the operating system, and Windows marks some of
/// their ancestors as system folders (for example customized shell folders);
/// rejecting them would make whole categories unavailable without improving
/// safety. Reparse points, offline/cloud objects and non-directories are never
/// accepted, root or not.
pub fn classify_root_component(attributes: u32, reparse_tag: u32) -> AttributeVerdict {
    match classify_directory(attributes, reparse_tag) {
        AttributeVerdict::Protected => AttributeVerdict::Allowed,
        verdict => verdict,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_components_accept_only_the_system_bit_as_an_exception() {
        let dir = attr::DIRECTORY;
        assert_eq!(
            classify_root_component(dir | attr::SYSTEM, 0),
            AttributeVerdict::Allowed
        );
        assert_eq!(
            classify_root_component(dir | attr::REPARSE_POINT, 0),
            AttributeVerdict::ReparsePoint
        );
        for bits in [
            attr::OFFLINE,
            attr::RECALL_ON_OPEN,
            attr::RECALL_ON_DATA_ACCESS,
            attr::PINNED,
            attr::UNPINNED,
        ] {
            assert_eq!(
                classify_root_component(dir | attr::SYSTEM | bits, 0),
                AttributeVerdict::CloudOrOffline
            );
        }
        assert_eq!(
            classify_root_component(0x20, 0),
            AttributeVerdict::Unsupported
        );
    }

    const NORMAL: u32 = 0x80;
    const ARCHIVE: u32 = 0x20;
    const HIDDEN: u32 = 0x2;

    #[test]
    fn plain_files_are_allowed_including_hidden_and_compressed_ones() {
        assert_eq!(classify_file(NORMAL, 0), AttributeVerdict::Allowed);
        assert_eq!(
            classify_file(ARCHIVE | HIDDEN, 0),
            AttributeVerdict::Allowed
        );
        assert_eq!(
            classify_file(ARCHIVE | attr::COMPRESSED | attr::SPARSE_FILE, 0),
            AttributeVerdict::Allowed
        );
    }

    #[test]
    fn reparse_points_win_over_every_other_signal() {
        assert_eq!(
            classify_file(attr::REPARSE_POINT, 0),
            AttributeVerdict::ReparsePoint
        );
        assert_eq!(
            classify_file(ARCHIVE, 0xA000_0003),
            AttributeVerdict::ReparsePoint
        );
        assert_eq!(
            classify_file(attr::REPARSE_POINT | attr::OFFLINE | attr::SYSTEM, 0),
            AttributeVerdict::ReparsePoint
        );
        assert_eq!(
            classify_directory(attr::DIRECTORY | attr::REPARSE_POINT, 0),
            AttributeVerdict::ReparsePoint
        );
    }

    #[test]
    fn cloud_and_offline_files_are_never_touched() {
        for bit in [
            attr::OFFLINE,
            attr::RECALL_ON_OPEN,
            attr::RECALL_ON_DATA_ACCESS,
            attr::PINNED,
            attr::UNPINNED,
        ] {
            assert_eq!(
                classify_file(ARCHIVE | bit, 0),
                AttributeVerdict::CloudOrOffline
            );
            assert_eq!(
                classify_directory(attr::DIRECTORY | bit, 0),
                AttributeVerdict::CloudOrOffline
            );
        }
    }

    #[test]
    fn read_only_and_system_files_are_protected() {
        assert_eq!(
            classify_file(attr::READONLY, 0),
            AttributeVerdict::Protected
        );
        assert_eq!(
            classify_file(attr::SYSTEM | HIDDEN, 0),
            AttributeVerdict::Protected
        );
    }

    #[test]
    fn devices_and_directories_are_not_files() {
        assert_eq!(
            classify_file(attr::DEVICE, 0),
            AttributeVerdict::Unsupported
        );
        assert_eq!(
            classify_file(attr::DIRECTORY, 0),
            AttributeVerdict::Unsupported
        );
    }

    #[test]
    fn directories_ignore_read_only_but_not_system() {
        assert_eq!(
            classify_directory(attr::DIRECTORY | attr::READONLY, 0),
            AttributeVerdict::Allowed
        );
        assert_eq!(
            classify_directory(attr::DIRECTORY | attr::SYSTEM, 0),
            AttributeVerdict::Protected
        );
        assert_eq!(
            classify_directory(ARCHIVE, 0),
            AttributeVerdict::Unsupported
        );
    }
}
