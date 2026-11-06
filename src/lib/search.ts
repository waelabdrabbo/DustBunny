/** Builds an `in:` filter that keeps a scoped folder path in one query token. */
export function folderSearchSeed(path: string): string {
  return `in:"${path.replaceAll("\\", "\\\\").replaceAll('"', '\\"')}"`;
}
