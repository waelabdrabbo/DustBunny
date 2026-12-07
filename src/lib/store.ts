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
  projectArtifactsRoots: string[] | null;
  reconnectOrigin: ScanOrigin | null;
  /** The folder the command line asked to scan, until the home page starts it. */
  startupPath: string | null;
  /** Leftovers the OS smart-delete found, shown in the Apps leftovers view. */
  appsLeftoversNotice: { app: string; count: number } | null;
  /** The newer version the last update check found, if any. */
  availableUpdate: string | null;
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
  setProjectArtifactsRoots: (roots: string[] | null) => void;
  openReconnect: (origin: ScanOrigin) => void;
  closeReconnect: () => void;
  setStartupPath: (path: string | null) => void;
  setAppsLeftoversNotice: (notice: { app: string; count: number }) => void;
  clearAppsLeftoversNotice: () => void;
  setAvailableUpdate: (version: string | null) => void;
  hydrateFromSettings: (settings: Settings) => void;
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

const AVAILABLE_UPDATE_KEY = "dustbunny.availableUpdate";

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
  projectArtifactsRoots: null,
  reconnectOrigin: null,
  startupPath: null,
  appsLeftoversNotice: null,
  availableUpdate: localStorage.getItem(AVAILABLE_UPDATE_KEY),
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
  setShortcutsOpen: (shortcutsOpen) =>
    set(
      shortcutsOpen
        ? {
            shortcutsOpen: true,
            settingsSection: null,
            helpOpen: false,
            searchOpen: false,
          }
        : { shortcutsOpen: false },
    ),
  openSettings: (settingsSection = "general") =>
    set({
      settingsSection,
      helpOpen: false,
      searchOpen: false,
      shortcutsOpen: false,
    }),
  closeSettings: () => set({ settingsSection: null }),
  openHelp: () =>
    set({
      helpOpen: true,
      settingsSection: null,
      searchOpen: false,
      shortcutsOpen: false,
    }),
  closeHelp: () => set({ helpOpen: false }),
  setSearchOpen: (searchOpen, entry) =>
    set({
      searchOpen,
      ...(entry ? { searchEntry: entry } : {}),
      ...(searchOpen
        ? { settingsSection: null, helpOpen: false, shortcutsOpen: false }
        : {}),
    }),
  setSearchSeed: (searchSeed, searchSourceHint = null) =>
    set({ searchSeed, searchSourceHint, searchFolder: null }),
  openSearchInFolder: (searchFolder) =>
    set({
      searchOpen: true,
      searchSeed: "",
      searchSourceHint: "scan",
      searchFolder,
      settingsSection: null,
      helpOpen: false,
      shortcutsOpen: false,
    }),
  setActiveScanId: (activeScanId) => set({ activeScanId }),
  setCleanupScanId: (cleanupScanId) => set({ cleanupScanId }),
  setProjectArtifactsRoots: (projectArtifactsRoots) =>
    set({ projectArtifactsRoots }),
  openReconnect: (reconnectOrigin) => set({ reconnectOrigin }),
  closeReconnect: () => set({ reconnectOrigin: null }),
  setStartupPath: (startupPath) => set({ startupPath }),
  setAppsLeftoversNotice: (appsLeftoversNotice) => set({ appsLeftoversNotice }),
  clearAppsLeftoversNotice: () => set({ appsLeftoversNotice: null }),
  setAvailableUpdate: (availableUpdate) => {
    if (availableUpdate) {
      localStorage.setItem(AVAILABLE_UPDATE_KEY, availableUpdate);
    } else {
      localStorage.removeItem(AVAILABLE_UPDATE_KEY);
    }
    set({ availableUpdate });
  },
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
