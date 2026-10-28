import { useEffect, useState } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { isTauri } from "./api";
import { e2eState } from "./e2e";
import { useAppStore } from "./store";

/**
 * Folder drops open the scan wizard. The overlay is pointer-events:none so the
 * native Tauri drop never gets swallowed by the webview.
 */
export function useDragDrop(): boolean {
  const [dragging, setDragging] = useState(false);

  useEffect(() => {
    const openWizard = useAppStore.getState().openWizard;
    const drop = (paths: string[]) => {
      setDragging(false);
      if (paths.length > 0) openWizard(paths);
    };
    const state = e2eState();
    if (state) {
      state.simulateDrop = drop;
      state.simulateDrag = setDragging;
    }

    if (!isTauri()) {
      return () => {
        if (state) {
          delete state.simulateDrop;
          delete state.simulateDrag;
        }
      };
    }

    let unlisten: (() => void) | undefined;
    let disposed = false;
    void getCurrentWebview()
      .onDragDropEvent((event) => {
        if (event.payload.type === "enter" || event.payload.type === "over") {
          setDragging(true);
        } else if (event.payload.type === "leave") {
          setDragging(false);
        } else if (event.payload.type === "drop") {
          drop(event.payload.paths);
        }
      })
      .then((fn) => {
        if (disposed) fn();
        else unlisten = fn;
      })
      .catch(() => {});

    return () => {
      disposed = true;
      unlisten?.();
      if (state) {
        delete state.simulateDrop;
        delete state.simulateDrag;
      }
    };
  }, []);

  return dragging;
}
