import { lazy, Suspense, useEffect } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { DirectionProvider } from "@radix-ui/react-direction";
import { useTranslation } from "react-i18next";
import { Routes, Route, Navigate, useNavigate } from "react-router-dom";
import {
  api,
  isTauri,
  onIndexStatus,
  onOpenPath,
  onOpenScan,
  onScanFinished,
  onScanLiveChanged,
  onScanProgress,
  onScanSaving,
  onVolumesChanged,
} from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { dirForLocale } from "@/lib/format";
import { volumeChangeLabels } from "@/lib/volumes";
import {
  discardInvalidations,
  flushInvalidations,
  invalidateSoon,
} from "@/lib/queryInvalidation";
import { installCommands, resolveShortcut, runCommand } from "@/lib/commands";
import { debloatOverviewQuery } from "@/lib/debloat";
import { isModalOpen, normalizeOs } from "@/lib/platform";
import { installApplicationMenu } from "@/lib/native-menu";
import { appReady, setWindowTheme } from "@/lib/window";
import { applyTheme, useAppStore } from "@/lib/store";
import { TooltipProvider } from "@/components/Tooltip";
import AppShell from "./AppShell";
import HomePage from "@/features/home/HomePage";
import { useStartScan } from "@/features/scan/useStartScan";

const ScanPage = lazy(() => import("@/features/scan/ScanPage"));
const HistoryPage = lazy(() => import("@/features/history/HistoryPage"));
const SettingsPage = lazy(() => import("@/features/settings/SettingsPage"));
const HelpPage = lazy(() => import("@/features/help/HelpPage"));
const CleanupPage = lazy(() => import("@/features/cleanup/CleanupPage"));
const DebloatPage = lazy(() => import("@/features/debloat/DebloatPage"));
import type { ScanSummary } from "@/lib/types";

export default function App() {
  const locale = useAppStore((state) => state.locale);
  const theme = useAppStore((state) => state.theme);
  const hydrate = useAppStore((state) => state.hydrateFromSettings);
  const toast = useAppStore((state) => state.toast);
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  const { t } = useTranslation();
  const { choose } = useStartScan();

  const settingsQuery = useQuery({
    queryKey: ["settings"],
    queryFn: api.settingsGet,
    enabled: isTauri(),
  });
  const appInfo = useQuery({
    queryKey: ["appInfo"],
    queryFn: api.appInfo,
    enabled: isTauri(),
  });

  useEffect(() => {
    if (settingsQuery.data) hydrate(settingsQuery.data);
  }, [settingsQuery.data, hydrate]);

  useEffect(() => {
    document.documentElement.dir = dirForLocale(locale);
    document.documentElement.lang = locale;
  }, [locale]);

  useEffect(() => {
    if (!appInfo.data) return;
    useAppStore.getState().setPlatform(normalizeOs(appInfo.data.platform));
    document.documentElement.dataset.material =
      appInfo.data.window_material || "none";
  }, [appInfo.data]);

  useEffect(() => {
    if (!isTauri()) return;
    void queryClient.prefetchQuery({
      ...debloatOverviewQuery,
      queryFn: api.debloatOverview,
    });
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
      search: () => useAppStore.getState().setSearchOpen(true, "keyboard"),
      "new-scan": () => void choose(),
      "open-folder": () => void choose(t("menu.openFolder")),
      settings: () => navigate("/settings"),
      help: () => navigate("/help"),
      shortcuts: () => useAppStore.getState().setShortcutsOpen(true),
      scan: () => navigate("/"),
      cleanup: () => navigate("/cleanup"),
      debloat: () => navigate("/debloat"),
      history: () => navigate("/history"),
    });
  }, [choose, navigate, t]);

  useEffect(() => {
    if (!appInfo.data || !settingsQuery.isFetched) return;
    let cancelled = false;
    void installApplicationMenu({
      platform: normalizeOs(appInfo.data.platform),
      t,
      run: runCommand,
    })
      .catch((error) => console.warn("native menu unavailable", error))
      .finally(() => {
        if (cancelled) return;
        window.setTimeout(() => {
          if (!cancelled) void appReady();
        }, 30);
      });
    return () => {
      cancelled = true;
    };
  }, [appInfo.data, settingsQuery.isFetched, t]);

  useEffect(() => {
    const settings = settingsQuery.data;
    if (!settings?.auto_update_check || !isTauri()) return;
    const last = Number(
      localStorage.getItem("dustbunny.lastUpdateCheck") ?? "0",
    );
    if (Date.now() - last < 24 * 60 * 60 * 1000) return;
    localStorage.setItem("dustbunny.lastUpdateCheck", String(Date.now()));
    void api
      .updateCheck()
      .then((update) => {
        if (update) {
          toast({
            title: t("settings.updateAvailable"),
            message: `DustBunny ${update.version} — ${t("settings.updateNow")}`,
            tone: "neutral",
          });
        }
      })
      .catch(() => {});
  }, [settingsQuery.data, t, toast]);

  useEffect(() => {
    if (appInfo.data?.startup_route) {
      navigate(appInfo.data.startup_route);
    }
  }, [appInfo.data?.startup_route, navigate]);

  useEffect(() => {
    if (appInfo.data?.startup_search) {
      const timer = window.setTimeout(() => {
        const store = useAppStore.getState();
        store.setSearchSeed(appInfo.data?.startup_search_query ?? "");
        store.setSearchOpen(true, "keyboard");
      }, 800);
      return () => window.clearTimeout(timer);
    }
  }, [appInfo.data?.startup_search, appInfo.data?.startup_search_query]);

  useEffect(() => {
    if (!isTauri()) return;
    let disposed = false;
    const unlisten: Array<() => void> = [];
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
        invalidateSoon(queryClient, ["layout", scan_id]);
        invalidateSoon(queryClient, ["children", scan_id]);
      }),
      onScanSaving(({ scan_id }) => {
        if (disposed) return;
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
            toast({
              title: t("errors.scanStart"),
              message: errorMessage(error),
              tone: "danger",
            }),
          );
      }),
      onIndexStatus((status) => {
        if (disposed) return;
        queryClient.setQueryData(["indexStatus"], status);
      }),
      onScanLiveChanged(({ scan_id, live, totals }) => {
        if (disposed) return;
        queryClient.setQueryData<ScanSummary>(["scan", scan_id], (previous) =>
          previous
            ? { ...previous, live, totals: totals ?? previous.totals }
            : previous,
        );
        invalidateSoon(queryClient, ["layout", scan_id]);
        invalidateSoon(queryClient, ["children", scan_id]);
        invalidateSoon(queryClient, ["coverage", scan_id]);
      }),
      onVolumesChanged(({ added, removed }) => {
        if (disposed) return;
        void queryClient.invalidateQueries({ queryKey: ["volumes"] });
        if (added.length > 0) {
          toast({
            title: t("volumes.connected"),
            message: volumeChangeLabels(added),
            tone: "success",
          });
        }
        if (removed.length > 0) {
          toast({
            title: t("volumes.disconnected"),
            message: volumeChangeLabels(removed),
            tone: "neutral",
          });
        }
      }),
      onScanFinished(({ scan_id, summary, saved }) => {
        if (disposed) return;
        queryClient.setQueryData(["scan", scan_id], summary);
        flushInvalidations(queryClient);
        void queryClient.invalidateQueries({ queryKey: ["layout", scan_id] });
        void queryClient.invalidateQueries({ queryKey: ["children", scan_id] });
        void queryClient.invalidateQueries({ queryKey: ["coverage", scan_id] });
        void queryClient.invalidateQueries({
          queryKey: ["cleanupScan", scan_id],
        });
        void queryClient.invalidateQueries({ queryKey: ["history"] });
        if (summary.error) {
          toast({
            title: t("errors.generic"),
            message: summary.error,
            tone: "danger",
          });
        } else if (summary.status === "complete" && saved) {
          toast({
            title: t("scan.saved"),
            message: summary.roots.map((root) => root.display_path).join(", "),
            tone: "success",
          });
        }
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
  }, [navigate, queryClient, t, toast]);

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
      <TooltipProvider>
        <Suspense fallback={null}>
          <Routes>
            <Route
              element={<AppShell version={appInfo.data?.version ?? "0.1.0"} />}
            >
              <Route index element={<HomePage />} />
              <Route path="scan/:scanId" element={<ScanPage />} />
              <Route path="cleanup" element={<CleanupPage />} />
              <Route path="debloat" element={<DebloatPage />} />
              <Route path="history" element={<HistoryPage />} />
              <Route path="settings" element={<SettingsPage />} />
              <Route path="help" element={<HelpPage />} />
              <Route path="*" element={<Navigate to="/" replace />} />
            </Route>
          </Routes>
        </Suspense>
      </TooltipProvider>
    </DirectionProvider>
  );
}
