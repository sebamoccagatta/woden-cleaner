import { describe, expect, it } from "vitest";
import { GIB, makeDrive } from "../../tests/overviewFixtures";
import { describeCpu, describeMemory, describeOs } from "./describe";
import { CRITICAL_THRESHOLD_PERCENT, WARNING_THRESHOLD_PERCENT, occupancyLevel } from "./occupancy";
import { summarizeStorage } from "./summary";

describe("occupancyLevel", () => {
  it("uses 85 % for warning and 95 % for critical, inclusive", () => {
    expect(WARNING_THRESHOLD_PERCENT).toBe(85);
    expect(CRITICAL_THRESHOLD_PERCENT).toBe(95);
    expect(occupancyLevel(0)).toBe("normal");
    expect(occupancyLevel(84.9)).toBe("normal");
    expect(occupancyLevel(85)).toBe("warning");
    expect(occupancyLevel(94.9)).toBe("warning");
    expect(occupancyLevel(95)).toBe("critical");
    expect(occupancyLevel(100)).toBe("critical");
  });
});

describe("summarizeStorage", () => {
  it("adds up distinct volumes and reports the overall occupancy", () => {
    const summary = summarizeStorage([
      makeDrive(),
      makeDrive({
        id: "vol-d",
        letter: "D:",
        capacity: {
          totalBytes: 500 * GIB,
          usedBytes: 400 * GIB,
          availableBytes: 100 * GIB,
          usedPercent: 80,
          volumeFreeBytes: null,
        },
      }),
    ]);
    expect(summary).toMatchObject({
      totalBytes: 1000 * GIB,
      usedBytes: 600 * GIB,
      availableBytes: 400 * GIB,
      usedPercent: 60,
      counted: 2,
      excluded: 0,
    });
  });

  it("never counts the same volume twice", () => {
    const summary = summarizeStorage([makeDrive(), makeDrive({ letter: "E:" })]);
    expect(summary?.counted).toBe(1);
    expect(summary?.totalBytes).toBe(500 * GIB);
  });

  it("leaves out volumes without readable capacity instead of counting them as zero", () => {
    const summary = summarizeStorage([makeDrive(), makeDrive({ id: "vol-x", capacity: null })]);
    expect(summary).toMatchObject({ counted: 1, excluded: 1, totalBytes: 500 * GIB });
  });

  it("has no summary when no volume has a capacity", () => {
    expect(summarizeStorage([])).toBeNull();
    expect(summarizeStorage([makeDrive({ capacity: null })])).toBeNull();
  });
});

describe("system field descriptions", () => {
  it("describes the OS with edition, release, build and architecture", () => {
    expect(
      describeOs({
        name: "Windows 11",
        edition: "Pro",
        version: "10.0.26100",
        release: "24H2",
        build: 26100,
        architecture: "x64",
      }),
    ).toEqual({
      primary: "Windows 11 Pro",
      secondary: "Versión 24H2 · compilación 26100 · 64 bits (x64)",
    });
  });

  it("omits what is unknown instead of inventing it", () => {
    expect(
      describeOs({
        name: "Windows 11",
        edition: null,
        version: "10.0.26100",
        release: null,
        build: 26100,
        architecture: "unknown",
      }),
    ).toEqual({ primary: "Windows 11", secondary: "compilación 26100" });
    expect(describeCpu({ model: null, physicalCores: null, logicalProcessors: null })).toEqual({
      primary: null,
      secondary: null,
    });
  });

  it("describes the processor with core and thread counts", () => {
    expect(describeCpu({ model: "X", physicalCores: 1, logicalProcessors: 2 })).toEqual({
      primary: "X",
      secondary: "1 núcleo físico · 2 procesadores lógicos",
    });
    expect(describeCpu({ model: "X", physicalCores: 8, logicalProcessors: null }).secondary).toBe(
      "8 núcleos físicos",
    );
  });

  it("describes memory with IEC units, installed and reserved memory apart", () => {
    expect(
      describeMemory({
        usableBytes: 28 * GIB,
        availableBytes: 16 * GIB,
        usedBytes: 12 * GIB,
        usedPercent: 42.9,
        installedBytes: 32 * GIB,
        reservedBytes: 4 * GIB,
      }),
    ).toEqual({
      primary: "12,0 GiB en uso de 28,0 GiB utilizables",
      secondary:
        "42,9 % de uso · 16,0 GiB disponibles · 32,0 GiB instalados · 4,0 GiB reservados por hardware y firmware",
    });
  });

  it("omits the installed and reserved parts when they are unknown", () => {
    expect(
      describeMemory({
        usableBytes: 16 * GIB,
        availableBytes: 4 * GIB,
        usedBytes: 12 * GIB,
        usedPercent: 75,
        installedBytes: null,
        reservedBytes: null,
      }).secondary,
    ).toBe("75 % de uso · 4,0 GiB disponibles");
  });

  it("does not claim reserved memory when installed equals usable", () => {
    expect(
      describeMemory({
        usableBytes: 16 * GIB,
        availableBytes: 4 * GIB,
        usedBytes: 12 * GIB,
        usedPercent: 75,
        installedBytes: 16 * GIB,
        reservedBytes: 0,
      }).secondary,
    ).toBe("75 % de uso · 4,0 GiB disponibles · 16,0 GiB instalados");
  });
});
