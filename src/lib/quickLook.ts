import { api } from "./api";
import { detectOs } from "./platform";

/**
 * Quick Look is a macOS panel. Elsewhere the command answers `unsupported`, so
 * the affordance is hidden instead of offered and then failing.
 */
export function canQuickLook(): boolean {
  return detectOs() === "macos";
}

export function previewPaths(paths: string[], index: number): Promise<void> {
  return api.quickLook(paths, index);
}
