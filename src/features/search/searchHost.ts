import { createContext, useCallback, useContext } from "react";
import { useNavigate } from "react-router-dom";
import { useStartScan } from "@/features/scan/useStartScan";
import { useAppStore, type SettingsSection } from "@/lib/store";
import type { ChartKind, ChartLens, Theme } from "@/lib/types";

/** Work a search result or quick action asks of the main window. */
export type SearchHandoff =
  | { kind: "navigate"; to: string }
  | { kind: "choose-folder" }
  | { kind: "chart"; chart: ChartKind }
  | { kind: "lens"; lens: ChartLens }
  | { kind: "theme"; theme: Theme }
  | { kind: "settings"; section?: SettingsSection };

const HANDOFF_KINDS = new Set<SearchHandoff["kind"]>([
  "navigate",
  "choose-folder",
  "chart",
  "lens",
  "theme",
  "settings",
]);

export function isSearchHandoff(value: unknown): value is SearchHandoff {
  if (!value || typeof value !== "object") return false;
  const kind = (value as { kind?: unknown }).kind;
  if (!HANDOFF_KINDS.has(kind as SearchHandoff["kind"])) return false;
  if (kind === "navigate") {
    const to = (value as { to?: unknown }).to;
    return typeof to === "string" && to.startsWith("/");
  }
  return true;
}

export interface SearchHost {
  /** The search runs in the floating panel rather than over the app. */
  panel: boolean;
  /** Carries out the action in the main window. */
  handoff: (handoff: SearchHandoff) => void;
}

export const SearchHostContext = createContext<SearchHost | null>(null);

/** Applies a handoff inside the main window. */
export function useApplySearchHandoff(): (handoff: SearchHandoff) => void {
  const navigate = useNavigate();
  const { choose } = useStartScan();
  return useCallback(
    (handoff: SearchHandoff) => {
      const store = useAppStore.getState();
      store.setSearchOpen(false);
      switch (handoff.kind) {
        case "navigate":
          navigate(handoff.to);
          return;
        case "choose-folder":
          void choose();
          return;
        case "chart":
          store.setChart(handoff.chart);
          return;
        case "lens":
          store.setChartLens(handoff.lens);
          return;
        case "theme":
          store.setTheme(handoff.theme);
          return;
        case "settings":
          store.openSettings(handoff.section);
          return;
      }
    },
    [choose, navigate],
  );
}

/** The host the overlay runs in: the panel's, or the main window by default. */
export function useSearchHost(): SearchHost {
  const host = useContext(SearchHostContext);
  const apply = useApplySearchHandoff();
  return host ?? { panel: false, handoff: apply };
}
