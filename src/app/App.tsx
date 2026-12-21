import { useEffect, useRef, useState } from "react";
import { CleanupPage } from "../features/cleanup/CleanupPage";
import { CleanupProvider } from "../features/cleanup/CleanupProvider";
import { DashboardPage } from "../features/dashboard/DashboardPage";
import { HistoryPage } from "../features/history/HistoryPage";
import { ScanProvider } from "../features/scan";
import { StoragePage } from "../features/storage/StoragePage";
import { SystemOverviewProvider } from "../features/system-overview";
import { PAGE_TITLE_ID } from "../shared/components";
import { messages } from "../shared/i18n";
import { DEFAULT_SECTION, type SectionId } from "./sections";
import { Sidebar } from "./Sidebar";
import { SectionPlaceholder } from "./SectionPlaceholder";

const MAIN_ID = "main-content";

function SectionView({ id, onNavigate }: { id: SectionId; onNavigate: (id: SectionId) => void }) {
  if (id === "home") {
    return (
      <DashboardPage
        onReview={() => onNavigate("cleanup")}
        onOpenHistory={() => onNavigate("history")}
      />
    );
  }
  if (id === "cleanup") return <CleanupPage />;
  if (id === "storage") return <StoragePage />;
  if (id === "history") return <HistoryPage />;
  return <SectionPlaceholder id={id} />;
}

export function App() {
  const [activeSection, setActiveSection] = useState<SectionId>(DEFAULT_SECTION);
  const mainRef = useRef<HTMLElement>(null);
  const focusAfterNavigation = useRef(false);

  useEffect(() => {
    if (!focusAfterNavigation.current) return;
    focusAfterNavigation.current = false;
    if (mainRef.current) mainRef.current.scrollTop = 0;
    document.getElementById(PAGE_TITLE_ID)?.focus();
  }, [activeSection]);

  const selectSection = (id: SectionId) => {
    if (id === activeSection) return;
    focusAfterNavigation.current = true;
    setActiveSection(id);
  };

  // The providers sit above the keyed section wrapper so one read, one scan
  // session and one cleanup flow are shared across sections instead of being
  // reset on navigation (a running simulation is never hidden).
  return (
    <SystemOverviewProvider>
      <ScanProvider>
        <CleanupProvider>
          <div className="flex h-full min-w-0 bg-fjord text-snow">
            <a
              href={`#${MAIN_ID}`}
              className="sr-only focus:not-sr-only focus:fixed focus:top-3 focus:left-3 focus:z-50 focus:rounded-md focus:bg-ice focus:px-3 focus:py-2 focus:text-sm focus:font-medium focus:text-fjord"
            >
              {messages.app.skipToContent}
            </a>

            <Sidebar activeSection={activeSection} onSelect={selectSection} />

            <main
              id={MAIN_ID}
              ref={mainRef}
              tabIndex={-1}
              className="@container min-w-0 flex-1 overflow-x-hidden overflow-y-auto focus:outline-none"
            >
              <div
                key={activeSection}
                className="mx-auto w-full max-w-[1800px] animate-enter px-6 py-6 lg:px-10 lg:py-7 2xl:px-14"
              >
                <SectionView id={activeSection} onNavigate={selectSection} />
              </div>
            </main>
          </div>
        </CleanupProvider>
      </ScanProvider>
    </SystemOverviewProvider>
  );
}
