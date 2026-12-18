import { Card, StateBadge } from "../../shared/components";
import { messages } from "../../shared/i18n";

const FIELD_ORDER = ["os", "cpu", "memory", "device"] as const;

/** Spec sheet: label on the left, value on the right. Values are dashes until real data exists. */
export function SystemInfo() {
  const t = messages.dashboard.system;

  return (
    <Card title={t.title} aside={<StateBadge kind="notImplemented" />}>
      <dl className="divide-y divide-ridge/60">
        {FIELD_ORDER.map((field) => (
          <div
            key={field}
            className="flex items-baseline justify-between gap-4 py-3 first:pt-0 last:pb-0"
          >
            <dt className="text-base text-mist">{t.fields[field]}</dt>
            <dd>
              <span
                role="img"
                aria-label={messages.common.noValueLabel}
                className="font-mono text-base text-frost"
              >
                {messages.common.noValue}
              </span>
            </dd>
          </div>
        ))}
      </dl>
    </Card>
  );
}
