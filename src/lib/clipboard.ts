export async function copyPath(path: string): Promise<boolean> {
  return copyPaths([path]);
}

export async function copyPaths(paths: string[]): Promise<boolean> {
  if (paths.length === 0) return false;
  try {
    await navigator.clipboard.writeText(paths.join("\n"));
    return true;
  } catch (error) {
    console.warn("clipboard write failed", error);
    return false;
  }
}
