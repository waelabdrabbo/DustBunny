import { create } from "zustand";
import { setLanguage } from "@/i18n";
import { detectOs, type Os } from "./platform";
import type {
  ChartKind,
  ChartLens,
  ChartMetric,
  DeleteMode,
  ScanOrigin,
  SearchSource,
  Settings,
  Theme,
} from "./types";

export type ToastTone = "neutral" | "success" | "danger";
export interface ToastAction {
  label: string;
  onClick: () => void;
}
export interface Toast {
  id: number;
  title: string;
  message?: string;
  tone: ToastTone;
  action?: ToastAction;
}

export type SettingsSection =
  "general" | "scanning" | "cleanup" | "index" | "about";

export function settingsSectionFromHash(hash: string): SettingsSection {
  const id = hash.replace(/^#/, "").toLowerCase();
  if (id === "scanning" || id === "access") return "scanning";
  if (id === "cleanup" || id === "storage" || id === "danger") return "cleanup";
  if (id === "index") return "index";
  if (id === "about" || id === "updates") return "about";
  return "general";
}

interface AppUiState {
  theme: Theme;
  locale: string;
  platform: Os;
  railCollapsed: boolean;
  chart: ChartKind;
  chartLens: ChartLens;
  chartDepth: number;
  chartMaxChildren: number;
  chartMetric: ChartMetric;
  deleteMode: DeleteMode;
  liveUpdates: boolean;
  shortcutsOpen: boolean;
  settingsSection: SettingsSection | null;
  helpOpen: boolean;
  searchOpen: boolean;
  searchEntry: "pointer" | "keyboard";
  searchSeed: string;
  searchSourceHint: SearchSource | null;
  searchFolder: string | null;
  activeScanId: string | null;
  cleanupScanId: string | null;
  reconnectOrigin: ScanOrigin | null;
  toasts: Toast[];
  setTheme: (theme: Theme) => void;
  setLocale: (locale: string) => void;
  setPlatform: (platform: Os) => void;
  setRailCollapsed: (collapsed: boolean) => void;
  setChart: (chart: ChartKind) => void;
  setChartLens: (lens: ChartLens) => void;
  setChartDepth: (depth: number) => void;
  setChartMaxChildren: (count: number) => void;
  setChartMetric: (metric: ChartMetric) => void;
  setLiveUpdates: (enabled: boolean) => void;
  setShortcutsOpen: (open: boolean) => void;
  openSettings: (section?: SettingsSection) => void;
  closeSettings: () => void;
  openHelp: () => void;
  closeHelp: () => void;
  setSearchOpen: (open: boolean, entry?: "pointer" | "keyboard") => void;
  setSearchSeed: (seed: string, sourceHint?: SearchSource | null) => void;
  openSearchInFolder: (folder: string) => void;
  setActiveScanId: (scanId: string | null) => void;
  setCleanupScanId: (scanId: string | null) => void;
  openReconnect: (origin: ScanOrigin) => void;
  closeReconnect: () => void;
  hydrateFromSettings: (settings: Settings) => void;
  toast: (toast: Omit<Toast, "id">) => void;
  dismissToast: (id: number) => void;
  /** Holds a toast open while the pointer or focus is on it. */
  pauseToast: (id: number) => void;
  /** Re-arms the auto-dismiss after a pause. */
  resumeToast: (id: number) => void;
}

const storedTheme =
  (localStorage.getItem("dustbunny.theme") as Theme | null) ?? "system";
const storedLocale = localStorage.getItem("dustbunny.locale") ?? "";
const storedRailCollapsed =
  localStorage.getItem("dustbunny.railCollapsed") === "true";
const storedChart =
  (localStorage.getItem("dustbunny.chart") as ChartKind | null) ?? "sunburst";
const storedLens =
  (localStorage.getItem("dustbunny.chartLens") as ChartLens | null) ??
  "structure";

export function resolveTheme(theme: Theme): "dark" | "light" {
  if (theme === "dark") return "dark";
  if (theme === "light") return "light";
  return window.matchMedia?.("(prefers-color-scheme: light)").matches
    ? "light"
    : "dark";
}

export function applyTheme(theme: Theme): void {
  const resolved = resolveTheme(theme);
  document.documentElement.dataset.theme = resolved;
  document.documentElement.style.colorScheme = resolved;
  localStorage.setItem("dustbunny.theme", theme);
}

let toastId = 0;
const toastTimers = new Map<number, number>();

export const useAppStore = create<AppUiState>((set, get) => ({
  theme: storedTheme,
  locale: storedLocale || "en",
  platform: detectOs(),
  railCollapsed: storedRailCollapsed,
  chart: storedChart,
  chartLens: storedLens,
  chartDepth: 4,
  chartMaxChildren: 12,
  chartMetric: "allocated",
  deleteMode: "trash",
  liveUpdates: true,
  shortcutsOpen: false,
  settingsSection: null,
  helpOpen: false,
  searchOpen: false,
  searchEntry: "pointer",
  searchSeed: "",
  searchSourceHint: null,
  searchFolder: null,
  activeScanId: null,
  cleanupScanId: null,
  reconnectOrigin: null,
  toasts: [],
  setTheme: (theme) => {
    applyTheme(theme);
    set({ theme });
  },
  setLocale: (locale) => {
    localStorage.setItem("dustbunny.locale", locale);
    void setLanguage(locale);
    set({ locale });
  },
  setPlatform: (platform) => {
    document.documentElement.dataset.platform = platform;
    set({ platform });
  },
  setRailCollapsed: (railCollapsed) => {
    localStorage.setItem("dustbunny.railCollapsed", String(railCollapsed));
    set({ railCollapsed });
  },
  setChart: (chart) => {
    localStorage.setItem("dustbunny.chart", chart);
    set({ chart });
  },
  setChartLens: (chartLens) => {
    localStorage.setItem("dustbunny.chartLens", chartLens);
    set({ chartLens });
  },
  setChartDepth: (chartDepth) => set({ chartDepth }),
  setChartMaxChildren: (chartMaxChildren) => set({ chartMaxChildren }),
  setChartMetric: (chartMetric) => set({ chartMetric }),
  setLiveUpdates: (liveUpdates) => set({ liveUpdates }),
  setShortcutsOpen: (shortcutsOpen) => set({ shortcutsOpen }),
  openSettings: (settingsSection = "general") =>
    set({ settingsSection, helpOpen: false }),
  closeSettings: () => set({ settingsSection: null }),
  openHelp: () => set({ helpOpen: true, settingsSection: null }),
  closeHelp: () => set({ helpOpen: false }),
  setSearchOpen: (searchOpen, entry) =>
    set(entry ? { searchOpen, searchEntry: entry } : { searchOpen }),
  setSearchSeed: (searchSeed, searchSourceHint = null) =>
    set({ searchSeed, searchSourceHint, searchFolder: null }),
  openSearchInFolder: (searchFolder) =>
    set({
      searchOpen: true,
      searchSeed: "",
      searchSourceHint: "scan",
      searchFolder,
    }),
  setActiveScanId: (activeScanId) => set({ activeScanId }),
  setCleanupScanId: (cleanupScanId) => set({ cleanupScanId }),
  openReconnect: (reconnectOrigin) => set({ reconnectOrigin }),
  closeReconnect: () => set({ reconnectOrigin: null }),
  hydrateFromSettings: (settings) => {
    const current = get();
    const locale = settings.locale ?? current.locale;
    if (settings.theme !== current.theme) {
      applyTheme(settings.theme);
    }
    if (locale !== current.locale) {
      void setLanguage(locale);
    }
    if (settings.chart !== current.chart) {
      localStorage.setItem("dustbunny.chart", settings.chart);
    }
    if (
      settings.theme === current.theme &&
      locale === current.locale &&
      settings.chart === current.chart &&
      settings.chart_depth === current.chartDepth &&
      settings.chart_max_children === current.chartMaxChildren &&
      settings.chart_metric === current.chartMetric &&
      settings.delete_mode === current.deleteMode &&
      settings.live_updates === current.liveUpdates
    ) {
      return;
    }
    set({
      theme: settings.theme,
      locale,
      chart: settings.chart,
      chartDepth: settings.chart_depth,
      chartMaxChildren: settings.chart_max_children,
      chartMetric: settings.chart_metric,
      deleteMode: settings.delete_mode,
      liveUpdates: settings.live_updates,
    });
  },
  toast: (toast) => {
    const id = ++toastId;
    const toasts = [...get().toasts, { ...toast, id }].slice(-4);
    const kept = new Set(toasts.map((item) => item.id));
    for (const [entryId, timer] of toastTimers) {
      if (kept.has(entryId)) continue;
      window.clearTimeout(timer);
      toastTimers.delete(entryId);
    }
    set({ toasts });
    toastTimers.set(
      id,
      window.setTimeout(() => {
        toastTimers.delete(id);
        set((state) => ({
          toasts: state.toasts.filter((item) => item.id !== id),
        }));
      }, 5000),
    );
  },
  dismissToast: (id) => {
    const timer = toastTimers.get(id);
    if (timer !== undefined) {
      window.clearTimeout(timer);
      toastTimers.delete(id);
    }
    set((state) => ({
      toasts: state.toasts.filter((toast) => toast.id !== id),
    }));
  },
  pauseToast: (id) => {
    const timer = toastTimers.get(id);
    if (timer === undefined) return;
    window.clearTimeout(timer);
    toastTimers.delete(id);
  },
  resumeToast: (id) => {
    if (toastTimers.has(id)) return;
    if (!get().toasts.some((toast) => toast.id === id)) return;
    toastTimers.set(
      id,
      window.setTimeout(() => {
        toastTimers.delete(id);
        set((state) => ({
          toasts: state.toasts.filter((toast) => toast.id !== id),
        }));
      }, 5000),
    );
  },
}));

applyTheme(storedTheme);
if (typeof window !== "undefined") {
  window
    .matchMedia?.("(prefers-color-scheme: light)")
    .addEventListener?.("change", () => {
      if (useAppStore.getState().theme === "system") {
        applyTheme("system");
      }
    });
}
