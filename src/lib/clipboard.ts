export async function copyPath(path: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(path);
    return true;
  } catch (error) {
    console.warn("clipboard write failed", error);
    return false;
  }
}
