import { Badge } from "../../shared/components";
import { cx } from "../../shared/components/cx";
import { formatBytes } from "../../shared/format/bytes";
import { formatCount } from "../../shared/format/numbers";
import { messages } from "../../shared/i18n";
import type { CategoryReport, ScanCategoryId, SkipCounts } from "../../shared/ipc/scan";
import { categoryStatusTone, tallyNotes } from "./describe";

interface CategoryReportsProps {
  reports: CategoryReport[];
  selected: ScanCategoryId | null;
  onSelect: (id: ScanCategoryId) => void;
}

function skippedEntries(skipped: SkipCounts): [string, number][] {
  const labels = messages.scan.skipped;
  return (Object.keys(skipped) as (keyof SkipCounts)[])
    .filter((key) => skipped[key] > 0)
    .map((key) => [labels[key], skipped[key]]);
}

/** One block per category: status, totals, each authorized location and what was left out. */
export function CategoryReports({ reports, selected, onSelect }: CategoryReportsProps) {
  const t = messages.scan;

  return (
    <ul aria-label={messages.cleanupPage.categoriesLabel} className="grid gap-3 @4xl:grid-cols-2">
      {reports.map((report) => {
        const category = t.categories[report.category];
        const skipped = skippedEntries(report.skipped);
        const isSelected = selected === report.category;
        return (
          <li
            key={report.category}
            className={cx(
              "min-w-0 rounded-lg border bg-slate px-5 py-4",
              isSelected ? "border-ice/40" : "border-ridge",
            )}
          >
            <div className="flex flex-wrap items-center justify-between gap-3">
              <button
                type="button"
                aria-pressed={isSelected}
                onClick={() => onSelect(report.category)}
                className="min-w-0 truncate text-left text-base font-semibold text-snow hover:text-ice focus-visible:text-ice"
              >
                {category.label}
              </button>
              <Badge tone={categoryStatusTone[report.status]}>
                {t.categoryStatus[report.status]}
              </Badge>
            </div>
            <p className="mt-1 text-sm text-frost">
              {[
                t.stats.candidates(report.candidates),
                t.stats.reclaimable(
                  formatBytes(report.reclaimableBytes) ?? messages.common.noValue,
                ),
                t.stats.examined(report.filesExamined),
              ].join(" · ")}
            </p>
            {tallyNotes(report).map((note) => (
              <p key={note} className="mt-0.5 text-sm text-mist">
                {note}
              </p>
            ))}
            <ul className="mt-3 space-y-1 text-sm">
              {report.roots.map((root) => (
                <li key={root.location} className="flex min-w-0 flex-wrap justify-between gap-x-3">
                  <span className="truncate text-mist" title={root.path ?? undefined}>
                    {t.rootLocation[root.location]}
                  </span>
                  <span className="text-frost">{t.rootStatus[root.status]}</span>
                </li>
              ))}
            </ul>
            {skipped.length > 0 ? (
              <details className="mt-3 text-sm">
                <summary className="cursor-pointer text-mist hover:text-frost">
                  {t.skipped.title}
                </summary>
                <dl className="mt-2 grid grid-cols-[1fr_auto] gap-x-4 gap-y-1">
                  {skipped.map(([label, count]) => (
                    <div key={label} className="contents">
                      <dt className="text-mist">{label}</dt>
                      <dd className="text-right font-mono text-frost tabular-nums">
                        {formatCount(count)}
                      </dd>
                    </div>
                  ))}
                </dl>
              </details>
            ) : null}
          </li>
        );
      })}
    </ul>
  );
}
