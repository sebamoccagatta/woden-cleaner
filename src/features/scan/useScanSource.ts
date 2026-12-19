import { useCallback, useEffect, useRef, useState } from "react";
import { toIpcError, type IpcError } from "../../shared/ipc";
import {
  SCAN_CATEGORY_IDS,
  isActiveScanState,
  type ScanCategoryId,
  type ScanStatus,
  type ScanSummary,
} from "../../shared/ipc/scan";
import { cancelScan, fetchScanStatus, fetchScanSummary, startScan } from "./service";

/** Status polls while a scan is active; nothing polls otherwise. */
export const SCAN_POLL_MS = 500;

export type ScanErrorKind = "start" | "cancel" | "status";

export interface ScanSourceState {
  /** `null` until the first status read answers. */
  status: ScanStatus | null;
  /** Summary of the latest finished session, if any. */
  summary: ScanSummary | null;
  error: { kind: ScanErrorKind; error: IpcError } | null;
  selection: ScanCategoryId[];
  isStarting: boolean;
  isActive: boolean;
  toggle: (id: ScanCategoryId) => void;
  start: () => void;
  cancel: () => void;
}

/**
 * Identifies one request. `generation` changes when a new session is
 * requested, invalidating everything asked before; `ticket` grows with every
 * status request, so an older snapshot never replaces a newer one.
 */
interface RequestTag {
  generation: number;
  ticket: number;
}

/**
 * Owns the scan session seen by the UI. On mount it reads the current status
 * once (never starts a scan). While a session is running it polls the cheap
 * status command; when the session ends it loads the summary and stops.
 *
 * Responses can arrive out of order (a poll or summary of session A after
 * session B started). Each one is checked before it touches state: it must
 * belong to the current generation, a status must be newer than the last one
 * applied, and a summary or cancel answer must be for the session on screen.
 */
export function useScanSource(): ScanSourceState {
  const [status, setStatus] = useState<ScanStatus | null>(null);
  const [summary, setSummary] = useState<ScanSummary | null>(null);
  const [error, setError] = useState<ScanSourceState["error"]>(null);
  const [selection, setSelection] = useState<ScanCategoryId[]>([...SCAN_CATEGORY_IDS]);
  const [isStarting, setIsStarting] = useState(false);
  const mounted = useRef(true);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const generation = useRef(0);
  const issued = useRef(0);
  const applied = useRef(0);
  /** Session of the last applied status. */
  const session = useRef<string | null>(null);

  const tag = useCallback(
    (): RequestTag => ({ generation: generation.current, ticket: ++issued.current }),
    [],
  );
  const isCurrent = useCallback(
    (request: RequestTag) => mounted.current && request.generation === generation.current,
    [],
  );

  const stopPolling = useCallback(() => {
    if (timer.current !== null) {
      clearTimeout(timer.current);
      timer.current = null;
    }
  }, []);

  const loadSummary = useCallback(
    async (sessionId: string, request: RequestTag) => {
      const belongs = () => isCurrent(request) && session.current === sessionId;
      try {
        const next = await fetchScanSummary(sessionId);
        if (belongs() && next.sessionId === sessionId) setSummary(next);
      } catch (caught) {
        if (belongs()) setError({ kind: "status", error: toIpcError(caught) });
      }
    },
    [isCurrent],
  );

  // The timer calls the latest `apply` through this ref, so the chain never
  // captures a stale callback.
  const applyRef = useRef<(next: ScanStatus, request: RequestTag) => void>(() => undefined);

  // Applies a status snapshot: keeps polling while active, loads the summary once it ends.
  const apply = useCallback(
    (next: ScanStatus, request: RequestTag) => {
      // `>=` lets the poll retry re-apply the snapshot it already applied.
      if (!isCurrent(request) || request.ticket < applied.current) return;
      applied.current = request.ticket;
      session.current = next.sessionId;
      setStatus(next);
      stopPolling();
      if (isActiveScanState(next.state)) {
        timer.current = setTimeout(() => {
          timer.current = null;
          const poll = tag();
          void fetchScanStatus()
            .then((polled) => applyRef.current(polled, poll))
            .catch((caught: unknown) => {
              if (!isCurrent(request) || applied.current !== request.ticket) return;
              setError({ kind: "status", error: toIpcError(caught) });
              // The session is still running in Rust: try again on the next tick.
              applyRef.current(next, request);
            });
        }, SCAN_POLL_MS);
      } else if (next.sessionId) {
        void loadSummary(next.sessionId, request);
      }
    },
    [isCurrent, loadSummary, stopPolling, tag],
  );

  useEffect(() => {
    applyRef.current = apply;
  }, [apply]);

  useEffect(() => {
    mounted.current = true;
    const request = tag();
    void fetchScanStatus()
      .then((next) => apply(next, request))
      .catch((caught: unknown) => {
        if (isCurrent(request)) setError({ kind: "status", error: toIpcError(caught) });
      });
    return () => {
      mounted.current = false;
      stopPolling();
    };
  }, [apply, isCurrent, stopPolling, tag]);

  const isActive = status !== null && isActiveScanState(status.state);

  const toggle = useCallback((id: ScanCategoryId) => {
    setSelection((current) =>
      current.includes(id)
        ? current.filter((value) => value !== id)
        : SCAN_CATEGORY_IDS.filter((value) => value === id || current.includes(value)),
    );
  }, []);

  const start = useCallback(() => {
    if (isActive || isStarting || selection.length === 0) return;
    // A new session invalidates every answer still in flight for the old one.
    generation.current += 1;
    stopPolling();
    const request = tag();
    setIsStarting(true);
    setError(null);
    startScan(selection)
      .then((next) => {
        if (!isCurrent(request)) return;
        setSummary(null);
        apply(next, request);
      })
      .catch((caught: unknown) => {
        if (!isCurrent(request)) return;
        setError({ kind: "start", error: toIpcError(caught) });
        // Another session may be running (for example after a reload): resync.
        const resync = tag();
        void fetchScanStatus()
          .then((next) => apply(next, resync))
          .catch(() => undefined);
      })
      .finally(() => {
        if (mounted.current) setIsStarting(false);
      });
  }, [apply, isActive, isCurrent, isStarting, selection, stopPolling, tag]);

  const cancel = useCallback(() => {
    const sessionId = status?.sessionId;
    if (!sessionId || status?.state !== "running") return;
    const request = tag();
    cancelScan(sessionId)
      .then((next) => {
        if (next.sessionId === sessionId) apply(next, request);
      })
      .catch((caught: unknown) => {
        if (isCurrent(request) && session.current === sessionId) {
          setError({ kind: "cancel", error: toIpcError(caught) });
        }
      });
  }, [apply, isCurrent, status, tag]);

  return { status, summary, error, selection, isStarting, isActive, toggle, start, cancel };
}
