import { invokeCommand } from "../../shared/ipc";
import type { SystemOverview } from "../../shared/ipc/system";

/** One read-only snapshot of the machine. Takes no arguments: nothing user-supplied reaches Rust. */
export function fetchSystemOverview(): Promise<SystemOverview> {
  return invokeCommand("get_system_overview");
}
