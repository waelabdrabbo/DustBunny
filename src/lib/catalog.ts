import type { CatalogEntry, ScanCatalog } from "./types";

/** The largest recorded folders, biggest first, with empty entries left out. */
export function topFolders(
  catalog: ScanCatalog | null | undefined,
  count: number,
): CatalogEntry[] {
  if (!catalog || count <= 0) return [];
  return catalog.dirs
    .filter((entry) => entry.allocated > 0)
    .sort((a, b) => b.allocated - a.allocated || a.path.localeCompare(b.path))
    .slice(0, count);
}
