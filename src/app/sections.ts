import {
  AppWindow,
  BrushCleaning,
  CodeXml,
  HardDrive,
  History,
  House,
  Settings,
  type LucideIcon,
} from "lucide-react";

export type SectionId =
  "home" | "cleanup" | "applications" | "storage" | "developer" | "history" | "settings";

/** Visual group in the sidebar: tools, records, and app preferences (pinned to the bottom). */
export type SectionGroup = "tools" | "records" | "app";

export interface SectionDefinition {
  id: SectionId;
  icon: LucideIcon;
  group: SectionGroup;
}

/** Navigation order. Labels and copy live in `shared/i18n`. */
export const SECTIONS: readonly SectionDefinition[] = [
  { id: "home", icon: House, group: "tools" },
  { id: "cleanup", icon: BrushCleaning, group: "tools" },
  { id: "applications", icon: AppWindow, group: "tools" },
  { id: "storage", icon: HardDrive, group: "tools" },
  { id: "developer", icon: CodeXml, group: "tools" },
  { id: "history", icon: History, group: "records" },
  { id: "settings", icon: Settings, group: "app" },
];

export const DEFAULT_SECTION: SectionId = "home";

export function getSection(id: SectionId): SectionDefinition {
  const section = SECTIONS.find((candidate) => candidate.id === id);
  if (!section) throw new Error(`Unknown section: ${id}`);
  return section;
}
