import { api, isTauri } from "./api";
import { e2eState, type ConfirmRequest } from "./e2e";

/**
 * Destructive confirmation through the OS dialog plugin. The dev harness can
 * suppress the native sheet and inspect the request without blocking.
 */
export async function confirmDestructive(request: ConfirmRequest): Promise<boolean> {
  const state = e2eState();
  if (state?.suppressNativeDialog) {
    state.lastConfirm = request;
    return false;
  }
  if (!isTauri()) return false;
  return api.confirmAction(request);
}
