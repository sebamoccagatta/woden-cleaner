import { useCallback, useMemo, useState } from "react";
import { MAX_PLAN_ITEMS } from "../../shared/ipc/cleanup";
import type { Candidate, ScanCategoryId } from "../../shared/ipc/scan";

export interface SelectedEntry {
  id: string;
  category: ScanCategoryId;
  allocatedBytes: number | null;
}

export interface CandidateSelection {
  /** Ids in the order they were selected. Opaque: Rust resolves them. */
  ids: string[];
  count: number;
  /** Sum of the known allocated sizes: an estimate, not freed space. */
  bytes: number;
  /** Some selected entry has no known size. */
  partialBytes: boolean;
  full: boolean;
  /** Stable key of the current selection (to tell when a plan is outdated). */
  key: string;
  isSelected: (id: string) => boolean;
  /** Only candidates the backend marked authorizable, from this session. */
  toggle: (candidate: Candidate) => void;
  clear: () => void;
}

interface SelectionState {
  sessionId: string | null;
  entries: Map<string, SelectedEntry>;
}

const EMPTY = new Map<string, SelectedEntry>();

/**
 * Candidate selection by id, kept across pages, searches, filters and
 * categories. Nothing is preselected. Selecting is only possible for
 * candidates Rust marked as authorizable; a new scan session drops the whole
 * selection, so ids of an old session can never reach a plan.
 */
export function useSelection(sessionId: string | null): CandidateSelection {
  const [state, setState] = useState<SelectionState>({ sessionId, entries: EMPTY });
  // Entries of another session are never shown or sent.
  const entries = state.sessionId === sessionId ? state.entries : EMPTY;

  const toggle = useCallback(
    (candidate: Candidate) => {
      if (!sessionId || candidate.sessionId !== sessionId) return;
      setState((current) => {
        const base = current.sessionId === sessionId ? current.entries : EMPTY;
        const next = new Map(base);
        if (next.has(candidate.id)) {
          next.delete(candidate.id);
        } else {
          if (!candidate.cleanup.authorizable || next.size >= MAX_PLAN_ITEMS) return current;
          next.set(candidate.id, {
            id: candidate.id,
            category: candidate.category,
            allocatedBytes: candidate.allocatedBytes,
          });
        }
        return { sessionId, entries: next };
      });
    },
    [sessionId],
  );

  const clear = useCallback(() => setState({ sessionId, entries: EMPTY }), [sessionId]);
  const isSelected = useCallback((id: string) => entries.has(id), [entries]);

  return useMemo(() => {
    const ids = [...entries.keys()];
    let bytes = 0;
    let partialBytes = false;
    for (const entry of entries.values()) {
      if (entry.allocatedBytes === null) partialBytes = true;
      else bytes += entry.allocatedBytes;
    }
    return {
      ids,
      count: ids.length,
      bytes: Math.min(bytes, Number.MAX_SAFE_INTEGER),
      partialBytes,
      full: ids.length >= MAX_PLAN_ITEMS,
      key: `${sessionId ?? ""}:${[...ids].sort().join(",")}`,
      isSelected,
      toggle,
      clear,
    };
  }, [entries, isSelected, sessionId, toggle, clear]);
}
