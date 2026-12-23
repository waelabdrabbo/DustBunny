import { useEffect, useMemo, useRef, useState } from "react";
import {
  useQuery,
  useQueryClient,
  type QueryClient,
} from "@tanstack/react-query";
import { DirectionProvider } from "@radix-ui/react-direction";
import { useTranslation } from "react-i18next";
import {
  Routes,
  Route,
  Navigate,
  useLocation,
  useNavigate,
} from "react-router-dom";
import {
  api,
  isTauri,
  onAppsUpdated,
  onAutomationRuleRan,
  onDomainCleanersUpdated,
  onIndexStatus,
  onOpenGlobalSearch,
  onOpenPath,
  onOpenScan,
  onQuitBlocked,
  onRuntimesUpdated,
  onScanFinished,
  onScanLiveChanged,
  onScanProgress,
  onScanSaving,
  onScheduledScanFinished,
  onSearchHandoff,
  onSmartDeleteApp,
  onTrayAction,
  onVolumesChanged,
} from "@/lib/api";
import { trayActionTarget } from "@/lib/tray";
import { errorMessage } from "@/lib/errors";
import { dirForLocale } from "@/lib/format";
import {
  discardInvalidations,
  flushInvalidations,
  invalidateSoonMany,
} from "@/lib/queryInvalidation";
import { FULL_REFRESH_MS, scanProgressKeys } from "@/lib/layoutQuery";
import { installCommands, resolveShortcut, runCommand } from "@/lib/commands";
import { debloatOverviewQuery } from "@/lib/debloat";
import { isModalOpen, normalizeOs } from "@/lib/platform";
import {
  installApplicationMenu,
  type NativeMenuController,
} from "@/lib/native-menu";
import {
  appReady,
  clearBackgroundSignal,
  isInBackground,
  setWindowTheme,
  signalBackgroundCompletion,
} from "@/lib/window";
import { applyTheme, settingsSectionFromHash, useAppStore } from "@/lib/store";
import { listenForUpdateProgress, useUpdateStore } from "@/lib/updates";
import { useScanActions } from "@/lib/scan-actions";
import { isRemoteSummary } from "@/lib/remote";
import { scanFailureKey } from "@/lib/scanFailure";
import { useRescan } from "@/features/history/useRescan";
import { confirmDestructive } from "@/lib/confirm";
import { TooltipProvider } from "@/components/Tooltip";
import { AppFeedbackProvider, useFeedbackState } from "@/lib/feedback";
import { IconContext, type IconProps } from "@phosphor-icons/react";
import AppShell from "./AppShell";
import HomePage from "@/features/home/HomePage";
import { useStartScan } from "@/features/scan/useStartScan";
import {
  isSearchHandoff,
  useApplySearchHandoff,
} from "@/features/search/searchHost";
import {
  appsChunk,
  cleanupChunk,
  debloatChunk,
  preloadAllRoutes,
  runtimesChunk,
  scanChunk,
  statusChunk,
} from "@/lib/routeChunks";

const { Page: ScanPage } = scanChunk;
const { Page: StatusPage } = statusChunk;
const { Page: CleanupPage } = cleanupChunk;
const { Page: AppsPage } = appsChunk;
const { Page: RuntimesPage } = runtimesChunk;
const { Page: DebloatPage } = debloatChunk;
import type { IndexStatus, ScanSummary, StartupLaunch } from "@/lib/types";

const ICON_DEFAULTS: IconProps = { size: 24, weight: "bold" };

function dropRunningScan(queryClient: QueryClient, scanId: string) {
  queryClient.setQueryData<ScanSummary[]>(["runningScans"], (list) =>
    list?.filter((scan) => scan.id !== scanId),
  );
}

const LAST_ROUTE_KEY = "dustbunny.lastRoute";
const STATIC_ROUTES = new Set([
  "/",
  "/status",
  "/cleanup",
  "/apps",
  "/runtimes",
  "/debloat",
]);

export default function App() {
  const locale = useAppStore((state) => state.locale);
  const theme = useAppStore((state) => state.theme);
  const hydrate = useAppStore((state) => state.hydrateFromSettings);
  const appFeedback = useFeedbackState();
  const { notify: notifyApp, dismiss: dismissApp } = appFeedback;
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  const location = useLocation();
  const { t } = useTranslation();
  const { choose, scan } = useStartScan({ onError: appFeedback.notify });

  const restoredRoute = useRef(false);
  const readySentRef = useRef(false);
  const tRef = useRef(t);
  const scanRef = useRef(scan);
  const homeDirRef = useRef<string | null>(null);
  const [menuController, setMenuController] =
    useState<NativeMenuController | null>(null);
  const platform = useAppStore((state) => state.platform);
  const menuRows = useScanActions((state) => state.rows);
  const menuReadOnly = useScanActions((state) => state.readOnly);
  const menuChart = useScanActions((state) => state.chart);
  const menuLive = useScanActions((state) => state.live);
  const rescan = useRescan({ onError: appFeedback.notify });
  const applySearchHandoff = useApplySearchHandoff();
  const applySearchHandoffRef = useRef(applySearchHandoff);

  useEffect(() => {
    applySearchHandoffRef.current = applySearchHandoff;
  }, [applySearchHandoff]);

  useEffect(() => {
    const unlisten = onSearchHandoff((payload) => {
      if (isSearchHandoff(payload)) applySearchHandoffRef.current(payload);
    });
    return () => {
      void unlisten.then((stop) => stop());
    };
  }, []);

  const settingsQuery = useQuery({
    queryKey: ["settings"],
    queryFn: api.settingsGet,
    enabled: isTauri(),
    staleTime: 5 * 60_000,
  });
  const historyQuery = useQuery({
    queryKey: ["history"],
    queryFn: api.historyList,
    enabled: isTauri(),
    staleTime: 5 * 60_000,
  });
  const recent = useMemo(
    () =>
      (historyQuery.data ?? [])
        .filter((entry) => !isRemoteSummary(entry))
        .slice(0, 5)
        .map((entry) => ({
          id: entry.id,
          label: entry.roots.map((root) => root.display_path).join(", "),
        })),
    [historyQuery.data],
  );
  const recentKey = useMemo(
    () => recent.map((entry) => `${entry.id}\u0000${entry.label}`).join("\n"),
    [recent],
  );
  const recentRef = useRef(recent);
  useEffect(() => {
    tRef.current = t;
  }, [t]);
  useEffect(() => {
    scanRef.current = scan;
  }, [scan]);
  useEffect(() => {
    recentRef.current = recent;
  }, [recent]);
  const appInfo = useQuery({
    queryKey: ["appInfo"],
    queryFn: api.appInfo,
    enabled: isTauri(),
    staleTime: 5 * 60_000,
  });

  useEffect(() => {
    homeDirRef.current = appInfo.data?.home_dir ?? null;
  }, [appInfo.data?.home_dir]);

  useEffect(() => {
    if (settingsQuery.data) hydrate(settingsQuery.data);
  }, [settingsQuery.data, hydrate]);

  useEffect(() => {
    document.documentElement.dir = dirForLocale(locale);
    document.documentElement.lang = locale;
  }, [locale]);

  useEffect(() => {
    if (!appInfo.data) return;
    const os = normalizeOs(appInfo.data.platform);
    useAppStore.getState().setPlatform(os);
    document.documentElement.dataset.material =
      appInfo.data.window_material || "none";
    if (isTauri() && os === "macos") {
      void queryClient.prefetchQuery({
        queryKey: ["accessStatus"],
        queryFn: api.accessStatus,
      });
    }
  }, [appInfo.data, queryClient]);

  useEffect(() => {
    const load = () => void preloadAllRoutes();
    if (typeof window.requestIdleCallback === "function") {
      const handle = window.requestIdleCallback(load, { timeout: 1_000 });
      return () => window.cancelIdleCallback(handle);
    }
    const timer = window.setTimeout(load, 300);
    return () => window.clearTimeout(timer);
  }, []);

  useEffect(() => {
    if (!isTauri()) return;
    const warm = () => {
      void queryClient.prefetchQuery({
        ...debloatOverviewQuery,
        queryFn: () => api.debloatOverview(),
      });
      void queryClient.prefetchQuery({
        queryKey: ["apps"],
        queryFn: () => api.appsList(false),
        staleTime: 60_000,
      });
      void queryClient.prefetchQuery({
        queryKey: ["runtimes"],
        queryFn: () => api.runtimesProbe(false),
        staleTime: 60_000,
      });
    };
    if (typeof window.requestIdleCallback === "function") {
      const handle = window.requestIdleCallback(warm, { timeout: 2_500 });
      return () => window.cancelIdleCallback(handle);
    }
    const timer = window.setTimeout(warm, 1_500);
    return () => window.clearTimeout(timer);
  }, [queryClient]);

  useEffect(() => {
    let cancelled = false;
    void setWindowTheme(theme)
      .then(() => {
        if (cancelled || theme !== "system") return;
        // The webview can keep the previous media query until the native
        // appearance lands; re-resolve once it has.
        window.setTimeout(() => {
          if (!cancelled) applyTheme("system");
        }, 60);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [theme]);

  useEffect(() => {
    installCommands({
      search: () => useAppStore.getState().setSearchOpen(true),
      "new-scan": () => void choose(),
      "open-folder": () => void choose(t("menu.openFolder")),
      settings: () => useAppStore.getState().openSettings(),
      help: () => useAppStore.getState().openHelp(),
      shortcuts: () => useAppStore.getState().setShortcutsOpen(true),
      scan: () => navigate("/"),
      status: () => navigate("/status"),
      cleanup: () => navigate("/cleanup"),
      apps: () => navigate("/apps"),
      runtimes: () => navigate("/runtimes"),
      debloat: () => navigate("/debloat"),
    });
  }, [choose, navigate, t]);

  useEffect(() => {
    if (readySentRef.current || !appInfo.data || !settingsQuery.isFetched) {
      return;
    }
    readySentRef.current = true;
    const timer = window.setTimeout(() => {
      void appReady();
    }, 30);
    return () => window.clearTimeout(timer);
  }, [appInfo.data, settingsQuery.isFetched]);

  const appPlatform = appInfo.data?.platform;

  useEffect(() => {
    if (!appPlatform || !settingsQuery.isFetched) return;
    let cancelled = false;
    const { chart, live } = useScanActions.getState();
    void installApplicationMenu({
      platform: normalizeOs(appPlatform),
      t,
      run: runCommand,
      recent: recentRef.current,
      scanView: { chart, live },
      openRecent: (scanId) => {
        const entries = queryClient.getQueryData<
          Awaited<ReturnType<typeof api.historyList>>
        >(["history"]);
        const entry = entries?.find((item) => item.id === scanId);
        if (entry?.available) navigate(`/scan/${scanId}`);
        else if (entry)
          rescan({
            roots: entry.roots.map((root) => root.display_path),
            options: entry.options,
          });
      },
    })
      .then((controller) => {
        if (cancelled) {
          void controller?.close();
          return;
        }
        setMenuController(controller);
      })
      .catch((error) => console.warn("native menu unavailable", error));
    return () => {
      cancelled = true;
    };
  }, [
    appPlatform,
    settingsQuery.isFetched,
    t,
    recentKey,
    queryClient,
    navigate,
    rescan,
  ]);

  useEffect(() => {
    if (!menuController) return;
    void menuController.setScanView({ chart: menuChart, live: menuLive });
  }, [menuController, menuChart, menuLive]);

  useEffect(() => {
    if (!menuController) return;
    void menuController.setEnabled({
      "quick-look": menuRows && platform === "macos",
      reveal: menuRows && !menuReadOnly,
      "copy-path": menuRows,
      "move-to-trash": menuRows && !menuReadOnly,
    });
  }, [menuController, menuRows, menuReadOnly, platform]);

  useEffect(() => {
    const running = appInfo.data?.version;
    const store = useAppStore.getState();
    if (running && store.availableUpdate === running) {
      store.setAvailableUpdate(null);
      useUpdateStore.getState().reset();
    }
  }, [appInfo.data?.version]);

  useEffect(() => {
    if (!isTauri()) return;
    return listenForUpdateProgress();
  }, []);

  useEffect(() => {
    const settings = settingsQuery.data;
    if (!settings?.auto_update_check || !isTauri()) return;
    const last = Number(
      localStorage.getItem("dustbunny.lastUpdateCheck") ?? "0",
    );
    if (Date.now() - last < 24 * 60 * 60 * 1000) return;
    localStorage.setItem("dustbunny.lastUpdateCheck", String(Date.now()));
    void useUpdateStore.getState().check({ quiet: true });
  }, [settingsQuery.data]);

  const [launch, setLaunch] = useState<StartupLaunch | null>();
  const startupTaken = useRef(false);

  useEffect(() => {
    if (!isTauri()) {
      setLaunch(null);
      return;
    }
    if (startupTaken.current) return;
    startupTaken.current = true;
    void api
      .startupConsume()
      .then((intent) => {
        if (intent.path) useAppStore.getState().setStartupPath(intent.path);
        setLaunch(intent);
      })
      .catch(() => setLaunch(null));
  }, []);

  useEffect(() => {
    if (launch?.route) {
      navigate(launch.route);
    } else if (launch?.scan) {
      const tab = launch.tab;
      navigate(
        `/scan/${launch.scan}${tab ? `?tab=${encodeURIComponent(tab)}` : ""}`,
      );
    }
  }, [launch?.route, launch?.scan, launch?.tab, navigate]);

  useEffect(() => {
    if (!isTauri()) return;
    if (STATIC_ROUTES.has(location.pathname)) {
      localStorage.setItem(LAST_ROUTE_KEY, location.pathname);
    }
  }, [location.pathname]);

  useEffect(() => {
    if (restoredRoute.current || !appInfo.data || launch === undefined) return;
    restoredRoute.current = true;
    if (launch?.route) return;
    const saved = localStorage.getItem(LAST_ROUTE_KEY);
    if (saved && saved !== "/" && STATIC_ROUTES.has(saved)) {
      navigate(saved, { replace: true });
    }
  }, [appInfo.data, launch, navigate]);

  useEffect(() => {
    if (!launch?.search) return;
    const query = launch.search_query;
    const timer = window.setTimeout(() => {
      const store = useAppStore.getState();
      store.setSearchSeed(query ?? "");
      store.setSearchOpen(true);
    }, 800);
    return () => window.clearTimeout(timer);
  }, [launch?.search, launch?.search_query]);

  useEffect(() => {
    if (!isTauri()) return;
    let disposed = false;
    const unlisten: Array<() => void> = [];
    const fullRefreshedAt = new Map<string, number>();
    const registrations = [
      onScanProgress(({ scan_id, progress }) => {
        if (disposed) return;
        queryClient.setQueryData<ScanSummary>(["scan", scan_id], (previous) =>
          previous
            ? {
                ...previous,
                status: "scanning",
                progress,
                totals: {
                  ...previous.totals,
                  logical: progress.logical,
                  allocated: progress.allocated,
                  files: progress.total_files,
                  dirs: progress.total_dirs,
                },
              }
            : previous,
        );
        const now = Date.now();
        const refreshFull =
          now - (fullRefreshedAt.get(scan_id) ?? 0) >= FULL_REFRESH_MS;
        if (refreshFull) fullRefreshedAt.set(scan_id, now);
        const running = queryClient.getQueryData<ScanSummary[]>([
          "runningScans",
        ]);
        if (running?.some((scan) => scan.id === scan_id)) {
          queryClient.setQueryData<ScanSummary[]>(["runningScans"], (list) =>
            list?.map((scan) =>
              scan.id === scan_id ? { ...scan, progress } : scan,
            ),
          );
        } else {
          void queryClient.invalidateQueries({ queryKey: ["runningScans"] });
        }
        invalidateSoonMany(
          queryClient,
          scanProgressKeys(queryClient, scan_id, refreshFull),
          { keepRunning: true },
        );
      }),
      onScanSaving(({ scan_id }) => {
        if (disposed) return;
        dropRunningScan(queryClient, scan_id);
        void queryClient.invalidateQueries({ queryKey: ["scan", scan_id] });
        void queryClient.invalidateQueries({ queryKey: ["layout", scan_id] });
      }),
      onOpenScan((scanId) => {
        if (!disposed) navigate(`/scan/${scanId}`);
      }),
      onOpenPath((path) => {
        if (disposed) return;
        void api
          .startScan({ roots: [path], save: true })
          .then((summary) => navigate(`/scan/${summary.id}`))
          .catch((error) =>
            notifyApp({
              tone: "error",
              title: tRef.current("errors.scanStart"),
              message: errorMessage(error),
            }),
          );
      }),
      onIndexStatus((status) => {
        if (disposed) return;
        const previous = queryClient.getQueryData<IndexStatus>(["indexStatus"]);
        queryClient.setQueryData(["indexStatus"], status);
        const transitioned =
          status.state !== previous?.state ||
          status.built_at !== previous?.built_at;
        if (
          transitioned &&
          (status.state === "ready" || status.state === "empty")
        ) {
          void queryClient.invalidateQueries({
            queryKey: ["search", "index"],
          });
        } else if (
          status.state === "ready" &&
          status.updated_at !== previous?.updated_at
        ) {
          void queryClient.invalidateQueries({
            queryKey: ["search", "index"],
            refetchType: "inactive",
          });
        }
      }),
      onScanLiveChanged(({ scan_id, live, totals, changes }) => {
        if (disposed) return;
        queryClient.setQueryData<ScanSummary>(["scan", scan_id], (previous) =>
          previous
            ? { ...previous, live, totals: totals ?? previous.totals }
            : previous,
        );
        const changed =
          changes !== undefined &&
          changes.added + changes.removed + changes.modified > 0;
        invalidateSoonMany(
          queryClient,
          changed
            ? [
                ["layout", scan_id],
                ["children", scan_id],
                ["extensions", scan_id],
                ["extensionFiles", scan_id],
                ["cleanupScan", scan_id],
                ["coverage", scan_id],
              ]
            : [["coverage", scan_id]],
        );
      }),
      onQuitBlocked(() => {
        if (disposed) return;
        void (async () => {
          const quit = await confirmDestructive({
            title: tRef.current("app.quitBusyTitle"),
            message: tRef.current("app.quitBusyBody"),
            okLabel: tRef.current("app.quitAnyway"),
            cancelLabel: tRef.current("common.cancel"),
            returnFocus:
              document.activeElement instanceof HTMLElement
                ? document.activeElement
                : null,
            tone: "danger",
          });
          if (quit) void api.quitNow();
        })();
      }),
      onOpenGlobalSearch(() => {
        if (disposed) return;
        const store = useAppStore.getState();
        store.setSearchSeed("", "index");
        store.setSearchOpen(true);
      }),
      onTrayAction((payload) => {
        if (disposed) return;
        const action = trayActionTarget(payload);
        if (!action) return;
        switch (action.kind) {
          case "scan-home": {
            const home = homeDirRef.current;
            if (!home) return;
            navigate("/");
            scanRef.current([home]);
            return;
          }
          case "scan-volume":
            navigate("/");
            scanRef.current([action.mount]);
            return;
          case "open-cleanup":
            navigate("/cleanup");
            return;
          case "open-search": {
            const store = useAppStore.getState();
            store.setSearchSeed("", "index");
            store.setSearchOpen(true);
            return;
          }
        }
      }),
      onAppsUpdated((apps) => {
        if (disposed) return;
        queryClient.setQueryData(["apps"], apps);
      }),
      onDomainCleanersUpdated((update) => {
        if (disposed) return;
        queryClient.setQueryData(
          ["domainCleaners", update.include_system_wide],
          update.scan,
        );
      }),
      onSmartDeleteApp((event) => {
        if (disposed) return;
        void queryClient.invalidateQueries({
          queryKey: ["appsOrphanedLeftovers"],
        });
        useAppStore.getState().setAppsLeftoversNotice({
          app: event.app_name,
          count: event.artifact_count,
        });
      }),
      onRuntimesUpdated((groups) => {
        if (disposed) return;
        queryClient.setQueryData(["runtimes"], groups);
      }),
      onVolumesChanged(() => {
        if (disposed) return;
        void queryClient.invalidateQueries({ queryKey: ["volumes"] });
        void queryClient.invalidateQueries({ queryKey: ["spaceForecasts"] });
      }),
      onScanFinished(({ scan_id, summary }) => {
        if (disposed) return;
        queryClient.setQueryData(["scan", scan_id], summary);
        dropRunningScan(queryClient, scan_id);
        flushInvalidations(queryClient);
        void queryClient.invalidateQueries({ queryKey: ["layout", scan_id] });
        void queryClient.invalidateQueries({ queryKey: ["children", scan_id] });
        void queryClient.invalidateQueries({ queryKey: ["coverage", scan_id] });
        void queryClient.invalidateQueries({
          queryKey: ["cleanupScan", scan_id],
        });
        void queryClient.invalidateQueries({ queryKey: ["history"] });
        void queryClient.invalidateQueries({ queryKey: ["growth"] });
        const onThisScan = window.location.hash.startsWith(`#/scan/${scan_id}`);
        if (summary.status === "failed" && !onThisScan) {
          notifyApp({
            tone: "error",
            title: tRef.current("scan.failed"),
            message: tRef.current(scanFailureKey(summary.error_code)),
            action: {
              label: tRef.current("scan.openScan"),
              onClick: () => {
                dismissApp();
                navigate(`/scan/${scan_id}`);
              },
            },
          });
        }
        if (summary.status === "complete" && isInBackground()) {
          void signalBackgroundCompletion(
            summary.roots.map((root) => root.display_path).join(", ") ||
              tRef.current("nav.scan"),
          );
        }
      }),
      onAutomationRuleRan(() => {
        if (disposed) return;
        void queryClient.invalidateQueries({ queryKey: ["settings"] });
        void queryClient.invalidateQueries({ queryKey: ["history"] });
        void queryClient.invalidateQueries({ queryKey: ["cleanupActivity"] });
        void queryClient.invalidateQueries({ queryKey: ["cleanupJournal"] });
        void queryClient.invalidateQueries({ queryKey: ["cleanupReceipts"] });
      }),
      onScheduledScanFinished(() => {
        if (disposed) return;
        void queryClient.invalidateQueries({ queryKey: ["settings"] });
        void queryClient.invalidateQueries({ queryKey: ["history"] });
        void queryClient.invalidateQueries({ queryKey: ["growth"] });
      }),
    ];
    for (const registration of registrations) {
      void registration
        .then((cleanup) => {
          if (disposed) cleanup();
          else unlisten.push(cleanup);
        })
        .catch((error) => console.warn("event listener unavailable", error));
    }

    return () => {
      disposed = true;
      discardInvalidations(queryClient);
      for (const cleanup of unlisten) cleanup();
      unlisten.length = 0;
    };
  }, [dismissApp, navigate, notifyApp, queryClient]);

  useEffect(() => {
    if (!isTauri()) return;
    const clear = () => void clearBackgroundSignal();
    const onVisibility = () => {
      if (!document.hidden) clear();
    };
    window.addEventListener("focus", clear);
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      window.removeEventListener("focus", clear);
      document.removeEventListener("visibilitychange", onVisibility);
    };
  }, []);

  useEffect(() => {
    const handler = (event: KeyboardEvent) => {
      const command = resolveShortcut(event, {
        platform: useAppStore.getState().platform,
        modalOpen: isModalOpen(),
      });
      if (!command) return;
      event.preventDefault();
      runCommand(command);
    };
    window.addEventListener("keydown", handler);
    return () => window.removeEventListener("keydown", handler);
  }, []);

  return (
    <DirectionProvider dir={dirForLocale(locale)}>
      <IconContext.Provider value={ICON_DEFAULTS}>
        <AppFeedbackProvider value={appFeedback}>
          <TooltipProvider>
            <Routes>
              <Route
                element={
                  <AppShell version={appInfo.data?.version ?? "0.1.0"} />
                }
              >
                <Route index element={<HomePage />} />
                <Route path="scan/:scanId" element={<ScanPage />} />
                <Route path="status" element={<StatusPage />} />
                <Route path="cleanup" element={<CleanupPage />} />
                <Route path="apps" element={<AppsPage />} />
                <Route path="runtimes" element={<RuntimesPage />} />
                <Route path="debloat" element={<DebloatPage />} />
                <Route path="settings" element={<SettingsRedirect />} />
                <Route path="help" element={<HelpRedirect />} />
                <Route path="*" element={<Navigate to="/" replace />} />
              </Route>
            </Routes>
          </TooltipProvider>
        </AppFeedbackProvider>
      </IconContext.Provider>
    </DirectionProvider>
  );
}

function SettingsRedirect() {
  const { hash } = useLocation();
  const openSettings = useAppStore((state) => state.openSettings);
  useEffect(() => {
    openSettings(settingsSectionFromHash(hash));
  }, [hash, openSettings]);
  return <Navigate to="/" replace />;
}

function HelpRedirect() {
  const openHelp = useAppStore((state) => state.openHelp);
  useEffect(() => {
    openHelp();
  }, [openHelp]);
  return <Navigate to="/" replace />;
}
