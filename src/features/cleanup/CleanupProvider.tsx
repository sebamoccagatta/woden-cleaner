import { createContext, useContext, type ReactNode } from "react";
import { useScan } from "../scan";
import { usePlanFlow, type PlanFlowState } from "./usePlanFlow";
import { useSelection, type CandidateSelection } from "./useSelection";

interface CleanupState {
  selection: CandidateSelection;
  flow: PlanFlowState;
}

const CleanupContext = createContext<CleanupState | null>(null);

/**
 * Selection, plan and simulation of the latest scan. Lives above the section
 * view, so leaving Limpieza never hides a running simulation or its cancel
 * control; both are keyed by the scan session and reset with a new one.
 */
export function CleanupProvider({ children }: { children: ReactNode }) {
  const { summary } = useScan();
  const sessionId = summary?.sessionId ?? null;
  const selection = useSelection(sessionId);
  const flow = usePlanFlow(sessionId, selection);
  return <CleanupContext.Provider value={{ selection, flow }}>{children}</CleanupContext.Provider>;
}

// The hook lives next to its provider on purpose; they are one unit.
// eslint-disable-next-line react-refresh/only-export-components
export function useCleanup(): CleanupState {
  const state = useContext(CleanupContext);
  if (!state) throw new Error("useCleanup must be used inside <CleanupProvider>");
  return state;
}
