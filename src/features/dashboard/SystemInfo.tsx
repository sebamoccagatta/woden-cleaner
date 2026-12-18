import { Card, StateBadge } from "../../shared/components";
import { messages } from "../../shared/i18n";
import type { SystemOverview } from "../../shared/ipc/system";
import {
  describeCpu,
  describeMemory,
  describeOs,
  type FieldText,
} from "../system-overview/describe";
import type { OverviewStatus } from "../system-overview/useSystemOverviewSource";

const FIELD_ORDER = ["os", "cpu", "memory", "device"] as const;
type Field = (typeof FIELD_ORDER)[number];

const NOT_AVAILABLE: FieldText = { primary: null, secondary: null };

function fieldText(field: Field, data: SystemOverview): FieldText {
  switch (field) {
    case "os":
      return data.os ? describeOs(data.os) : NOT_AVAILABLE;
    case "cpu":
      return data.cpu ? describeCpu(data.cpu) : NOT_AVAILABLE;
    case "memory":
      return data.memory ? describeMemory(data.memory) : NOT_AVAILABLE;
    case "device":
      return { primary: data.deviceName, secondary: null };
  }
}

function Value({ text, loading }: { text: FieldText; loading: boolean }) {
  if (loading) {
    return (
      <span className="font-mono text-base text-mist">
        {messages.dashboard.system.loadingValue}
      </span>
    );
  }
  if (text.primary === null) {
    return (
      <span
        role="img"
        aria-label={messages.common.noValueLabel}
        className="font-mono text-base text-frost"
      >
        {messages.common.noValue}
      </span>
    );
  }
  return (
    <>
      <span className="block font-mono text-base break-words text-frost">{text.primary}</span>
      {text.secondary ? (
        <span className="mt-0.5 block text-sm text-mist">{text.secondary}</span>
      ) : null}
    </>
  );
}

/** Spec sheet: label on the left, value on the right. A missing value is a dash, never a zero. */
export function SystemInfo({
  status,
  data,
}: {
  status: OverviewStatus;
  data: SystemOverview | null;
}) {
  const t = messages.dashboard.system;
  const loading = status === "loading";

  return (
    <Card
      title={t.title}
      aside={status === "error" ? <StateBadge kind="notAnalyzed" /> : undefined}
    >
      <dl className="divide-y divide-ridge/60">
        {FIELD_ORDER.map((field) => (
          <div
            key={field}
            className="flex items-baseline justify-between gap-6 py-3 first:pt-0 last:pb-0"
          >
            <dt className="shrink-0 text-base text-mist">{t.fields[field]}</dt>
            <dd className="min-w-0 text-right">
              <Value text={data ? fieldText(field, data) : NOT_AVAILABLE} loading={loading} />
            </dd>
          </div>
        ))}
      </dl>
    </Card>
  );
}
