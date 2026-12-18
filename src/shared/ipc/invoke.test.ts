import { describe, expect, it } from "vitest";
import { IpcCommandError, toIpcError, UNKNOWN_IPC_ERROR_CODE } from "./invoke";

describe("toIpcError", () => {
  it("keeps a well-formed backend error as-is", () => {
    expect(toIpcError({ code: "invalid_plan", message: "Plan expirado" })).toEqual({
      code: "invalid_plan",
      message: "Plan expirado",
    });
  });

  it("maps strings and Error instances to the unknown code", () => {
    expect(toIpcError("boom")).toEqual({ code: UNKNOWN_IPC_ERROR_CODE, message: "boom" });
    expect(toIpcError(new Error("fallo"))).toEqual({
      code: UNKNOWN_IPC_ERROR_CODE,
      message: "fallo",
    });
  });

  it("never leaks the raw shape of unknown values", () => {
    expect(toIpcError({ secret: "x" })).toEqual({
      code: UNKNOWN_IPC_ERROR_CODE,
      message: "Unknown IPC error",
    });
  });

  it("builds an IpcCommandError that carries the command and code", () => {
    const error = new IpcCommandError("scan_category", { code: "denied", message: "No" });
    expect(error.command).toBe("scan_category");
    expect(error.code).toBe("denied");
    expect(error.message).toBe("No");
  });
});
