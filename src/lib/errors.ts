export function errorCode(error: unknown): string | null {
  if (error && typeof error === "object") {
    const code = (error as { code?: unknown }).code;
    if (typeof code === "string") return code;
  }
  return null;
}

export function isSupersededError(error: unknown): boolean {
  return errorCode(error) === "superseded";
}

/**
 * A readable message for anything caught from the backend. Tauri rejects with
 * the serialized `{ code, message }` error, so `String(error)` would print
 * "[object Object]" instead of what went wrong.
 */
export function errorMessage(error: unknown): string {
  if (typeof error === "string") return error;
  if (error instanceof Error) return error.message;
  if (error && typeof error === "object") {
    const message = (error as { message?: unknown }).message;
    if (typeof message === "string" && message.trim()) return message;
    try {
      const json = JSON.stringify(error);
      if (json && json !== "{}") return json;
    } catch {
      // fall back to the default stringification
    }
  }
  return String(error);
}
