export function copyPath(path: string): Promise<void> {
  return navigator.clipboard.writeText(path);
}
