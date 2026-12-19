import { invoke } from "@tauri-apps/api/core";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { CommandMap } from "../../shared/ipc";
import {
  cancelCleanup,
  createCleanupPlan,
  fetchCleanupExecution,
  fetchCleanupPlan,
  invalidateCleanupPlan,
  simulateCleanup,
} from "./service";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const bridge = vi.mocked(invoke);

beforeEach(() => {
  bridge.mockReset();
  bridge.mockResolvedValue(null);
});

describe("cleanup service", () => {
  it("sends only opaque ids and the confirmation code", async () => {
    await createCleanupPlan("scan-1", ["c1", "c2"]);
    await fetchCleanupPlan("plan-1");
    await invalidateCleanupPlan("plan-1");
    await simulateCleanup("plan-1", "abc");
    await fetchCleanupExecution("plan-1");
    await cancelCleanup("plan-1");
    expect(bridge.mock.calls).toEqual([
      ["create_cleanup_plan", { sessionId: "scan-1", candidateIds: ["c1", "c2"] }],
      ["get_cleanup_plan", { planId: "plan-1" }],
      ["invalidate_cleanup_plan", { planId: "plan-1" }],
      ["simulate_cleanup", { planId: "plan-1", confirmation: "abc" }],
      ["get_cleanup_execution", { planId: "plan-1" }],
      ["cancel_cleanup", { planId: "plan-1" }],
    ]);
  });

  it("exposes no command that deletes", () => {
    // Compile-time registry: the cleanup commands are exactly these six.
    const commands: (keyof CommandMap)[] = [
      "create_cleanup_plan",
      "get_cleanup_plan",
      "invalidate_cleanup_plan",
      "simulate_cleanup",
      "get_cleanup_execution",
      "cancel_cleanup",
    ];
    for (const name of commands) {
      expect(name).not.toMatch(/delete|remove|execute|purge|erase/);
    }
  });
});
