//! In-memory `ScanPlatform` with fault injection, for deterministic tests of
//! the walker and the session logic. Paths are compared case-insensitively.

use std::collections::{HashMap, HashSet};
use std::ops::ControlFlow;
use std::sync::{Condvar, Mutex};

use super::port::{
    DirEntry, FileDetails, FileIdentity, FileTimes, FsError, KnownBase, OpenedDir, OpenedRoot,
    ScanPlatform,
};
use crate::safety::{AttributeVerdict, ProtectedRoots, attr, classify_root_component};

pub const DAY: i64 = 864_000_000_000;
/// 2026-01-01T00:00:00Z as a FILETIME.
pub const NOW: i64 = 134_116_992_000_000_000;
pub const VOLUME: u64 = 7;
pub const LOCAL: &str = r"C:\Users\Ana\AppData\Local";
pub const TEMP: &str = r"C:\Users\Ana\AppData\Local\Temp";
pub const EXPLORER: &str = r"C:\Users\Ana\AppData\Local\Microsoft\Windows\Explorer";
pub const USER_ARCHIVE: &str = r"C:\Users\Ana\AppData\Local\Microsoft\Windows\WER\ReportArchive";
pub const WINDOWS_TEMP: &str = r"C:\Windows\Temp";

#[derive(Debug, Clone)]
pub struct Node {
    pub path: String,
    pub name: String,
    pub id: [u8; 16],
    pub attributes: u32,
    pub reparse_tag: u32,
    pub size: Option<u64>,
    pub allocated: Option<u64>,
    pub links: u32,
    pub times: FileTimes,
    pub children: Vec<String>,
}

#[derive(Default)]
pub struct Faults {
    pub deny: HashSet<String>,
    pub deny_listing: HashSet<String>,
    pub vanish_on_inspect: HashSet<String>,
    pub change_on_inspect: HashSet<String>,
    /// Directories whose identity changes between listing and opening.
    pub swapped: HashSet<String>,
    /// Listing emits the first entry, then fails.
    pub fail_midway: HashSet<String>,
    /// Attributes a directory's handle reports when opened, replacing the
    /// ones its parent's listing showed (a change between listing and open).
    pub attributes_on_open: HashMap<String, u32>,
    /// Opening this directory panics (simulates a bug in the worker).
    pub panic_on_open: Option<String>,
}

#[derive(Default)]
struct GateState {
    path: Option<String>,
    /// The gate stops `open_dir` instead of `read_dir`.
    at_open: bool,
    reached: bool,
    released: bool,
}

pub struct FakePlatform {
    bases: HashMap<KnownBase, String>,
    nodes: Mutex<HashMap<String, Node>>,
    next_id: Mutex<u8>,
    pub protected: ProtectedRoots,
    pub faults: Mutex<Faults>,
    /// Every path handed to `open_dir`, in order.
    pub opened: Mutex<Vec<String>>,
    gate: Mutex<GateState>,
    signal: Condvar,
}

fn key(path: &str) -> String {
    path.to_uppercase()
}

fn parent(path: &str) -> Option<&str> {
    let (head, _) = path.rsplit_once('\\')?;
    (head.len() > 2).then_some(head)
}

fn ticks_ago(days: i64) -> FileTimes {
    let time = NOW - days * DAY;
    FileTimes {
        created: time,
        written: time,
        changed: time,
    }
}

impl FakePlatform {
    /// Standard layout: user profile with Temp, Explorer cache and WER folders.
    pub fn new() -> Self {
        let platform = Self {
            bases: HashMap::from([
                (KnownBase::LocalAppData, LOCAL.to_owned()),
                (KnownBase::ProgramData, r"C:\ProgramData".to_owned()),
                (KnownBase::Windows, r"C:\Windows".to_owned()),
            ]),
            nodes: Mutex::new(HashMap::new()),
            next_id: Mutex::new(1),
            protected: ProtectedRoots::new(
                vec![r"C:\Users\Ana".into(), LOCAL.into(), r"C:\Windows".into()],
                vec![r"C:\Users\Ana\Documents".into()],
            ),
            faults: Mutex::new(Faults::default()),
            opened: Mutex::new(Vec::new()),
            gate: Mutex::new(GateState::default()),
            signal: Condvar::new(),
        };
        platform.dir(TEMP);
        platform
    }

    pub fn without_base(mut self, base: KnownBase) -> Self {
        self.bases.remove(&base);
        self
    }

    pub fn with_protected(mut self, protected: ProtectedRoots) -> Self {
        self.protected = protected;
        self
    }

    fn allocate_id(&self) -> [u8; 16] {
        let mut next = self.next_id.lock().expect("lock");
        let id = *next;
        *next = next.wrapping_add(1);
        let mut bytes = [0u8; 16];
        bytes[0] = id;
        bytes[1] = 0xAB;
        bytes
    }

    fn insert(&self, path: &str, attributes: u32, times: FileTimes, size: Option<u64>) {
        if let Some(parent_path) = parent(path)
            && !self
                .nodes
                .lock()
                .expect("lock")
                .contains_key(&key(parent_path))
        {
            self.dir(parent_path);
        }
        let name = path
            .rsplit_once('\\')
            .map_or(path, |(_, name)| name)
            .to_owned();
        let node = Node {
            path: path.to_owned(),
            name: name.clone(),
            id: self.allocate_id(),
            attributes,
            reparse_tag: 0,
            size,
            allocated: size.map(|bytes| bytes.div_ceil(4096) * 4096),
            links: 1,
            times,
            children: Vec::new(),
        };
        let mut nodes = self.nodes.lock().expect("lock");
        if let Some(parent_node) = parent(path).and_then(|p| nodes.get_mut(&key(p))) {
            parent_node.children.push(name);
        }
        nodes.insert(key(path), node);
    }

    pub fn dir(&self, path: &str) {
        if self.nodes.lock().expect("lock").contains_key(&key(path)) {
            return;
        }
        self.insert(path, attr::DIRECTORY, ticks_ago(400), None);
    }

    pub fn file(&self, path: &str, age_days: i64, size: u64) {
        self.insert(path, 0x20, ticks_ago(age_days), Some(size));
    }

    pub fn edit(&self, path: &str, change: impl FnOnce(&mut Node)) {
        let mut nodes = self.nodes.lock().expect("lock");
        if let Some(node) = nodes.get_mut(&key(path)) {
            change(node);
        }
    }

    /// Adds a second directory entry for the same physical file.
    pub fn hard_link(&self, existing: &str, link: &str) {
        let source = self
            .nodes
            .lock()
            .expect("lock")
            .get(&key(existing))
            .cloned();
        let Some(mut node) = source else { return };
        node.links += 1;
        self.edit(existing, |original| original.links += 1);
        self.dir(parent(link).unwrap_or(link));
        let name = link
            .rsplit_once('\\')
            .map_or(link, |(_, name)| name)
            .to_owned();
        node.path = link.to_owned();
        node.name = name.clone();
        let mut nodes = self.nodes.lock().expect("lock");
        if let Some(parent_node) = parent(link).and_then(|p| nodes.get_mut(&key(p))) {
            parent_node.children.push(name);
        }
        nodes.insert(key(link), node);
    }

    pub fn fault(&self, change: impl FnOnce(&mut Faults)) {
        change(&mut self.faults.lock().expect("lock"));
    }

    /// Blocks the listing of `path` until `release` is called.
    pub fn hold(&self, path: &str) {
        self.set_gate(path, false);
    }

    /// Blocks `open_dir` of `path` until `release` is called.
    pub fn hold_open(&self, path: &str) {
        self.set_gate(path, true);
    }

    fn set_gate(&self, path: &str, at_open: bool) {
        let mut gate = self.gate.lock().expect("lock");
        gate.path = Some(key(path));
        gate.at_open = at_open;
        gate.reached = false;
        gate.released = false;
    }

    pub fn wait_until_held(&self) {
        let mut gate = self.gate.lock().expect("lock");
        while !gate.reached {
            gate = self.signal.wait(gate).expect("wait");
        }
    }

    pub fn release(&self) {
        self.gate.lock().expect("lock").released = true;
        self.signal.notify_all();
    }

    fn pass_gate(&self, path: &str, at_open: bool) {
        let mut gate = self.gate.lock().expect("lock");
        if gate.at_open != at_open || gate.path.as_deref() != Some(key(path).as_str()) {
            return;
        }
        gate.reached = true;
        self.signal.notify_all();
        while !gate.released {
            gate = self.signal.wait(gate).expect("wait");
        }
    }

    fn node(&self, path: &str) -> Option<Node> {
        self.nodes.lock().expect("lock").get(&key(path)).cloned()
    }

    fn identity(node: &Node) -> FileIdentity {
        FileIdentity {
            volume_serial: VOLUME,
            file_id: node.id,
        }
    }
}

impl ScanPlatform for FakePlatform {
    type Dir = String;

    fn resolve_base(&self, base: KnownBase) -> Option<String> {
        self.bases.get(&base).cloned()
    }

    fn protected_roots(&self) -> ProtectedRoots {
        self.protected.clone()
    }

    fn now(&self) -> i64 {
        NOW
    }

    fn open_root(&self, path: &str) -> Result<OpenedRoot<String>, FsError> {
        if self.faults.lock().expect("lock").deny.contains(&key(path)) {
            return Err(FsError::AccessDenied);
        }
        let node = self.node(path).ok_or(FsError::NotFound)?;
        if node.attributes & attr::DIRECTORY == 0 {
            return Err(FsError::NotADirectory);
        }
        let mut ancestor = Some(path);
        while let Some(current) = ancestor {
            if let Some(component) = self.node(current) {
                match classify_root_component(component.attributes, component.reparse_tag) {
                    AttributeVerdict::Allowed => {}
                    AttributeVerdict::ReparsePoint => return Err(FsError::ReparsePoint),
                    AttributeVerdict::CloudOrOffline => return Err(FsError::NotLocal),
                    _ => return Err(FsError::Unsupported),
                }
            }
            ancestor = parent(current);
        }
        Ok(OpenedRoot {
            dir: node.path.clone(),
            identity: Self::identity(&node),
            canonical: node.path,
        })
    }

    fn open_dir(&self, path: &str, expected: FileIdentity) -> Result<OpenedDir<String>, FsError> {
        self.opened.lock().expect("lock").push(path.to_owned());
        self.pass_gate(path, true);
        let faults = self.faults.lock().expect("lock");
        if faults.deny.contains(&key(path)) {
            return Err(FsError::AccessDenied);
        }
        let swapped = faults.swapped.contains(&key(path));
        let changed = faults.attributes_on_open.get(&key(path)).copied();
        let panics = faults.panic_on_open.as_deref() == Some(key(path).as_str());
        drop(faults);
        assert!(!panics, "simulated worker panic");
        let node = self.node(path).ok_or(FsError::NotFound)?;
        if node.attributes & attr::REPARSE_POINT != 0 {
            return Err(FsError::ReparsePoint);
        }
        if swapped || Self::identity(&node) != expected {
            return Err(FsError::IdentityMismatch);
        }
        Ok(OpenedDir {
            dir: node.path,
            attributes: changed.unwrap_or(node.attributes),
        })
    }

    fn read_dir(
        &self,
        dir: &mut String,
        sink: &mut dyn FnMut(DirEntry) -> ControlFlow<()>,
    ) -> Result<(), FsError> {
        self.pass_gate(dir, false);
        let (denied, midway) = {
            let faults = self.faults.lock().expect("lock");
            (
                faults.deny_listing.contains(&key(dir)),
                faults.fail_midway.contains(&key(dir)),
            )
        };
        if denied {
            return Err(FsError::AccessDenied);
        }
        let children = self.node(dir).map(|node| node.children).unwrap_or_default();
        for (index, name) in children.iter().enumerate() {
            if midway && index == 1 {
                return Err(FsError::AccessDenied);
            }
            let Some(child) = self.node(&format!(r"{dir}\{name}")) else {
                continue;
            };
            let entry = DirEntry {
                name: (!child.name.contains('\u{FFFD}')).then(|| child.name.clone()),
                file_id: child.id,
                attributes: child.attributes,
                reparse_tag: child.reparse_tag,
                logical_size: child.size,
                times: child.times,
            };
            if sink(entry).is_break() {
                break;
            }
        }
        Ok(())
    }

    fn inspect_file(&self, path: &str, expected: FileIdentity) -> Result<FileDetails, FsError> {
        let faults = self.faults.lock().expect("lock");
        if faults.deny.contains(&key(path)) {
            return Err(FsError::AccessDenied);
        }
        if faults.vanish_on_inspect.contains(&key(path)) {
            return Err(FsError::NotFound);
        }
        let changed = faults.change_on_inspect.contains(&key(path));
        drop(faults);
        let node = self.node(path).ok_or(FsError::NotFound)?;
        if node.attributes & attr::REPARSE_POINT != 0 {
            return Err(FsError::ReparsePoint);
        }
        if Self::identity(&node) != expected {
            return Err(FsError::IdentityMismatch);
        }
        let mut times = node.times;
        if changed {
            times.written = NOW;
        }
        Ok(FileDetails {
            identity: Self::identity(&node),
            attributes: node.attributes,
            times,
            logical_size: node.size,
            allocated_size: node.allocated,
            links: node.links,
            delete_pending: false,
        })
    }
}
