import type { SearchSource } from "./types";

const KEY = "dustbunny.recentSearches";
const LIMIT = 5;

export interface RecentSearch {
  query: string;
  source: SearchSource;
}

function normalize(value: unknown): RecentSearch | null {
  if (!value || typeof value !== "object") return null;
  const item = value as { query?: unknown; source?: unknown };
  if (typeof item.query !== "string") return null;
  const query = item.query.trim();
  if (query.length < 2) return null;
  const source =
    item.source === "scan" || item.source === "index" ? item.source : null;
  if (!source) return null;
  return { query, source };
}

function write(items: RecentSearch[]): void {
  try {
    localStorage.setItem(KEY, JSON.stringify(items));
  } catch {
    // Storage is unavailable; the list only lasts for this session.
  }
}

export function readRecentSearches(): RecentSearch[] {
  try {
    const raw = localStorage.getItem(KEY);
    if (!raw) return [];
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    const seen = new Set<string>();
    const next: RecentSearch[] = [];
    for (const value of parsed) {
      const item = normalize(value);
      if (!item) continue;
      const key = item.query.toLowerCase();
      if (seen.has(key)) continue;
      seen.add(key);
      next.push(item);
      if (next.length === LIMIT) break;
    }
    return next;
  } catch {
    return [];
  }
}

export function recordRecentSearch(
  query: string,
  source: SearchSource,
): RecentSearch[] {
  const trimmed = query.trim();
  if (trimmed.length < 2) return readRecentSearches();
  const next = [
    { query: trimmed, source },
    ...readRecentSearches().filter(
      (item) => item.query.toLowerCase() !== trimmed.toLowerCase(),
    ),
  ].slice(0, LIMIT);
  write(next);
  return next;
}

export function clearRecentSearches(): void {
  try {
    localStorage.removeItem(KEY);
  } catch {
    // Storage is unavailable; there is nothing to clear.
  }
}
