/** Builds the `in:` filter that scopes a search to one folder. */
export function folderFilter(path: string): string {
  return `in:"${path.replaceAll("\\", "\\\\").replaceAll('"', '\\"')}"`;
}
