import { useCallback, useEffect, useState } from "react";
import type { HistoryPage } from "../../shared/ipc/history";
import { acknowledgeCleanupRun, fetchCleanupHistory } from "./service";

export interface HistoryState {
  status: "loading" | "ready" | "error";
  data: HistoryPage | null;
  page: number;
  setPage: (page: number) => void;
  reload: () => void;
  /** Run whose acknowledgement is being saved. */
  acknowledging: string | null;
  /** Run whose last acknowledgement failed. */
  acknowledgeFailed: string | null;
  acknowledge: (planId: string) => Promise<void>;
}

/**
 * One page of the history. Only the answer to the latest request is kept, so
 * a slow page never replaces a newer one.
 */
export function useHistory(): HistoryState {
  const [page, setPage] = useState(0);
  const [version, setVersion] = useState(0);
  const [data, setData] = useState<HistoryPage | null>(null);
  // Which request the last answer belongs to: loading until the answer to
  // the current one arrives (a slow page never replaces a newer one).
  const [answered, setAnswered] = useState<{ key: string; failed: boolean } | null>(null);
  const [acknowledging, setAcknowledging] = useState<string | null>(null);
  const [acknowledgeFailed, setAcknowledgeFailed] = useState<string | null>(null);
  const key = `${page}:${version}`;

  useEffect(() => {
    let current = true;
    fetchCleanupHistory(page).then(
      (result) => {
        if (!current) return;
        setData(result);
        setAnswered({ key, failed: false });
      },
      () => {
        if (current) setAnswered({ key, failed: true });
      },
    );
    return () => {
      current = false;
    };
  }, [key, page]);

  const status: HistoryState["status"] =
    answered?.key !== key ? "loading" : answered.failed ? "error" : "ready";

  const reload = useCallback(() => setVersion((value) => value + 1), []);

  const acknowledge = useCallback(
    async (planId: string) => {
      setAcknowledging(planId);
      setAcknowledgeFailed(null);
      try {
        await acknowledgeCleanupRun(planId);
        reload();
      } catch {
        setAcknowledgeFailed(planId);
      } finally {
        setAcknowledging(null);
      }
    },
    [reload],
  );

  return {
    status,
    data,
    page,
    setPage,
    reload,
    acknowledging,
    acknowledgeFailed,
    acknowledge,
  };
}
