import { RefreshCw } from "lucide-react";
import { Button } from "../../shared/components";
import { messages } from "../../shared/i18n";
import { formatClock } from "./describe";
import type { SystemOverviewState } from "./useSystemOverviewSource";

const t = messages.overview;

/** Manual refresh and the time of the last successful read. Never refreshes by itself. */
export function RefreshControl({ state }: { state: SystemOverviewState }) {
  const { isRefreshing, lastUpdated, refresh } = state;

  return (
    <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
      <p role="status" className="text-sm text-mist">
        {lastUpdated ? (
          <time dateTime={lastUpdated.toISOString()}>
            {t.lastUpdated(formatClock(lastUpdated))}
          </time>
        ) : isRefreshing ? (
          t.loading
        ) : null}
      </p>
      <Button
        variant="secondary"
        size="sm"
        disabled={isRefreshing}
        aria-label={t.refreshLabel}
        aria-busy={isRefreshing}
        onClick={refresh}
      >
        <RefreshCw
          aria-hidden="true"
          className={isRefreshing ? "size-4 motion-safe:animate-spin" : "size-4"}
          strokeWidth={1.75}
        />
        {isRefreshing ? t.refreshing : t.refresh}
      </Button>
    </div>
  );
}
