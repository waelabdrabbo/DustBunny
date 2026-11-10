import { useAppStore } from "@/lib/store";

/**
 * The macOS overlay title bar needs a dedicated drag region. Keeping it as an
 * empty 38px strip means it never covers an interactive control, and Tauri's
 * injected script turns double-clicks into the native zoom action.
 */
export default function WindowDragStrip() {
  const platform = useAppStore((state) => state.platform);
  if (platform !== "macos") return null;
  return (
    <div
      className="window-drag-strip"
      data-tauri-drag-region="true"
      aria-hidden="true"
    />
  );
}
