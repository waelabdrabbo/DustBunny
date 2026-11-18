export async function copyText(text: string): Promise<boolean> {
  if (!text) return false;
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch (error) {
    console.warn("clipboard write failed", error);
    return false;
  }
}

export async function copyPath(path: string): Promise<boolean> {
  return copyPaths([path]);
}

export async function copyPaths(paths: string[]): Promise<boolean> {
  if (paths.length === 0) return false;
  return copyText(paths.join("\n"));
}
