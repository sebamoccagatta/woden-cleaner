import { useEffect, useState } from "react";
import { History } from "lucide-react";
import { Button } from "../../shared/components";
import { messages } from "../../shared/i18n";
import type { HistoryPage } from "../../shared/ipc/history";
import { fetchCleanupHistory } from "./service";

const t = messages.dashboard.historyNotice;

/**
 * Discreet notice for Inicio: runs that need attention and were not
 * acknowledged, or a journal that cannot record new executions. Shows
 * nothing otherwise. Read failures remain visible as uncertainty.
 */
export function HistoryNotice({ onOpen }: { onOpen?: () => void }) {
  const [failed, setFailed] = useState(false);
  const [data, setData] = useState<HistoryPage | null>(null);

  useEffect(() => {
    let current = true;
    fetchCleanupHistory(0).then(
      (result) => {
        if (current) setData(result);
      },
      () => {
        if (current) setFailed(true);
      },
    );
    return () => {
      current = false;
    };
  }, []);

  if (!data && !failed) return null;
  const lines = [
    ...(failed ? [t.unavailable] : []),
    ...(data && data.attention > 0 ? [t.attention(data.attention)] : []),
    ...(data && !data.storage.recordable ? [t.storage] : []),
    ...(data && !data.complete ? [t.incomplete] : []),
  ];
  if (lines.length === 0) return null;

  return (
    <div
      role="status"
      className="flex flex-wrap items-center justify-between gap-x-6 gap-y-2 rounded-lg border border-ridge bg-slate px-5 py-3"
    >
      <p className="flex items-center gap-2 text-sm text-frost">
        <History aria-hidden="true" className="size-4 shrink-0 text-amber" strokeWidth={1.75} />
        {lines.join(" ")}
      </p>
      {onOpen ? (
        <Button size="sm" variant="ghost" onClick={onOpen}>
          {t.open}
        </Button>
      ) : null}
    </div>
  );
}
