import { useCallback, useEffect, useRef, useState } from "react";
import { toIpcError, type IpcError } from "../../shared/ipc";
import { isActiveRunState, type ExecutionStatus, type PlanPreview } from "../../shared/ipc/cleanup";
import {
  cancelCleanup,
  createCleanupPlan,
  fetchCleanupExecution,
  invalidateCleanupPlan,
  simulateCleanup,
} from "./service";
import type { CandidateSelection } from "./useSelection";

/** Execution polls while a simulation runs; nothing polls otherwise. */
export const EXECUTION_POLL_MS = 300;

export type FlowStep = "idle" | "creating" | "plan" | "simulating" | "simulated";

export type FlowAction = "create" | "discard" | "simulate" | "cancel" | "status";

export interface PlanFlowState {
  step: FlowStep;
  plan: PlanPreview | null;
  execution: ExecutionStatus | null;
  error: { action: FlowAction; error: IpcError } | null;
  /** The plan's time-to-live passed: it can only be replaced. */
  expired: boolean;
  /** The selection changed after the plan was built: it no longer matches. */
  outdated: boolean;
  busy: boolean;
  create: () => void;
  discard: () => void;
  simulate: () => void;
  cancel: () => void;
  /** Leaves the results and returns to the selection. */
  reset: () => void;
}

interface Flow {
  step: FlowStep;
  sessionId: string | null;
  plan: PlanPreview | null;
  /** Selection key the plan was built from. */
  planKey: string | null;
  execution: ExecutionStatus | null;
}

const IDLE: Flow = { step: "idle", sessionId: null, plan: null, planKey: null, execution: null };

/** Backend answers to `invalidate` meaning the plan is gone and cannot run. */
const GONE = new Set(["planExpired", "planInvalidated", "planSuperseded", "unknownPlan"]);

/**
 * The execution the backend holds for `planId`, or `null` if it has none (or
 * cannot say). Used whenever a reply may hide an accepted execution.
 */
function findExecution(planId: string): Promise<ExecutionStatus | null> {
  return fetchCleanupExecution(planId)
    .then((status) => (status?.planId === planId ? status : null))
    .catch(() => null);
}

/**
 * Plan, preview and simulation for the current selection. Every answer is
 * checked against a generation counter, so a late reply about an older plan
 * or session never replaces what is on screen. Plans are immutable: a
 * changed selection marks the plan outdated and only a new plan can follow.
 *
 * An accepted execution is never hidden: while a simulation request or a
 * discard is pending, no other action on the plan is possible, and a failed
 * reply (an IPC error, `planConsumed`) is checked against the backend, which
 * says whether an execution of that plan exists; if so it is shown and
 * polled with its cancel control.
 */
export function usePlanFlow(
  sessionId: string | null,
  selection: CandidateSelection,
): PlanFlowState {
  const [flow, setFlow] = useState<Flow>(IDLE);
  const [error, setError] = useState<PlanFlowState["error"]>(null);
  const [busy, setBusy] = useState(false);
  const [now, setNow] = useState(() => Date.now());
  const generation = useRef(0);
  const mounted = useRef(true);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      if (timer.current !== null) clearTimeout(timer.current);
    };
  }, []);

  // A new scan session discards the whole flow.
  const current: Flow = flow.sessionId === sessionId ? flow : IDLE;
  const plan = current.plan;

  // Re-render once when the plan expires.
  useEffect(() => {
    if (!plan || current.step !== "plan") return;
    const remaining = plan.expiresAt - Date.now();
    if (remaining <= 0) return;
    const expiry = setTimeout(() => setNow(Date.now()), remaining);
    return () => clearTimeout(expiry);
  }, [plan, current.step]);

  const expired =
    plan !== null && current.step === "plan" && (plan.state === "expired" || now >= plan.expiresAt);
  const outdated = plan !== null && current.step === "plan" && current.planKey !== selection.key;

  const guard = useCallback(() => {
    const ticket = ++generation.current;
    return () => mounted.current && generation.current === ticket;
  }, []);

  const stopPolling = useCallback(() => {
    if (timer.current !== null) {
      clearTimeout(timer.current);
      timer.current = null;
    }
  }, []);

  // Polls until the execution leaves the active states or the answer stops
  // being current (new plan, new session, unmount).
  const poll = useCallback((planId: string, isCurrent: () => boolean) => {
    const schedule = () => {
      timer.current = setTimeout(() => {
        timer.current = null;
        fetchCleanupExecution(planId)
          .then((status) => {
            if (!isCurrent()) return;
            const running = isActiveRunState(status.state);
            setFlow((value) => ({
              ...value,
              step: running ? "simulating" : "simulated",
              execution: status,
            }));
            if (running) schedule();
          })
          .catch((caught: unknown) => {
            if (!isCurrent()) return;
            setError({ action: "status", error: toIpcError(caught) });
            schedule();
          });
      }, EXECUTION_POLL_MS);
    };
    schedule();
  }, []);

  // Shows the execution the backend accepted for `planId` and polls it while
  // it is active. Ignored if another plan is on screen by then.
  const adopt = useCallback(
    (planId: string, status: ExecutionStatus, isCurrent: () => boolean) => {
      const running = isActiveRunState(status.state);
      setFlow((value) =>
        value.plan?.planId === planId
          ? { ...value, step: running ? "simulating" : "simulated", execution: status }
          : value,
      );
      if (running) poll(planId, isCurrent);
    },
    [poll],
  );

  const create = useCallback(() => {
    if (!sessionId || selection.count === 0 || busy) return;
    stopPolling();
    const isCurrent = guard();
    const key = selection.key;
    setBusy(true);
    setError(null);
    setFlow({ ...IDLE, step: "creating", sessionId });
    createCleanupPlan(sessionId, selection.ids)
      .then((preview) => {
        if (!isCurrent()) return;
        setNow(Date.now());
        setFlow({ step: "plan", sessionId, plan: preview, planKey: key, execution: null });
      })
      .catch((caught: unknown) => {
        if (!isCurrent()) return;
        setFlow({ ...IDLE, sessionId });
        setError({ action: "create", error: toIpcError(caught) });
      })
      .finally(() => {
        if (mounted.current) setBusy(false);
      });
  }, [busy, guard, selection.count, selection.ids, selection.key, sessionId, stopPolling]);

  const discard = useCallback(() => {
    if (!plan || current.step !== "plan" || busy) return;
    const isCurrent = guard();
    const planId = plan.planId;
    setBusy(true);
    setError(null);
    // The plan stays on screen until the backend confirms it cannot run.
    invalidateCleanupPlan(planId)
      .then(() => {
        if (isCurrent()) setFlow({ ...IDLE, sessionId });
      })
      .catch((caught: unknown) => {
        if (!isCurrent()) return;
        const failure = toIpcError(caught);
        if (failure.code === "planConsumed") {
          // Already accepted for execution: show it instead of dropping it.
          return findExecution(planId).then((status) => {
            if (!isCurrent()) return;
            if (status) adopt(planId, status, isCurrent);
            else setError({ action: "discard", error: failure });
          });
        }
        if (GONE.has(failure.code)) setFlow({ ...IDLE, sessionId });
        else setError({ action: "discard", error: failure });
      })
      .finally(() => {
        if (mounted.current) setBusy(false);
      });
  }, [adopt, busy, current.step, guard, plan, sessionId]);

  const simulate = useCallback(() => {
    if (!plan || current.step !== "plan" || expired || outdated || busy) return;
    const isCurrent = guard();
    const planId = plan.planId;
    setBusy(true);
    setError(null);
    simulateCleanup(planId, plan.confirmation)
      .then((status) => {
        if (isCurrent()) adopt(planId, status, isCurrent);
      })
      .catch((caught: unknown) => {
        if (!isCurrent()) return;
        const failure = toIpcError(caught);
        // The request may have been accepted even though its reply failed:
        // the backend, not the reply, says whether an execution exists.
        return findExecution(planId).then((status) => {
          if (!isCurrent()) return;
          if (status) adopt(planId, status, isCurrent);
          else setError({ action: "simulate", error: failure });
        });
      })
      .finally(() => {
        if (mounted.current) setBusy(false);
      });
  }, [adopt, busy, current.step, expired, guard, outdated, plan]);

  const cancel = useCallback(() => {
    if (!plan || current.step !== "simulating") return;
    const planId = plan.planId;
    const ticket = generation.current;
    cancelCleanup(planId)
      .then((status) => {
        if (!mounted.current || generation.current !== ticket) return;
        setFlow((value) =>
          value.plan?.planId === planId && value.step === "simulating"
            ? { ...value, execution: status }
            : value,
        );
      })
      .catch((caught: unknown) => {
        if (mounted.current && generation.current === ticket) {
          setError({ action: "cancel", error: toIpcError(caught) });
        }
      });
  }, [current.step, plan]);

  const reset = useCallback(() => {
    if (current.step === "simulating") return;
    stopPolling();
    guard();
    setError(null);
    setFlow({ ...IDLE, sessionId });
  }, [current.step, guard, sessionId, stopPolling]);

  return {
    step: current.step,
    plan,
    execution: current.execution,
    error: flow.sessionId === sessionId ? error : null,
    expired,
    outdated,
    busy,
    create,
    discard,
    simulate,
    cancel,
    reset,
  };
}
