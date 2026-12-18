import type { DriveInfo, SystemOverview } from "../shared/ipc/system";

/** Fixed, hardware-independent data: tests never read the real machine. */
export const GIB = 1024 ** 3;

export function makeDrive(overrides: Partial<DriveInfo> = {}): DriveInfo {
  return {
    id: "vol-c",
    letter: "C:",
    label: "Windows",
    fileSystem: "NTFS",
    capacity: {
      totalBytes: 500 * GIB,
      usedBytes: 200 * GIB,
      availableBytes: 300 * GIB,
      usedPercent: 40,
      volumeFreeBytes: 300 * GIB,
    },
    isSystem: true,
    isRemovable: false,
    storageKind: "ssd",
    diskNumber: 0,
    ...overrides,
  };
}

export function makeOverview(overrides: Partial<SystemOverview> = {}): SystemOverview {
  return {
    os: {
      name: "Windows 11",
      edition: "Pro",
      version: "10.0.26100",
      release: "24H2",
      build: 26100,
      architecture: "x64",
    },
    cpu: { model: "Test CPU @ 3.0GHz", physicalCores: 6, logicalProcessors: 12 },
    memory: {
      usableBytes: 16 * GIB,
      availableBytes: 4 * GIB,
      usedBytes: 12 * GIB,
      usedPercent: 75,
      installedBytes: 16 * GIB,
      reservedBytes: 0,
    },
    deviceName: "TEST-PC",
    storage: {
      drives: [
        makeDrive(),
        makeDrive({
          id: "vol-d",
          letter: "D:",
          label: "Datos",
          capacity: {
            totalBytes: 1000 * GIB,
            usedBytes: 900 * GIB,
            availableBytes: 100 * GIB,
            usedPercent: 90,
            volumeFreeBytes: 100 * GIB,
          },
          isSystem: false,
          storageKind: "hdd",
        }),
      ],
    },
    unavailable: [],
    ...overrides,
  };
}

/** A promise settled from the outside, to hold a request "in flight". */
export function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}
