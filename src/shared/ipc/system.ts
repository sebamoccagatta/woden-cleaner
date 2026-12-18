/**
 * Models returned by `get_system_overview`. Mirror of
 * `src-tauri/src/system/models.rs` (camelCase over IPC): keep both in sync.
 *
 * Sizes are bytes. `null` always means "unknown", never zero.
 */

export type OverviewSection = "os" | "cpu" | "memory" | "device" | "storage";

export type Architecture = "x64" | "arm64" | "x86" | "unknown";

export interface OsInfo {
  /** "Windows 11". */
  name: string;
  /** "Pro", "Home"…; null when not recognized. */
  edition: string | null;
  /** major.minor.build, e.g. "10.0.26100". */
  version: string;
  /** Feature release, e.g. "24H2". */
  release: string | null;
  build: number;
  architecture: Architecture;
}

export interface CpuInfo {
  model: string | null;
  physicalCores: number | null;
  logicalProcessors: number | null;
}

export interface MemoryInfo {
  /** Physical memory Windows can use. */
  usableBytes: number;
  availableBytes: number;
  /** usable - available. */
  usedBytes: number;
  /** Over the usable memory, 0–100, one decimal. */
  usedPercent: number;
  /** RAM physically installed; null if unknown or inconsistent. */
  installedBytes: number | null;
  /** installed - usable: reserved by hardware and firmware. Null when installed is. */
  reservedBytes: number | null;
}

/**
 * Space for the current user (GetDiskFreeSpaceExW). With disk quotas,
 * totalBytes is the user's limit, not the physical size of the volume.
 */
export interface DriveCapacity {
  /** Capacity accessible to the user. */
  totalBytes: number;
  /** total - available, same (user) scope. */
  usedBytes: number;
  /** Free space the user can still write. */
  availableBytes: number;
  /** Occupancy 0–100, one decimal. Not a health indicator. */
  usedPercent: number;
  /** Free space of the whole volume, regardless of quotas. Informative only. */
  volumeFreeBytes: number | null;
}

export type StorageKind = "ssd" | "hdd" | "unknown";

/** A local volume (what Windows gives a letter), not a physical disk. */
export interface DriveInfo {
  /** Opaque key, stable while the volume exists. */
  id: string;
  /** "C:". */
  letter: string;
  label: string | null;
  fileSystem: string | null;
  /** null when the volume answered but its size could not be read. */
  capacity: DriveCapacity | null;
  isSystem: boolean;
  isRemovable: boolean;
  storageKind: StorageKind;
  /** Physical disk number when the volume lives on exactly one disk. */
  diskNumber: number | null;
}

export interface StorageInfo {
  drives: DriveInfo[];
}

export interface SystemOverview {
  os: OsInfo | null;
  cpu: CpuInfo | null;
  memory: MemoryInfo | null;
  deviceName: string | null;
  storage: StorageInfo | null;
  /** Sections that could not be read. */
  unavailable: OverviewSection[];
}
