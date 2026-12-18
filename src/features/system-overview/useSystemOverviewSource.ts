import { useCallback, useEffect, useRef, useState } from "react";
import { toIpcError, type IpcError } from "../../shared/ipc";
import type { SystemOverview } from "../../shared/ipc/system";
import { fetchSystemOverview } from "./service";

/**
 * `loading`: first read in progress. `ready`: there is data (possibly stale
 * after a failed refresh). `error`: the first read failed and there is nothing to show.
 */
export type OverviewStatus = "loading" | "ready" | "error";

export interface SystemOverviewState {
  status: OverviewStatus;
  data: SystemOverview | null;
  /** Last failure; kept alongside stale data so the UI can say the refresh failed. */
  error: IpcError | null;
  isRefreshing: boolean;
  lastUpdated: Date | null;
  /** Starts a read unless one is already running. */
  refresh: () => void;
}

type Snapshot = Omit<SystemOverviewState, "refresh">;

const INITIAL: Snapshot = {
  status: "loading",
  data: null,
  error: null,
  isRefreshing: true,
  lastUpdated: null,
};

/**
 * Reads the system overview once on mount and again only on request: no
 * polling, no timers. Concurrent requests collapse into the one in flight.
 */
export function useSystemOverviewSource(): SystemOverviewState {
  const [snapshot, setSnapshot] = useState<Snapshot>(INITIAL);
  const inFlight = useRef(false);
  const mounted = useRef(true);

  const load = useCallback(async () => {
    if (inFlight.current) return;
    inFlight.current = true;
    setSnapshot((current) => (current.isRefreshing ? current : { ...current, isRefreshing: true }));

    try {
      const data = await fetchSystemOverview();
      if (mounted.current) {
        setSnapshot({
          status: "ready",
          data,
          error: null,
          isRefreshing: false,
          lastUpdated: new Date(),
        });
      }
    } catch (error) {
      if (mounted.current) {
        setSnapshot((current) => ({
          ...current,
          status: current.data ? "ready" : "error",
          error: toIpcError(error),
          isRefreshing: false,
        }));
      }
    } finally {
      inFlight.current = false;
    }
  }, []);

  useEffect(() => {
    mounted.current = true;
    void load();
    return () => {
      mounted.current = false;
    };
  }, [load]);

  const refresh = useCallback(() => {
    void load();
  }, [load]);

  return { ...snapshot, refresh };
}
