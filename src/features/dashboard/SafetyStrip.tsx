import { EyeOff, Lock, ShieldCheck, UserRound, type LucideIcon } from "lucide-react";
import { messages } from "../../shared/i18n";

const ICONS: readonly LucideIcon[] = [Lock, ShieldCheck, UserRound, EyeOff];

/** Compact pledges: short titles for scanning, full sentence kept for assistive tech and tooltips. */
export function SafetyStrip() {
  const t = messages.dashboard.safety;

  return (
    <section aria-label={t.label}>
      <ul className="grid gap-x-6 gap-y-3 @xl:grid-cols-2 @4xl:grid-cols-4">
        {t.items.map((item, index) => {
          const Icon = ICONS[index];
          return (
            <li
              key={item.title}
              title={item.description}
              className="flex items-center gap-3 text-base text-frost"
            >
              <Icon aria-hidden="true" className="size-5 shrink-0 text-aurora" strokeWidth={1.75} />
              <span>
                {item.title}
                <span className="sr-only">. {item.description}</span>
              </span>
            </li>
          );
        })}
      </ul>
    </section>
  );
}
