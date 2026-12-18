import { describe, expect, it } from "vitest";
import { formatBytes, formatPercent } from "./bytes";

describe("formatBytes", () => {
  it("formats with binary steps and IEC labels that match the math", () => {
    expect(formatBytes(0)).toBe("0 B");
    expect(formatBytes(1023)).toBe("1023 B");
    expect(formatBytes(1024)).toBe("1,0 KiB");
    expect(formatBytes(1536)).toBe("1,5 KiB");
    expect(formatBytes(5 * 1024 ** 2)).toBe("5,0 MiB");
    expect(formatBytes(5 * 1024 ** 3)).toBe("5,0 GiB");
    expect(formatBytes(2 * 1024 ** 4)).toBe("2,0 TiB");
  });

  it("never uses decimal (SI) labels", () => {
    for (const bytes of [1024, 1024 ** 2, 1024 ** 3, 1024 ** 4]) {
      expect(formatBytes(bytes)).toMatch(/ (KiB|MiB|GiB|TiB)$/);
    }
  });

  it("caps at TiB instead of overflowing", () => {
    expect(formatBytes(1024 ** 5)).toBe("1024,0 TiB");
  });

  it("returns null for values that cannot be a size so callers show 'no data'", () => {
    expect(formatBytes(-1)).toBeNull();
    expect(formatBytes(Number.NaN)).toBeNull();
    expect(formatBytes(Number.POSITIVE_INFINITY)).toBeNull();
  });
});

describe("formatPercent", () => {
  it("uses a decimal comma and a spaced percent sign", () => {
    expect(formatPercent(87.3)).toBe("87,3 %");
    expect(formatPercent(75)).toBe("75 %");
    expect(formatPercent(0)).toBe("0 %");
  });

  it("returns null for values that cannot be a percentage", () => {
    expect(formatPercent(Number.NaN)).toBeNull();
    expect(formatPercent(-1)).toBeNull();
  });
});
