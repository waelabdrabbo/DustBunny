import {
  useEffect,
  useMemo,
  useState,
  type CSSProperties,
  type ReactNode,
} from "react";
import { keepPreviousData, useMutation, useQuery } from "@tanstack/react-query";
import {
  ArrowLeft,
  ArrowUpRight,
  CircleAlert,
  FolderOpen,
  MoreHorizontal,
  Pause,
  Play,
  RefreshCw,
  Search,
  Sparkles,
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

  useEffect(() => {
    setFocusId(null);
    setGroupReveal(null);
    setTab("results");
  }, [scanId]);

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

  useEffect(() => {
    document
      .querySelector(".scan-page .page-scroll")
      ?.scrollTo({ top: 0, left: 0 });
  }, [tab]);

  const scanning = data?.status === "scanning";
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
      if (isModalOpen()) return;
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
      <div className="page loading-page">
        <Spinner size={24} />
        <span>{t("common.loading")}</span>
      </div>
    );
  }

  if (summary.isError || !data) {
    return (
      <div className="page centered-state">
        <CircleAlert size={28} />
        <h1>{t("scan.notFound")}</h1>
        <p>{errorMessage(summary.error)}</p>
        <div className="state-actions">
          <Button type="button" onClick={() => navigate("/")} variant="primary">
            {t("scan.backHome")}
          </Button>
          <Button
            type="button"
            onClick={() => summary.refetch()}
            variant="ghost"
          >
            {t("common.retry")}
          </Button>
        </div>
      </div>
    );
  }

  const singleRoot = data.roots.length === 1 ? data.roots[0] : null;
  const volumeLabel = singleRoot?.is_volume_root
    ? volumeName(volumes.data, singleRoot.display_path)
    : undefined;
  const rootLabel = singleRoot
    ? volumeLabel || shortName(singleRoot.display_path)
    : t("scan.locations", { count: rootPaths.length });
  const rootPath = rootPaths.join(" · ");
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
  const onTabKeyDown = (event: React.KeyboardEvent<HTMLDivElement>) => {
    const rtl = document.documentElement.dir === "rtl";
    const current = tabs.indexOf(tab);
    let next = current;
    if (event.key === (rtl ? "ArrowLeft" : "ArrowRight")) {
      next = (current + 1) % tabs.length;
    } else if (event.key === (rtl ? "ArrowRight" : "ArrowLeft")) {
      next = (current - 1 + tabs.length) % tabs.length;
    } else if (event.key === "Home") {
      next = 0;
    } else if (event.key === "End") {
      next = tabs.length - 1;
    } else {
      return;
    }
    event.preventDefault();
    setTab(tabs[next]!);
    const tabButtons =
      event.currentTarget.querySelectorAll<HTMLElement>('[role="tab"]');
    tabButtons[next]?.focus();
  };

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
                {rootPath ? (
                  <Tooltip label={t("scan.root")} value={rootPath}>
                    <h1 className="display-title scan-head-title" dir="auto">
                      {rootLabel}
                    </h1>
                  </Tooltip>
                ) : (
                  <h1 className="display-title scan-head-title" dir="auto">
                    {rootLabel}
                  </h1>
                )}
                <div className="scan-head-status">
                  <span
                    className="scan-status"
                    data-tone={data.status}
                    title={recordOnly ? t("history.recordOnlyHint") : undefined}
                  >
                    <span className="status-dot" />
                    {headStatusLabel}
                  </span>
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
                    <span className="scan-live">
                      <button
                        type="button"
                        className="scan-live-button"
                        onClick={() => toggleLive.mutate(livePaused)}
                        disabled={scanning || toggleLive.isPending}
                        aria-label={
                          scanning
                            ? t("scan.livePending")
                            : livePaused
                              ? t("scan.resumeLive")
                              : t("scan.pauseLive")
                        }
                        title={
                          scanning
                            ? t("scan.livePending")
                            : livePaused
                              ? t("scan.resumeLive")
                              : t("scan.pauseLive")
                        }
                      >
                        {livePaused ? <Play size={11} /> : <Pause size={11} />}
                      </button>
                      {livePaused ? (
                        <span className="live-control-state">
                          {t("common.paused")}
                        </span>
                      ) : null}
                    </span>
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
                  disabled={rescan.isPending}
                  variant="primary"
                >
                  {rescan.isPending ? (
                    <Spinner size={14} />
                  ) : (
                    <RefreshCw size={14} />
                  )}
                  {remote ? t("connections.reconnectTitle") : t("scan.rescan")}
                </Button>
              ) : (
                <Button
                  type="button"
                  onClick={() => setTab("cleanup")}
                  variant="primary"
                >
                  <Sparkles size={14} aria-hidden="true" />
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
      <div
        className="scan-tabs"
        role="tablist"
        aria-label={t("scan.results")}
        onKeyDown={onTabKeyDown}
      >
        {tabs.map((value) => (
          <button
            key={value}
            id={`scan-tab-${value}`}
            role="tab"
            aria-selected={tab === value}
            aria-controls={`scan-panel-${value}`}
            tabIndex={tab === value ? 0 : -1}
            className={cn("scan-tab", tab === value && "is-active")}
            onClick={() => setTab(value)}
          >
            {t(`scan.${value}`)}
            {value === "coverage" && coverageIssues > 0 ? (
              <span className="tab-badge">{coverageIssues}</span>
            ) : null}
          </button>
        ))}
      </div>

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
                    title={rootPath}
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
                      title={ancestor.path}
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
                aria-label={t("search.inFolder")}
                title={t("search.inFolder")}
                variant="ghost"
                size="sm"
              >
                <Search size={14} aria-hidden="true" />
                {t("search.here")}
              </Button>
            ) : null}
            {hiddenFocus || parentId !== null ? (
              <IconButton
                type="button"
                onClick={() =>
                  hiddenFocus ? setHiddenFocus(false) : setFocusId(parentId!)
                }
                title={t("chart.backToParent")}
                label={t("chart.backToParent")}
              >
                <ArrowUpRight size={16} className="back-up-icon" />
              </IconButton>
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
                  <button
                    type="button"
                    className="chart-hint-close"
                    aria-label={t("chart.hintDismiss")}
                    onClick={() => {
                      setHintDismissed(true);
                      markSeen("dustbunny.chartHintSeen", "v1");
                    }}
                  >
                    <X size={12} />
                  </button>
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
                  <Button
                    type="button"
                    onClick={() => layout.refetch()}
                    variant="subtle"
                    size="sm"
                  >
                    {t("common.retry")}
                  </Button>
                </div>
              ) : null}
              {layout.data && focusDisplay ? (
                focusDisplay.children.length === 0 ? (
                  <div className="chart-empty">
                    <Sparkles size={22} />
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
  return (
    <div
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
