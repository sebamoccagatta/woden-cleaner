import { messages } from "../../shared/i18n";
import type { IpcError } from "../../shared/ipc";
import type { FlowAction } from "./usePlanFlow";

/** Error text: the action that failed plus what the backend code means, if known. */
export function flowErrorText(action: FlowAction, error: IpcError): string {
  const t = messages.cleanupPage.errors;
  const detail = t.codes[error.code];
  return detail ? `${t[action]} ${detail}` : t[action];
}
