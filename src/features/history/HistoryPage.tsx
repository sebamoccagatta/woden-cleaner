import { useId } from "react";
import { History } from "lucide-react";
import { Button, EmptyState, PageHeader } from "../../shared/components";
import { messages } from "../../shared/i18n";
import type { HistoryPage as HistoryData } from "../../shared/ipc/history";
import { RunEntry } from "./RunEntry";
import { useHistory } from "./useHistory";

const t = messages.historyPage;

function StorageNotice({ storage }: { storage: HistoryData["storage"] }) {
  if (storage.recordable || !storage.problem) return null;
  return (
    <div role="alert" className="mb-6 rounded-lg border border-amber/40 bg-amber/10 px-5 py-3.5">
      <p className="text-base font-semibold text-snow">{t.storage.title}</p>
      <p className="mt-0.5 text-sm text-frost">
        {t.storage.problem[storage.problem]} {t.storage.description}
      </p>
    </div>
  );
}

function AcknowledgementsNotice({ state }: { state: HistoryData["acknowledgements"] }) {
  if (state === "complete") return null;
  return (
    <p
      role="status"
      className="mb-6 rounded-lg border border-amber/40 bg-amber/10 px-5 py-3.5 text-sm text-frost"
    >
      {t.acknowledgements[state]}
    </p>
  );
}

function Pagination({
  data,
  disabled,
  onPage,
}: {
  data: HistoryData;
  disabled: boolean;
  onPage: (page: number) => void;
}) {
  const from = data.page * data.pageSize;
  const to = Math.min(from + data.runs.length, data.total);
  const last = Math.max(Math.ceil(data.total / data.pageSize) - 1, 0);
  if (data.total <= data.pageSize && data.page === 0) return null;
  return (
    <nav aria-label={t.pagination} className="flex items-center justify-end gap-2 px-6 py-3">
      <span className="mr-2 text-sm text-mist">{t.range(from + 1, to, data.total)}</span>
      <Button
        size="sm"
        disabled={disabled || data.page === 0}
        onClick={() => onPage(data.page - 1)}
      >
        {t.previous}
      </Button>
      <Button
        size="sm"
        disabled={disabled || data.page >= last}
        onClick={() => onPage(data.page + 1)}
      >
        {t.next}
      </Button>
    </nav>
  );
}

/** Read-only history of real executions, with notices that need attention. */
export function HistoryPage() {
  const section = messages.sections.history;
  const history = useHistory();
  const titleId = useId();
  const { data, status } = history;

  return (
    <>
      <PageHeader
        title={section.label}
        description={section.description}
        aside={
          <Button size="sm" onClick={history.reload} disabled={status === "loading"}>
            {t.refresh}
          </Button>
        }
      />

      {data ? <StorageNotice storage={data.storage} /> : null}
      {data ? <AcknowledgementsNotice state={data.acknowledgements} /> : null}

      {status === "error" ? (
        <div
          role="alert"
          className="mb-6 flex flex-wrap items-center justify-between gap-x-6 gap-y-3 rounded-lg border border-ember/40 bg-ember/10 px-5 py-3.5"
        >
          <p className="text-base font-semibold text-snow">{t.error}</p>
          <Button size="sm" onClick={history.reload}>
            {t.retry}
          </Button>
        </div>
      ) : null}

      <section
        aria-labelledby={titleId}
        aria-busy={status === "loading"}
        className="min-w-0 rounded-lg border border-ridge bg-slate"
      >
        <div className="border-b border-ridge/60 px-6 py-3.5">
          <h2 id={titleId} className="text-base font-semibold text-snow">
            {t.listLabel}
          </h2>
          <p className="mt-0.5 text-sm text-mist">{t.readOnly}</p>
        </div>

        {status === "loading" && !data ? (
          <p className="px-6 py-4 text-sm text-mist">{t.loading}</p>
        ) : null}

        {data && data.total === 0 ? (
          <div className="px-6 py-4">
            <EmptyState
              kind="noResults"
              icon={History}
              title={t.emptyTitle}
              description={t.emptyDescription}
            />
          </div>
        ) : null}

        {data && data.runs.length > 0 ? (
          <ul>
            {data.runs.map((run) => (
              <RunEntry
                key={run.planId}
                run={run}
                acknowledging={history.acknowledging === run.planId}
                acknowledgeFailed={history.acknowledgeFailed === run.planId}
                onAcknowledge={(planId) => void history.acknowledge(planId)}
              />
            ))}
          </ul>
        ) : null}

        {data && !data.complete ? (
          <p className="border-t border-ridge/60 px-6 py-3 text-sm text-amber">{t.incomplete}</p>
        ) : null}

        {data && data.runs.length > 0 ? (
          <p className="border-t border-ridge/60 px-6 py-3 text-sm text-mist">{t.sizesNote}</p>
        ) : null}

        {data ? (
          <Pagination data={data} disabled={status === "loading"} onPage={history.setPage} />
        ) : null}
      </section>
    </>
  );
}
