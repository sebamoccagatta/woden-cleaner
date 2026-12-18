import { invoke, type InvokeArgs } from "@tauri-apps/api/core";
import type { CommandArgs, CommandName, CommandResult } from "./commands";

/** Stable error shape serialized by the Rust command layer. */
export interface IpcError {
  code: string;
  message: string;
}

export const UNKNOWN_IPC_ERROR_CODE = "unknown";

export class IpcCommandError extends Error implements IpcError {
  readonly command: string;
  readonly code: string;

  constructor(command: string, error: IpcError) {
    super(error.message);
    this.name = "IpcCommandError";
    this.command = command;
    this.code = error.code;
  }
}

function isIpcError(value: unknown): value is IpcError {
  return (
    typeof value === "object" &&
    value !== null &&
    typeof (value as Record<string, unknown>).code === "string" &&
    typeof (value as Record<string, unknown>).message === "string"
  );
}

/** Normalizes whatever the Tauri bridge rejects with into an `IpcError`. */
export function toIpcError(error: unknown): IpcError {
  if (isIpcError(error)) {
    return { code: error.code, message: error.message };
  }
  if (typeof error === "string") {
    return { code: UNKNOWN_IPC_ERROR_CODE, message: error };
  }
  if (error instanceof Error) {
    return { code: UNKNOWN_IPC_ERROR_CODE, message: error.message };
  }
  return { code: UNKNOWN_IPC_ERROR_CODE, message: "Unknown IPC error" };
}

type InvokeParams<K extends CommandName> =
  CommandArgs<K> extends undefined ? [] : [args: CommandArgs<K>];

/**
 * The only place in the frontend allowed to call Tauri's `invoke`.
 * Features consume typed wrappers built on top of this function.
 */
export async function invokeCommand<K extends CommandName>(
  command: K,
  ...params: InvokeParams<K>
): Promise<CommandResult<K>> {
  const [args] = params;
  try {
    return await invoke<CommandResult<K>>(command, args as InvokeArgs | undefined);
  } catch (error) {
    throw new IpcCommandError(command, toIpcError(error));
  }
}
