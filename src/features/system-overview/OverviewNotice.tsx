import { Button } from "../../shared/components";
import { messages } from "../../shared/i18n";
import { formatClock } from "./describe";
import type { SystemOverviewState } from "./useSystemOverviewSource";

const t = messages.overview;

interface NoticeProps {
  tone: "danger" | "warning";
  title: string;
  description: string;
  role: "alert" | "status";
  onRetry?: () => void;
  retryDisabled?: boolean;
}

function Notice({ tone, title, description, role, onRetry, retryDisabled }: NoticeProps) {
  const border = tone === "danger" ? "border-ember/40 bg-ember/10" : "border-amber/40 bg-amber/10";

  return (
    <div
      role={role}
      className={`mb-6 flex flex-wrap items-center justify-between gap-x-6 gap-y-3 rounded-lg border px-5 py-3.5 ${border}`}
    >
      <div className="min-w-0">
        <p className="text-base font-semibold text-snow">{title}</p>
        <p className="mt-0.5 text-sm text-frost">{description}</p>
      </div>
      {onRetry ? (
        <Button size="sm" onClick={onRetry} disabled={retryDisabled}>
          {t.retry}
        </Button>
      ) : null}
    </div>
  );
}

/**
 * Tells the user what is missing and why, without hiding what is available:
 * a failed first read, a failed refresh over older data, or sections the
 * machine did not answer.
 */
export function OverviewNotice({ state }: { state: SystemOverviewState }) {
  const { status, data, error, lastUpdated, isRefreshing, refresh } = state;

  if (status === "error") {
    return (
      <Notice
        role="alert"
        tone="danger"
        title={t.notice.errorTitle}
        description={t.notice.errorDescription}
        onRetry={refresh}
        retryDisabled={isRefreshing}
      />
    );
  }

  if (error && data) {
    return (
      <Notice
        role="alert"
        tone="warning"
        title={t.notice.staleTitle}
        description={lastUpdated ? t.notice.staleDescription(formatClock(lastUpdated)) : ""}
        onRetry={refresh}
        retryDisabled={isRefreshing}
      />
    );
  }

  if (data && data.unavailable.length > 0) {
    const names = data.unavailable.map((section) => t.sections[section].toLowerCase()).join(", ");
    return (
      <Notice
        role="status"
        tone="warning"
        title={t.notice.partialTitle}
        description={t.notice.partialDescription(names)}
      />
    );
  }

  return null;
}
