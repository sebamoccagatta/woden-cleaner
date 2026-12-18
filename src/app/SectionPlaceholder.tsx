import { Check } from "lucide-react";
import { EmptyState, PageHeader } from "../shared/components";
import { messages } from "../shared/i18n";
import { getSection, type SectionId } from "./sections";

type PlaceholderId = Exclude<SectionId, "home">;

/** The dashed panel: the section's own icon, one message, and what it will do. */
export function PlaceholderPanel({ id }: { id: PlaceholderId }) {
  const copy = messages.sections[id];
  const { icon } = getSection(id);

  return (
    <div className="grid gap-x-12 gap-y-8 rounded-lg border border-dashed border-ridge px-8 py-10 @3xl:grid-cols-[minmax(0,3fr)_minmax(0,2fr)] @3xl:items-center">
      <EmptyState
        size="default"
        kind="notImplemented"
        icon={icon}
        title={copy.emptyTitle}
        description={copy.emptyDescription}
      />
      <ul className="flex flex-col gap-3 border-t border-ridge/60 pt-6 @3xl:border-t-0 @3xl:border-l @3xl:pt-0 @3xl:pl-10">
        {copy.capabilities.map((capability) => (
          <li key={capability} className="flex items-start gap-3 text-base text-frost">
            <Check aria-hidden="true" className="mt-1 size-4 shrink-0 text-ice" strokeWidth={2} />
            {capability}
          </li>
        ))}
      </ul>
    </div>
  );
}

/**
 * Honest empty state for sections whose feature branch has not landed yet.
 * One message, the section's own icon, and what the section will do: no fake
 * data and no actions.
 */
export function SectionPlaceholder({ id }: { id: PlaceholderId }) {
  const copy = messages.sections[id];

  return (
    <>
      <PageHeader title={copy.label} description={copy.description} />
      <PlaceholderPanel id={id} />
    </>
  );
}
