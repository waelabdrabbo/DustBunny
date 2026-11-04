const MAX_IDS = 24;

function read(key: string): string[] {
  try {
    const raw = localStorage.getItem(key);
    if (!raw) return [];
    const parsed: unknown = JSON.parse(raw);
    return Array.isArray(parsed)
      ? parsed.filter((item): item is string => typeof item === "string")
      : [];
  } catch {
    return [];
  }
}

/** Whether a one-time note was already shown on this machine. */
export function hasSeen(key: string, id: string): boolean {
  return read(key).includes(id);
}

/** Remember a one-time note, keeping the record small. */
export function markSeen(key: string, id: string): void {
  try {
    const next = [id, ...read(key).filter((item) => item !== id)].slice(
      0,
      MAX_IDS,
    );
    localStorage.setItem(key, JSON.stringify(next));
  } catch {
    // Storage is unavailable; the note simply shows again next launch.
  }
}
