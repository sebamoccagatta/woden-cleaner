import { formatBytes, formatPercent } from "../../shared/format/bytes";
import { messages } from "../../shared/i18n";
import type { CpuInfo, MemoryInfo, OsInfo } from "../../shared/ipc/system";

/** A value line plus an optional secondary line. `null` primary means "not available". */
export interface FieldText {
  primary: string | null;
  secondary: string | null;
}

const t = messages.dashboard.system;

export function describeOs(os: OsInfo): FieldText {
  const secondary = [
    os.release ? t.os.release(os.release) : null,
    t.os.build(os.build),
    os.architecture === "unknown" ? null : t.os.architecture[os.architecture],
  ].filter((part): part is string => part !== null);

  return {
    primary: os.edition ? `${os.name} ${os.edition}` : os.name,
    secondary: secondary.join(" · "),
  };
}

export function describeCpu(cpu: CpuInfo): FieldText {
  const secondary = [
    cpu.physicalCores !== null ? t.cpu.physicalCores(cpu.physicalCores) : null,
    cpu.logicalProcessors !== null ? t.cpu.logicalProcessors(cpu.logicalProcessors) : null,
  ].filter((part): part is string => part !== null);

  return { primary: cpu.model, secondary: secondary.length > 0 ? secondary.join(" · ") : null };
}

export function describeMemory(memory: MemoryInfo): FieldText {
  const used = formatBytes(memory.usedBytes);
  const usable = formatBytes(memory.usableBytes);
  const available = formatBytes(memory.availableBytes);
  const percent = formatPercent(memory.usedPercent);
  if (used === null || usable === null) return { primary: null, secondary: null };

  const installed = memory.installedBytes !== null ? formatBytes(memory.installedBytes) : null;
  const reserved = memory.reservedBytes !== null ? formatBytes(memory.reservedBytes) : null;
  const secondary = [
    available !== null && percent !== null ? t.memory.detail(percent, available) : null,
    installed !== null ? t.memory.installed(installed) : null,
    reserved !== null && reserved !== formatBytes(0) ? t.memory.reserved(reserved) : null,
  ].filter((part): part is string => part !== null);

  return {
    primary: t.memory.usage(used, usable),
    secondary: secondary.length > 0 ? secondary.join(" · ") : null,
  };
}

/** Clock time of a refresh, e.g. "14:32:05". */
export function formatClock(date: Date): string {
  return date.toLocaleTimeString("es-AR", {
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
    hour12: false,
  });
}
