import { createContext, useContext, type ReactNode } from "react";
import { useScanSource, type ScanSourceState } from "./useScanSource";

const ScanContext = createContext<ScanSourceState | null>(null);

/** One scan session shared by Inicio and Limpieza; survives navigation between sections. */
export function ScanProvider({ children }: { children: ReactNode }) {
  const state = useScanSource();
  return <ScanContext.Provider value={state}>{children}</ScanContext.Provider>;
}

// The hook lives next to its provider on purpose; they are one unit.
// eslint-disable-next-line react-refresh/only-export-components
export function useScan(): ScanSourceState {
  const state = useContext(ScanContext);
  if (!state) throw new Error("useScan must be used inside <ScanProvider>");
  return state;
}
