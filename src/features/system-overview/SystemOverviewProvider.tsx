import { createContext, useContext, type ReactNode } from "react";
import { useSystemOverviewSource, type SystemOverviewState } from "./useSystemOverviewSource";

const SystemOverviewContext = createContext<SystemOverviewState | null>(null);

/** One read of the machine shared by every section that shows it (Inicio, Almacenamiento). */
export function SystemOverviewProvider({ children }: { children: ReactNode }) {
  const state = useSystemOverviewSource();
  return <SystemOverviewContext.Provider value={state}>{children}</SystemOverviewContext.Provider>;
}

// The hook lives next to its provider on purpose; they are one unit.
// eslint-disable-next-line react-refresh/only-export-components
export function useSystemOverview(): SystemOverviewState {
  const state = useContext(SystemOverviewContext);
  if (!state) throw new Error("useSystemOverview must be used inside <SystemOverviewProvider>");
  return state;
}
