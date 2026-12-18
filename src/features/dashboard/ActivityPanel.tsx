import { Activity } from "lucide-react";
import { Card, EmptyState } from "../../shared/components";
import { messages } from "../../shared/i18n";

export function ActivityPanel() {
  const t = messages.dashboard.activity;

  return (
    <Card title={t.title}>
      <EmptyState
        kind="notImplemented"
        icon={Activity}
        title={t.emptyTitle}
        description={t.emptyDescription}
      />
    </Card>
  );
}
