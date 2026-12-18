import { render, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { messages } from "../../shared/i18n";
import { GIB, makeDrive } from "../../tests/overviewFixtures";
import { DriveList } from "./DriveList";

const t = messages.dashboard.storage;

function capacity(usedPercent: number) {
  const totalBytes = 1000 * GIB;
  const usedBytes = Math.round((totalBytes * usedPercent) / 100);
  return {
    totalBytes,
    usedBytes,
    availableBytes: totalBytes - usedBytes,
    usedPercent,
    volumeFreeBytes: null,
  };
}

describe("DriveList", () => {
  it("shows letter, label, sizes, file system, kind and the system marker", () => {
    render(<DriveList drives={[makeDrive()]} />);

    expect(screen.getByRole("progressbar", { name: "Windows (C:)" })).toBeInTheDocument();
    expect(screen.getByText("200,0 GiB de 500,0 GiB")).toBeInTheDocument();
    expect(screen.getByText("300,0 GiB libres · 40 % ocupado · NTFS · SSD")).toBeInTheDocument();
    expect(screen.getByText(t.systemBadge)).toBeInTheDocument();
    expect(screen.queryByText(t.removableBadge)).toBeNull();
  });

  it("names unlabeled volumes and hides an unknown storage kind", () => {
    render(
      <DriveList drives={[makeDrive({ label: null, storageKind: "unknown", isSystem: false })]} />,
    );
    expect(screen.getByRole("progressbar", { name: "Disco local (C:)" })).toBeInTheDocument();
    expect(screen.getByText("300,0 GiB libres · 40 % ocupado · NTFS")).toBeInTheDocument();
    expect(screen.queryByText("SSD")).toBeNull();
    expect(screen.queryByText("HDD")).toBeNull();
  });

  it("marks removable volumes", () => {
    render(<DriveList drives={[makeDrive({ isRemovable: true, isSystem: false })]} />);
    expect(screen.getByText(t.removableBadge)).toBeInTheDocument();
  });

  it.each([
    [84.9, null],
    [85, t.levelWarning],
    [94.9, t.levelWarning],
    [95, t.levelCritical],
    [100, t.levelCritical],
  ])("at %s %% occupancy it shows %s", (percent, expected) => {
    render(<DriveList drives={[makeDrive({ capacity: capacity(percent) })]} />);
    for (const text of [t.levelWarning, t.levelCritical]) {
      if (text === expected) expect(screen.getByText(text)).toBeInTheDocument();
      else expect(screen.queryByText(text)).toBeNull();
    }
  });

  it("describes occupancy, not disk health", () => {
    render(<DriveList drives={[makeDrive({ capacity: capacity(97) })]} />);
    expect(screen.getByText(t.levelCritical)).toBeInTheDocument();
    expect(screen.queryByText(/salud|health|falla/i)).toBeNull();
  });

  it("shows no gauge or figures for a volume without readable capacity", () => {
    render(<DriveList drives={[makeDrive({ capacity: null })]} />);
    const row = screen.getByRole("listitem");
    expect(within(row).queryByRole("progressbar")).toBeNull();
    expect(within(row).getByText(t.capacityUnavailable)).toBeInTheDocument();
    expect(within(row).queryByText(/GB/)).toBeNull();
    expect(within(row).getByText(messages.common.noValueLabel)).toBeInTheDocument();
  });

  it("shows partial volume data without a file system", () => {
    render(<DriveList drives={[makeDrive({ fileSystem: null, storageKind: "unknown" })]} />);
    expect(screen.getByText("300,0 GiB libres · 40 % ocupado")).toBeInTheDocument();
  });

  it("renders every volume once, keyed by id", () => {
    render(
      <DriveList
        drives={[
          makeDrive(),
          makeDrive({ id: "vol-d", letter: "D:", label: "Datos", isSystem: false }),
          makeDrive({ id: "vol-g", letter: "G:", label: null, isSystem: false }),
        ]}
      />,
    );
    expect(screen.getAllByRole("listitem")).toHaveLength(3);
    expect(screen.getByRole("progressbar", { name: "Datos (D:)" })).toBeInTheDocument();
    expect(screen.getByRole("progressbar", { name: "Disco local (G:)" })).toBeInTheDocument();
  });
});

describe("DriveList quota note", () => {
  it("explains a quota only when the whole volume has more free space than the user", () => {
    render(
      <DriveList
        drives={[
          makeDrive({
            capacity: {
              totalBytes: 100 * GIB,
              usedBytes: 70 * GIB,
              availableBytes: 30 * GIB,
              usedPercent: 70,
              volumeFreeBytes: 400 * GIB,
            },
          }),
        ]}
      />,
    );
    expect(screen.getByText(t.volumeFree("400,0 GiB"))).toBeInTheDocument();
  });

  it("stays silent when the volume free space matches the user's", () => {
    render(<DriveList drives={[makeDrive()]} />);
    expect(screen.queryByText(/cuota de disco/)).toBeNull();
  });
});
