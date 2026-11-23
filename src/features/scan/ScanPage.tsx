import {
  useEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type ReactNode,
} from "react";
import { keepPreviousData, useMutation, useQuery } from "@tanstack/react-query";
import {
  ArrowLeft,
  ArrowUpRight,
  CircleAlert,
  Eraser,
  FolderOpen,
  MoreHorizontal,
  Pause,
  Play,
  RefreshCw,
  Search,
  Square,
  X,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { useNavigate, useParams, useSearchParams } from "react-router-dom";
import SunburstCanvas from "@/charts/SunburstCanvas";
import TreemapCanvas from "@/charts/TreemapCanvas";
import { api, isTauri } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import {
  cn,
  formatBytes,
  formatCount,
  formatDuration,
  formatPercent,
  formatRelative,
  formatSpeed,
  shortName,
  percentOf,
} from "@/lib/format";
import { buildHiddenNode, HIDDEN_NODE_ID } from "@/lib/hidden";
import { liveLabelKey, liveState } from "@/lib/live";
import { hasSeen, markSeen } from "@/lib/seen";
import { volumeName } from "@/lib/volumes";
import { registerCommand } from "@/lib/commands";
import { useScanActions } from "@/lib/scan-actions";
import { useScanViews } from "@/lib/scan-view";
import { useAppStore } from "@/lib/store";
import { usePresence } from "@/lib/usePresence";
import * as DropdownMenu from "@radix-ui/react-dropdown-menu";
import { useResolvedTheme } from "@/lib/useResolvedTheme";
import { isEditableTarget, isModalOpen, matchesModifier } from "@/lib/platform";
import type { ChartMetric, LayoutNode } from "@/lib/types";
import CoveragePanel from "./CoveragePanel";
import HistoryPanel from "./HistoryPanel";
import Inspector from "./Inspector";
import SplitResizer from "@/components/SplitResizer";
import Select from "@/components/Select";
import Tooltip from "@/components/Tooltip";
import { MenuEntries, type ContextMenuEntry } from "@/components/ContextMenu";
import CleanupPanel from "@/features/cleanup/CleanupPanel";
import { useRemoteScan } from "@/features/connections/useRemoteScan";
import { isReadOnlyVolumeSummary, isRemoteSummary } from "@/lib/remote";
import Page from "@/app/Page";
import EmptyState from "@/components/EmptyState";
import PageHeader from "@/components/PageHeader";
import RetryAction from "@/components/RetryAction";
import Tabs from "@/components/Tabs";
import "./scan.css";

import Button from "@/components/Button";
import IconButton from "@/components/IconButton";
import Tag from "@/components/Tag";
import Spinner from "@/components/Spinner";
const SCAN_TABS = ["results", "coverage", "history", "cleanup"] as const;
type Tab = (typeof SCAN_TABS)[number];

export default function ScanPage() {
  const { scanId } = useParams<{ scanId: string }>();
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const navigate = useNavigate();
  const theme = useResolvedTheme();
  const chart = useAppStore((state) => state.chart);
  const setChart = useAppStore((state) => state.setChart);
  const chartDepth = useAppStore((state) => state.chartDepth);
  const setChartDepth = useAppStore((state) => state.setChartDepth);
  const maxChildren = useAppStore((state) => state.chartMaxChildren);
  const chartMetric = useAppStore((state) => state.chartMetric);
  const setChartMetric = useAppStore((state) => state.setChartMetric);
  const toast = useAppStore((state) => state.toast);
  const platform = useAppStore((state) => state.platform);
  const [tab, setTab] = useState<Tab>("results");
  const [hintDismissed, setHintDismissed] = useState(false);
  const [focusId, setFocusId] = useState<number | null>(null);
  const [hiddenFocus, setHiddenFocus] = useState(false);
  const [groupReveal, setGroupReveal] = useState<{
    from: number;
    token: number;
  } | null>(null);
  const [searchParams, setSearchParams] = useSearchParams();
  const setActiveScanId = useAppStore((state) => state.setActiveScanId);
  const [inspectorWidth, setInspectorWidth] = useState(() => {
    const stored = Number(localStorage.getItem("dustbunny.inspectorWidth"));
    return Number.isFinite(stored) && stored >= 280
      ? Math.min(520, stored)
      : 340;
  });
  const [resizingInspector, setResizingInspector] = useState(false);

  useEffect(() => {
    localStorage.setItem("dustbunny.inspectorWidth", String(inspectorWidth));
  }, [inspectorWidth]);

  useEffect(() => {
    setActiveScanId(scanId ?? null);
    return () => setActiveScanId(null);
  }, [scanId, setActiveScanId]);

  const rememberView = useScanViews((state) => state.remember);

  useEffect(() => {
    const view = scanId ? useScanViews.getState().views[scanId] : undefined;
    setFocusId(view?.focusId ?? null);
    setGroupReveal(null);
    setTab(view?.tab === "cleanup" ? "cleanup" : "results");
  }, [scanId]);

  useEffect(() => {
    if (!scanId) return;
    rememberView(scanId, { focusId, tab });
  }, [scanId, focusId, tab, rememberView]);

  useEffect(() => {
    setGroupReveal(null);
  }, [focusId]);

  useEffect(() => {
    const focus = Number(searchParams.get("focus"));
    const nextTab = searchParams.get("tab");
    if (nextTab && SCAN_TABS.includes(nextTab as Tab)) {
      setTab(nextTab as Tab);
    }
    if (Number.isFinite(focus) && focus > 0) {
      setFocusId(focus);
      const next = new URLSearchParams(searchParams);
      next.delete("focus");
      next.delete("tab");
      setSearchParams(next, { replace: true });
    } else if (nextTab) {
      const next = new URLSearchParams(searchParams);
      next.delete("tab");
      setSearchParams(next, { replace: true });
    }
  }, [searchParams, setSearchParams]);

  const summary = useQuery({
    queryKey: ["scan", scanId],
    queryFn: () => api.scanGet(scanId!),
    enabled: Boolean(scanId),
    refetchInterval: (query) => {
      const data = query.state.data;
      if (!data) return false;
      if (data.status === "scanning") return 1200;
      if (!data.saved && !data.error) return 1200;
      if (data.live.enabled && data.live.state === "pending") return 1500;
      return false;
    },
  });

  const volumes = useQuery({
    queryKey: ["volumes"],
    queryFn: api.volumes,
    enabled: isTauri(),
  });

  const cleanup = useQuery({
    queryKey: ["cleanupScan", scanId],
    queryFn: () => api.cleanupScan(scanId!),
    enabled:
      Boolean(scanId) &&
      summary.data?.status === "complete" &&
      !isRemoteSummary(summary.data) &&
      !isReadOnlyVolumeSummary(summary.data),
    staleTime: 60_000,
  });

  const coverageReport = useQuery({
    queryKey: ["coverage", scanId],
    queryFn: () => api.coverage(scanId!),
    enabled: Boolean(scanId) && summary.data?.status !== "scanning",
    retry: 0,
  });

  const hiddenSlice = useMemo(() => {
    if (chartMetric !== "allocated") return null;
    const rows = coverageReport.data?.hidden ?? [];
    if (!rows.length) return null;
    return buildHiddenNode(
      t("coverage.hiddenTitle"),
      rows.map((row) => ({
        name:
          row.kind === "system_volume"
            ? t("coverage.hiddenSystemVolume", { name: row.name })
            : t("coverage.hiddenUnreadable"),
        bytes: row.bytes,
      })),
    );
  }, [coverageReport.data, chartMetric, t]);

  const layout = useQuery({
    queryKey: ["layout", scanId, focusId, chartDepth, maxChildren, chartMetric],
    queryFn: () =>
      api.scanLayout(scanId!, focusId, chartDepth, maxChildren, chartMetric),
    enabled: Boolean(scanId) && summary.isSuccess,
    // A drill keeps the chart mounted on the layout it is leaving, so the new
    // focus morphs out of it instead of arriving as a fresh entrance.
    placeholderData: keepPreviousData,
  });

  useEffect(() => {
    if (!layout.data || layout.isPlaceholderData) return;
    if (focusId !== null && layout.data.focus.id !== focusId) {
      setFocusId(layout.data.focus.id);
    }
  }, [layout.data, layout.isPlaceholderData, focusId]);

  useEffect(() => {
    setHiddenFocus(false);
  }, [focusId]);

  const data = summary.data;
  const remote = isRemoteSummary(data);
  const readOnlyVolume = isReadOnlyVolumeSummary(data);
  useEffect(() => {
    if ((remote || readOnlyVolume) && tab === "cleanup") setTab("results");
  }, [remote, readOnlyVolume, tab]);
  const rootPaths = data?.roots.map((root) => root.display_path) ?? [];
  const live = data?.live;
  const livePaused = live != null && liveState(live, true) === "paused";
  const liveEnabled = !remote && Boolean(live?.enabled);
  const hasScan = Boolean(data);

  const remoteScan = useRemoteScan();
  const rescan = useMutation({
    mutationFn: () => api.startScan({ roots: rootPaths, save: true }),
    onSuccess: (next) => navigate(`/scan/${next.id}`),
    onError: (error) =>
      toast({
        title: t("errors.scanStart"),
        message: errorMessage(error),
        tone: "danger",
      }),
  });

  const cancel = useMutation({
    mutationFn: () => api.scanCancel(scanId!),
  });

  const toggleLive = useMutation({
    mutationFn: (enabled: boolean) => api.scanSetLive(scanId!, enabled),
    onSuccess: (next) => {
      summary.refetch();
      toast({
        title: next.live.enabled ? t("scan.liveOn") : t("scan.liveOff"),
        message: t(liveLabelKey(liveState(next.live, true))),
        tone: "neutral",
      });
    },
    onError: (error) =>
      toast({
        title: t("errors.generic"),
        message: errorMessage(error),
        tone: "danger",
      }),
  });

  const scanning = data?.status === "scanning";
  const publishChart = useScanActions((state) => state.setChart);
  const liveAvailable = hasScan && !scanning && liveEnabled;

  useEffect(() => {
    publishChart(hasScan, liveAvailable);
    return () => publishChart(false, false);
  }, [hasScan, liveAvailable, publishChart]);

  useEffect(() => {
    const disposers = [
      registerCommand("sunburst", () => setChart("sunburst")),
      registerCommand("treemap", () => setChart("treemap")),
      registerCommand("live", () => {
        if (liveAvailable) toggleLive.mutate(livePaused);
      }),
    ];
    return () => disposers.forEach((dispose) => dispose());
  }, [liveAvailable, livePaused, setChart, toggleLive]);
  const progress = data?.progress;
  const focus = layout.data?.focus;
  const biggest = layout.data?.focus.children?.[0] ?? null;
  const ancestors = layout.data?.ancestors ?? [];
  const parentId =
    ancestors.length > 0 ? ancestors[ancestors.length - 1]!.id : null;

  const showHint =
    !scanning &&
    !hiddenFocus &&
    focusId === null &&
    Boolean(layout.data) &&
    !hintDismissed &&
    !hasSeen("dustbunny.chartHintSeen", "v1");
  const hint = usePresence(showHint, 140);

  useEffect(() => {
    if (focusId !== null) markSeen("dustbunny.chartHintSeen", "v1");
  }, [focusId]);

  const searchHere = async () => {
    if (!focus) return;
    try {
      const node = await api.scanNode(scanId!, focus.id);
      const store = useAppStore.getState();
      store.openSearchInFolder(node.path);
    } catch (error) {
      toast({
        title: t("errors.generic"),
        message: errorMessage(error),
        tone: "danger",
      });
    }
  };

  useEffect(() => {
    const handler = (event: KeyboardEvent) => {
      if (event.defaultPrevented || isModalOpen()) return;
      const typing = isEditableTarget(event.target);
      if (
        matchesModifier(event, platform) &&
        event.shiftKey &&
        event.key.toLowerCase() === "c" &&
        !typing &&
        focus
      ) {
        event.preventDefault();
        void api
          .scanNode(scanId!, focus.id)
          .then((node) => navigator.clipboard.writeText(node.path))
          .then(() =>
            toast({
              title: t("common.pathCopied"),
              message: shortName(focus.name) || t("inspector.allLocations"),
              tone: "success",
            }),
          )
          .catch((err) =>
            toast({
              title: t("errors.generic"),
              message: errorMessage(err),
              tone: "danger",
            }),
          );
        return;
      }
      if (typing || event.metaKey || event.ctrlKey || event.altKey) {
        return;
      }
      if (event.key.toLowerCase() === "s") {
        setChart("sunburst");
      } else if (event.key.toLowerCase() === "t") {
        setChart("treemap");
      } else if (
        event.key.toLowerCase() === "l" &&
        hasScan &&
        !scanning &&
        liveEnabled
      ) {
        event.preventDefault();
        toggleLive.mutate(livePaused);
      } else if (event.key === "Backspace") {
        event.preventDefault();
        setFocusId(parentId);
      }
    };
    window.addEventListener("keydown", handler);
    return () => window.removeEventListener("keydown", handler);
  }, [
    focus,
    parentId,
    platform,
    scanId,
    scanning,
    setChart,
    hasScan,
    liveEnabled,
    livePaused,
    t,
    toast,
    toggleLive,
  ]);

  const reveal = async (path: string) => {
    try {
      await api.revealPath(path);
    } catch (error) {
      toast({
        title: t("errors.pathMissing"),
        message: errorMessage(error),
        tone: "danger",
      });
    }
  };

  if (!scanId) return null;

  const revealNode = async (id: number) => {
    try {
      const node = await api.scanNode(scanId, id);
      await reveal(node.path);
    } catch (error) {
      toast({
        title: t("errors.pathMissing"),
        message: errorMessage(error),
        tone: "danger",
      });
    }
  };

  if (summary.isLoading) {
    return (
      <span className="sr-only" role="status">
        {t("common.loading")}
      </span>
    );
  }

  if (summary.isError || !data) {
    return (
      <Page header={<PageHeader title={t("nav.scan")} />}>
        <EmptyState
          size="large"
          level={2}
          icon={CircleAlert}
          title={t("scan.notFound")}
          body={errorMessage(summary.error)}
          action={{
            label: t("scan.backHome"),
            primary: true,
            onClick: () => navigate("/"),
          }}
          secondaryAction={{
            label: t("common.retry"),
            onClick: () => summary.refetch(),
          }}
        />
      </Page>
    );
  }

  const singleRoot = data.roots.length === 1 ? data.roots[0] : null;
  const volumeLabel = singleRoot?.is_volume_root
    ? volumeName(volumes.data, singleRoot.display_path)
    : undefined;
  const rootLabel = singleRoot
    ? volumeLabel || shortName(singleRoot.display_path)
    : t("scan.locations", { count: rootPaths.length });
  const primaryRoot = rootPaths[0] ?? "";
  // At a scanned volume's root, name what the chart and inspector show after
  // the volume too, not the bare mount path.
  const focusDisplay =
    focus && volumeLabel && ancestors.length === 0
      ? { ...focus, name: volumeLabel }
      : focus;
  const focusLabel = shortName(focusDisplay?.name ?? "") || rootLabel;
  // At a volume's root the chart also paints the space no file accounts for, so
  // it stands for the whole volume rather than for the scan.
  const foldsHidden =
    Boolean(hiddenSlice) &&
    !hiddenFocus &&
    ancestors.length === 0 &&
    Boolean(focusDisplay);
  const chartFocus =
    hiddenFocus && hiddenSlice
      ? hiddenSlice
      : foldsHidden && hiddenSlice && focusDisplay
        ? {
            ...focusDisplay,
            size: focusDisplay.size + hiddenSlice.size,
            allocated: focusDisplay.allocated + hiddenSlice.allocated,
            children: [...focusDisplay.children, hiddenSlice],
          }
        : focusDisplay;
  const centerCaption = foldsHidden ? t("chart.inUse") : undefined;
  const focusChartNode = (id: number) => {
    if (id === HIDDEN_NODE_ID) {
      setHiddenFocus(true);
      return;
    }
    setFocusId(id);
  };
  const statusLabel = t(`scan.${data.status}`);
  const coverage = data.coverage_summary;
  const usedBytes = coverage?.volume_used_bytes ?? 0;
  const atVolumeRoot = !hiddenFocus && ancestors.length === 0;
  // The strip describes the chart it sits under, so it follows the size metric.
  const metricBytes =
    chartMetric === "logical" ? data.totals.logical : data.totals.allocated;
  const focusBytes =
    chartMetric === "logical"
      ? (focusDisplay?.size ?? 0)
      : (focusDisplay?.allocated ?? 0);
  const focusShare = percentOf(focusBytes, metricBytes);
  const volumeShare =
    atVolumeRoot && usedBytes > 0
      ? percentOf(data.totals.allocated, usedBytes)
      : null;
  // Beside the totals: the volume's accounting at its root, the focus's share
  // of the scan below it, nothing where neither applies.
  const footerFigure = hiddenFocus
    ? null
    : chartMetric === "allocated" && volumeShare !== null
      ? {
          value: formatPercent(volumeShare, locale, 0),
          label: t("coverage.shareOfUsed", {
            used: formatBytes(usedBytes, locale),
          }),
        }
      : atVolumeRoot
        ? null
        : {
            value: formatPercent(focusShare, locale),
            label: t("coverage.ofScanned"),
          };
  const coverageIssues = coverage?.issue_count ?? 0;
  const showSaving =
    !scanning &&
    data.saved === false &&
    !data.error &&
    data.status === "complete";
  const reclaimable =
    cleanup.data?.categories.reduce(
      (sum, category) => sum + category.bytes,
      0,
    ) ?? 0;
  const cleanupUnavailable =
    remote || readOnlyVolume || (data.status === "complete" && cleanup.isError);
  const cleanState =
    !remote &&
    !readOnlyVolume &&
    data.status === "complete" &&
    cleanup.isSuccess &&
    reclaimable === 0;
  const tabs =
    remote || readOnlyVolume
      ? SCAN_TABS.filter((value) => value !== "cleanup")
      : [...SCAN_TABS];
  const rescanAction = () => {
    if (remote && data.origin) remoteScan.openOrigin(data.origin);
    else rescan.mutate();
  };
  const recordOnly =
    !remote &&
    !readOnlyVolume &&
    data.status === "complete" &&
    cleanupUnavailable;
  const headStatusLabel = recordOnly ? t("history.recordOnly") : statusLabel;
  const reviewLabel =
    reclaimable > 0
      ? t("scan.reviewSize", { size: formatBytes(reclaimable, locale) })
      : t("cleanup.review");
  const scanMenuItems: ContextMenuEntry[] = [
    {
      label: t("scan.openRoot"),
      icon: <FolderOpen size={15} />,
      onSelect: () => void reveal(primaryRoot),
      disabled: !primaryRoot || remote,
    },
    {
      label: remote ? t("connections.reconnectTitle") : t("scan.rescan"),
      icon: <RefreshCw size={15} />,
      onSelect: rescanAction,
      disabled: scanning || rescan.isPending,
    },
  ];
  const liveHint = scanning
    ? t("scan.livePending")
    : livePaused
      ? t("scan.resumeLive")
      : t("scan.pauseLive");
  return (
    <Page
      mode="fill"
      className="scan-page"
      header={
        <header className="scan-head">
          <div className="scan-head-top">
            <div className="scan-head-identity">
              <IconButton
                type="button"
                onClick={() => navigate("/")}
                label={t("scan.backHome")}
              >
                <ArrowLeft size={17} className="rtl-flip" />
              </IconButton>
              <div className="scan-head-heading">
                <Tooltip value={rootPaths.join(", ") || undefined}>
                  <h1
                    className="display-title scan-head-title"
                    dir="auto"
                    tabIndex={0}
                  >
                    {rootLabel}
                  </h1>
                </Tooltip>
                <div className="scan-head-status">
                  <Tooltip
                    hint={recordOnly ? t("history.recordOnlyHint") : undefined}
                  >
                    <span
                      className="scan-status"
                      data-tone={data.status}
                      tabIndex={0}
                    >
                      {scanning ? <span className="status-dot" /> : null}
                      {headStatusLabel}
                    </span>
                  </Tooltip>
                  {remote ? (
                    <Tag tone="quiet">{t("connections.remoteBadge")}</Tag>
                  ) : null}
                  {readOnlyVolume ? (
                    <Tag tone="quiet">{t("scan.readOnlyVolume")}</Tag>
                  ) : null}
                  {showSaving ? (
                    <span className="scan-saving">
                      <Spinner size={12} />
                      {t("scan.saving")}
                    </span>
                  ) : null}
                  {data.live.updated_at && !scanning ? (
                    <span className="scan-updated">
                      {t("scan.lastUpdated", {
                        time: formatRelative(data.live.updated_at, locale),
                      })}
                    </span>
                  ) : null}
                  {scanning && progress ? (
                    <span className="scan-updated">
                      {t("scan.filesScanned", {
                        count: formatCount(progress.total_files, locale),
                      })}
                    </span>
                  ) : null}
                  {liveEnabled ? (
                    <Tooltip hint={liveHint}>
                      <span className="scan-live">
                        <button
                          type="button"
                          className="scan-live-button"
                          onClick={() => toggleLive.mutate(livePaused)}
                          disabled={scanning || toggleLive.isPending}
                          aria-label={liveHint}
                        >
                          {livePaused ? (
                            <Play size={11} />
                          ) : (
                            <Pause size={11} />
                          )}
                        </button>
                        {livePaused ? (
                          <span className="live-control-state">
                            {t("common.paused")}
                          </span>
                        ) : null}
                      </span>
                    </Tooltip>
                  ) : null}
                </div>
              </div>
            </div>
            <div className="scan-head-actions">
              {scanning ? (
                <Button
                  type="button"
                  onClick={() => cancel.mutate()}
                  disabled={cancel.isPending}
                  variant="danger-ghost"
                >
                  <Square size={13} />
                  {t("scan.stop")}
                </Button>
              ) : cleanState ? (
                <span className="scan-clean-state">
                  {t("scan.nothingToClean")}
                </span>
              ) : cleanupUnavailable || data.status !== "complete" ? (
                <Button
                  type="button"
                  onClick={rescanAction}
                  loading={rescan.isPending}
                  variant="primary"
                  icon={<RefreshCw size={14} />}
                >
                  {remote ? t("connections.reconnectTitle") : t("scan.rescan")}
                </Button>
              ) : tab === "cleanup" ? null : (
                <Button
                  type="button"
                  onClick={() => setTab("cleanup")}
                  variant="primary"
                >
                  <Eraser size={14} aria-hidden="true" />
                  {reviewLabel}
                </Button>
              )}
              <DropdownMenu.Root>
                <DropdownMenu.Trigger asChild>
                  <IconButton
                    type="button"
                    label={t("scan.moreActions")}
                    className="scan-menu-trigger"
                  >
                    <MoreHorizontal size={16} />
                  </IconButton>
                </DropdownMenu.Trigger>
                <DropdownMenu.Portal>
                  <DropdownMenu.Content
                    className="menu-content"
                    align="end"
                    sideOffset={6}
                  >
                    <MenuEntries
                      items={scanMenuItems}
                      item={DropdownMenu.Item}
                      separator={DropdownMenu.Separator}
                    />
                  </DropdownMenu.Content>
                </DropdownMenu.Portal>
              </DropdownMenu.Root>
            </div>
          </div>
        </header>
      }
    >
      <Tabs
        items={tabs.map((value) => ({
          value,
          label: t(`scan.${value}`),
          badge:
            value === "coverage" && coverageIssues > 0
              ? coverageIssues
              : undefined,
        }))}
        value={tab}
        onChange={(value) => setTab(value as typeof tab)}
        label={t("scan.results")}
        idPrefix="scan-tab"
        controlsId={(value) => `scan-panel-${value}`}
      />

      <TabPanel
        value="results"
        active={tab === "results"}
        className="results-tab"
      >
        <div className="explorer-toolbar">
          <nav className="breadcrumb" aria-label={t("scan.scope")}>
            {hiddenFocus ? (
              <>
                <span className="crumb-wrap">
                  <button
                    type="button"
                    className="crumb"
                    onClick={() => setHiddenFocus(false)}
                    dir="auto"
                  >
                    {rootLabel}
                  </button>
                  <span className="crumb-sep">/</span>
                </span>
                <button type="button" className="crumb current" dir="auto">
                  {t("coverage.hiddenTitle")}
                </button>
              </>
            ) : null}
            {hiddenFocus
              ? null
              : ancestors.map((ancestor) => (
                  <span className="crumb-wrap" key={ancestor.id}>
                    <button
                      type="button"
                      className="crumb"
                      onClick={() => setFocusId(ancestor.id)}
                      dir="auto"
                    >
                      {volumeName(volumes.data, ancestor.path) ??
                        shortName(ancestor.name)}
                    </button>
                    <span className="crumb-sep">/</span>
                  </span>
                ))}
            {hiddenFocus ? null : (
              <button
                type="button"
                className="crumb current"
                onClick={() => setFocusId(focus?.id ?? null)}
                dir="auto"
              >
                {focusLabel}
              </button>
            )}
          </nav>
          <div className="explorer-controls">
            {focus && !hiddenFocus ? (
              <Button
                type="button"
                onClick={() => void searchHere()}
                variant="ghost"
                size="sm"
              >
                <Search size={14} aria-hidden="true" />
                {t("search.here")}
              </Button>
            ) : null}
            {hiddenFocus || parentId !== null ? (
              <Tooltip hint={t("chart.backToParent")}>
                <IconButton
                  type="button"
                  onClick={() =>
                    hiddenFocus ? setHiddenFocus(false) : setFocusId(parentId!)
                  }
                  label={t("chart.backToParent")}
                >
                  <ArrowUpRight size={16} className="back-up-icon" />
                </IconButton>
              </Tooltip>
            ) : null}
            <div
              className="segmented"
              role="group"
              aria-label={t("chart.chartType")}
            >
              <button
                type="button"
                className={chart === "sunburst" ? "is-active" : ""}
                aria-pressed={chart === "sunburst"}
                onClick={() => setChart("sunburst")}
              >
                {t("chart.sunburst")}
              </button>
              <button
                type="button"
                className={chart === "treemap" ? "is-active" : ""}
                aria-pressed={chart === "treemap"}
                onClick={() => setChart("treemap")}
              >
                {t("chart.treemap")}
              </button>
            </div>
            <Select
              className="compact"
              value={String(chartDepth)}
              onValueChange={(value) => setChartDepth(Number(value))}
              aria-label={t("chart.depth")}
              options={[2, 3, 4, 5, 6, 7].map((depth) => ({
                value: String(depth),
                label: `${t("chart.depth")} ${depth}`,
              }))}
            />
            <Select
              className="compact"
              value={chartMetric}
              onValueChange={(value) => setChartMetric(value as ChartMetric)}
              aria-label={t("chart.metric")}
              options={[
                {
                  value: "allocated",
                  label: remote ? t("chart.size") : t("chart.allocated"),
                },
                { value: "logical", label: t("chart.logical") },
              ]}
            />
          </div>
        </div>

        <div
          className={cn("explorer-body", resizingInspector && "is-resizing")}
          style={
            { "--inspector-width": `${inspectorWidth}px` } as CSSProperties
          }
        >
          <section className="chart-stage">
            {data.error ? (
              <div className="chart-scan-overlay is-error">
                <CircleAlert size={16} />
                <span>{data.error}</span>
              </div>
            ) : scanning && progress ? (
              <div className="chart-scan-overlay">
                <div className="scan-progress-top">
                  <span className="progress-pulse" />
                  <span>
                    {t("scan.currentPath", {
                      path: progress.current_path || "…",
                    })}
                  </span>
                  <span className="progress-meta">
                    {formatDuration(progress.elapsed_ms)} ·{" "}
                    {formatSpeed(progress.files_per_sec, locale)}
                  </span>
                </div>
                <div className="progress-sweep" />
                <div className="scan-progress-figures">
                  <span>
                    {t("scan.filesScanned", {
                      count: formatCount(progress.total_files, locale),
                    })}
                  </span>
                  <span>{formatBytes(progress.allocated, locale)}</span>
                  <span>
                    {t("scan.dirsScanned", {
                      count: formatCount(progress.dirs_visited, locale),
                    })}
                  </span>
                  {progress.errors > 0 ? (
                    <span className="warn">
                      {t("scan.errors", { count: progress.errors })}
                    </span>
                  ) : null}
                </div>
                {biggest ? (
                  <p className="scan-progress-find">
                    {t("scan.biggestSoFar", {
                      name: biggest.name,
                      size: formatBytes(biggest.allocated, locale),
                    })}
                  </p>
                ) : null}
              </div>
            ) : null}
            <div className="chart-stage-canvas">
              {hint.present ? (
                <p className={cn("chart-hint", hint.leaving && "is-leaving")}>
                  <span>{t("chart.hint")}</span>
                  <IconButton
                    type="button"
                    className="borderless"
                    size="sm"
                    label={t("chart.hintDismiss")}
                    onClick={() => {
                      setHintDismissed(true);
                      markSeen("dustbunny.chartHintSeen", "v1");
                    }}
                  >
                    <X size={13} />
                  </IconButton>
                </p>
              ) : null}
              {layout.isLoading ? (
                <div className="chart-loading">
                  <Spinner size={18} />
                  {t("chart.loading")}
                </div>
              ) : null}
              {layout.isError ? (
                <div className="chart-loading error">
                  <CircleAlert size={18} />
                  {t("errors.layout")}
                  <RetryAction
                    label={t("common.retry")}
                    onClick={() => layout.refetch()}
                  />
                </div>
              ) : null}
              {layout.data && focusDisplay ? (
                focusDisplay.children.length === 0 ? (
                  <div className="chart-empty">
                    <Eraser size={22} />
                    <h3>{t("chart.empty")}</h3>
                    <p>{t("inspector.noChildren")}</p>
                  </div>
                ) : chart === "sunburst" ? (
                  <SunburstCanvas
                    focus={chartFocus ?? focusDisplay}
                    metric={chartMetric}
                    centerCaption={centerCaption}
                    locale={locale}
                    theme={theme}
                    onFocus={focusChartNode}
                    onReveal={remote ? undefined : revealNode}
                    onUp={
                      hiddenFocus
                        ? () => setHiddenFocus(false)
                        : parentId === null
                          ? undefined
                          : () => setFocusId(parentId)
                    }
                    onGroup={(from) =>
                      setGroupReveal({ from, token: Date.now() })
                    }
                  />
                ) : (
                  <TreemapCanvas
                    focus={chartFocus ?? focusDisplay}
                    metric={chartMetric}
                    locale={locale}
                    theme={theme}
                    onFocus={focusChartNode}
                    onReveal={revealNode}
                  />
                )
              ) : null}
            </div>
            <footer className="chart-stage-totals">
              <Total
                label={
                  chartMetric === "logical"
                    ? t("chart.logical")
                    : remote
                      ? t("chart.size")
                      : t("chart.allocated")
                }
                value={formatBytes(metricBytes, locale)}
              />
              <Total
                label={t("inspector.files")}
                value={formatCount(data.totals.files, locale)}
              />
              <Total
                label={t("inspector.folders")}
                value={formatCount(data.totals.dirs, locale)}
              />
              {footerFigure ? (
                <div className="chart-stage-figures">
                  <span>{footerFigure.value}</span>
                  <small>{footerFigure.label}</small>
                </div>
              ) : null}
            </footer>
          </section>
          {focusDisplay ? (
            <>
              <SplitResizer
                width={inspectorWidth}
                label={t("inspector.resize")}
                onChange={setInspectorWidth}
                onReset={() => setInspectorWidth(340)}
                onResizeStart={() => setResizingInspector(true)}
                onResizeEnd={() => setResizingInspector(false)}
              />
              {hiddenFocus && hiddenSlice ? (
                <HiddenInspector
                  focus={hiddenSlice}
                  locale={locale}
                  onBack={() => setHiddenFocus(false)}
                />
              ) : (
                <Inspector
                  scanId={scanId}
                  focus={focusDisplay}
                  metric={chartMetric}
                  locale={locale}
                  onFocus={setFocusId}
                  onReveal={reveal}
                  hiddenSpace={
                    foldsHidden && hiddenSlice
                      ? {
                          bytes: hiddenSlice.allocated,
                          onOpen: () => setHiddenFocus(true),
                        }
                      : null
                  }
                  revealGroup={groupReveal}
                />
              )}
            </>
          ) : null}
        </div>
      </TabPanel>

      <TabPanel
        value="coverage"
        active={tab === "coverage"}
        className="scan-tabpanel"
      >
        <CoveragePanel
          scanId={scanId}
          locale={locale}
          scanning={Boolean(scanning)}
          remote={remote}
        />
      </TabPanel>

      <TabPanel
        value="history"
        active={tab === "history"}
        className="scan-tabpanel"
      >
        <HistoryPanel
          currentId={scanId}
          roots={data?.roots ?? []}
          locale={locale}
        />
      </TabPanel>

      <TabPanel
        value="cleanup"
        active={tab === "cleanup"}
        className="scan-tabpanel"
      >
        <CleanupPanel scanId={scanId} embedded />
      </TabPanel>
    </Page>
  );
}

function Total({
  label,
  value,
  tone,
}: {
  label: string;
  value: string;
  tone?: "ok" | "warn";
}) {
  return (
    <div className={cn("chart-total", tone && `tone-${tone}`)}>
      <span>{label}</span>
      <strong>{value}</strong>
    </div>
  );
}

function TabPanel({
  value,
  active,
  className,
  children,
}: {
  value: Tab;
  active: boolean;
  className: string;
  children: ReactNode;
}) {
  const panelRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!active) return;
    const panel = panelRef.current;
    if (panel) panel.scrollTop = 0;
  }, [active]);

  return (
    <div
      ref={panelRef}
      id={`scan-panel-${value}`}
      role="tabpanel"
      aria-labelledby={`scan-tab-${value}`}
      className={active ? className : undefined}
      tabIndex={active ? 0 : undefined}
      hidden={!active}
    >
      {active ? children : null}
    </div>
  );
}

/** The rows behind the hidden-space slice: named, sized, and not openable. */
function HiddenInspector({
  focus,
  locale,
  onBack,
}: {
  focus: LayoutNode;
  locale: string;
  onBack: () => void;
}) {
  const { t } = useTranslation();
  return (
    <aside
      className="inspector hidden-inspector"
      aria-label={t("coverage.hiddenTitle")}
    >
      <div className="inspector-toolbar">
        <h3>{t("coverage.hiddenTitle")}</h3>
        <span className="section-count">
          {formatBytes(focus.allocated, locale)}
        </span>
      </div>
      <div className="hidden-inspector-body">
        <p className="coverage-copy">{t("coverage.hiddenHint")}</p>
        <dl className="hidden-breakdown">
          {focus.children.map((row) => (
            <div key={row.id}>
              <dt>
                <span className="hidden-dot" aria-hidden="true" />
                {row.name}
              </dt>
              <dd>{formatBytes(row.allocated, locale)}</dd>
            </div>
          ))}
        </dl>
        <Button type="button" onClick={onBack} variant="subtle" size="sm">
          {t("chart.backToParent")}
        </Button>
      </div>
    </aside>
  );
}
