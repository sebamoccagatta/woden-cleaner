import { messages, type Messages } from "../i18n";
import { Badge, type Tone } from "./Badge";

/** Why a panel has nothing to show. See `states` in the i18n catalog. */
export type StateKind = keyof Messages["states"];

const toneByKind: Record<StateKind, Tone> = {
  // The product lacks the feature: neutral, nothing the user can do.
  notImplemented: "neutral",
  // The user's data was never analyzed: cyan, the action that would change it.
  notAnalyzed: "info",
  // An analysis ran and found nothing: a real, positive result.
  noResults: "success",
};

export function StateBadge({ kind, className }: { kind: StateKind; className?: string }) {
  return (
    <Badge tone={toneByKind[kind]} className={className}>
      {messages.states[kind].label}
    </Badge>
  );
}
