import { drawsTitleRow } from "@/lib/platform";
import { useAppStore } from "@/lib/store";

/**
 * The overlay title bar (macOS) and the undecorated window (Windows, Linux) need a
 * dedicated drag region. Keeping it empty means it never covers an
 * interactive control, and Tauri's injected script turns double-clicks into
 * the native zoom or maximize action.
 */
export default function WindowDragStrip() {
  const platform = useAppStore((state) => state.platform);
  if (!drawsTitleRow(platform)) return null;
  return (
    <div
      className="window-drag-strip"
      data-tauri-drag-region="true"
      aria-hidden="true"
    />
  );
}
