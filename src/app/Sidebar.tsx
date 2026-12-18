import { BrandMark, SidebarItem } from "../shared/components";
import { messages } from "../shared/i18n";
import { SECTIONS, type SectionDefinition, type SectionGroup, type SectionId } from "./sections";

export interface SidebarProps {
  activeSection: SectionId;
  onSelect: (id: SectionId) => void;
}

function byGroup(group: SectionGroup): readonly SectionDefinition[] {
  return SECTIONS.filter((section) => section.group === group);
}

export function Sidebar({ activeSection, onSelect }: SidebarProps) {
  const t = messages.app;

  const renderGroup = (group: SectionGroup) => (
    <ul className="flex flex-col gap-1">
      {byGroup(group).map((section) => (
        <li key={section.id}>
          <SidebarItem
            icon={section.icon}
            label={messages.sections[section.id].label}
            active={section.id === activeSection}
            onSelect={() => onSelect(section.id)}
          />
        </li>
      ))}
    </ul>
  );

  return (
    <aside className="flex w-[4.5rem] shrink-0 flex-col border-r border-ridge/70 bg-fjord lg:w-64">
      <div className="flex h-20 items-center justify-center border-b border-ridge/60 px-3 lg:justify-start lg:px-5">
        <BrandMark name={t.name} product={t.product} collapsible />
      </div>

      <nav aria-label={t.navigationLabel} className="flex min-h-0 flex-1 flex-col px-3 py-5">
        <div className="flex min-h-0 flex-1 flex-col gap-5 overflow-y-auto">
          {renderGroup("tools")}
          <div className="border-t border-ridge/60 pt-5">{renderGroup("records")}</div>
        </div>
        <div className="border-t border-ridge/60 pt-5">{renderGroup("app")}</div>
      </nav>

      <footer className="flex justify-center border-t border-ridge/60 px-3 py-4 lg:justify-start lg:px-5">
        <p className="font-mono text-xs text-mist" aria-label={t.versionLabel(__APP_VERSION__)}>
          {t.version(__APP_VERSION__)}
        </p>
      </footer>
    </aside>
  );
}
