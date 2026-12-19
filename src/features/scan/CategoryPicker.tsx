import { useId } from "react";
import { messages } from "../../shared/i18n";
import { SCAN_CATEGORY_IDS, type ScanCategoryId } from "../../shared/ipc/scan";

interface CategoryPickerProps {
  selection: ScanCategoryId[];
  onToggle: (id: ScanCategoryId) => void;
  disabled: boolean;
}

/** The four known categories; the frontend can only choose among them, never add paths. */
export function CategoryPicker({ selection, onToggle, disabled }: CategoryPickerProps) {
  const t = messages.scan;
  const legendId = useId();

  return (
    <fieldset aria-labelledby={legendId} disabled={disabled} className="min-w-0">
      <legend id={legendId} className="mb-2 text-sm font-medium text-frost">
        {t.categoriesLabel}
      </legend>
      <div className="grid gap-2 @2xl:grid-cols-2">
        {SCAN_CATEGORY_IDS.map((id) => {
          const category = t.categories[id];
          const checked = selection.includes(id);
          return (
            <label
              key={id}
              className="flex cursor-pointer items-start gap-3 rounded-md border border-ridge bg-fjord/60 px-3 py-2.5 transition-colors hover:border-mist/40 has-checked:border-ice/40 has-disabled:cursor-not-allowed has-disabled:opacity-70"
            >
              <input
                type="checkbox"
                checked={checked}
                onChange={() => onToggle(id)}
                className="mt-0.5 size-4 shrink-0 accent-ice"
              />
              <span className="min-w-0">
                <span className="block text-sm font-medium text-snow">{category.label}</span>
                <span className="block text-sm text-mist">{category.description}</span>
              </span>
            </label>
          );
        })}
      </div>
    </fieldset>
  );
}
