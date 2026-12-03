import {
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type ReactNode,
} from "react";
import { keepPreviousData, useMutation, useQuery } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { useNavigate, useParams, useSearchParams } from "react-router-dom";
import SunburstCanvas, {
  type ChartCarryDrop,
  type ChartCarryItem,
} from "@/charts/SunburstCanvas";
import TreemapCanvas from "@/charts/TreemapCanvas";
import { neutralFill, paletteFor } from "@/charts/colors";
import {
  buildDominantTypeIndex,
  buildReclaimableIndex,
  lensFill,
  lensLegend,
} from "@/charts/lenses";
import {
  buildExtensionGroupLayoutNode,
  buildFilteredRowsNode,
  buildGroupLayoutNode,
  groupPageLimit,
  type MoreGroupFrame,
} from "@/lib/moreGroup";
import {
  ArrowLeftIcon,
  ArrowUpRightIcon,
  ArrowsClockwiseIcon,
  CameraIcon,
  DotsThreeIcon,
  DownloadSimpleIcon,
  FileIcon,
  FolderIcon,
  FolderOpenIcon,
  MagnifyingGlassIcon,
  ShieldIcon,
  SlidersHorizontalIcon,
  XIcon,
} from "@phosphor-icons/react";
import { api, isTauri } from "@/lib/api";
import { scanShare, useSteadyShare } from "@/lib/progress";
import { filterLayoutTree } from "@/lib/chartFilter";
import { layoutQueryKey, type LayoutGroupBy } from "@/lib/layoutQuery";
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
import {
  buildHiddenNode,
  HIDDEN_NODE_ID,
  hiddenKindLabelKey,
} from "@/lib/hidden";
import { liveState } from "@/lib/live";
import { hasSeen, markSeen } from "@/lib/seen";
import { volumeName } from "@/lib/volumes";
import { registerCommand } from "@/lib/commands";
import { useScanActions } from "@/lib/scan-actions";
import { useScanViews } from "@/lib/scan-view";
import { useAppStore } from "@/lib/store";
import { useFeedbackState } from "@/lib/feedback";
import { scanFailureKey } from "@/lib/scanFailure";
import SectionFeedback from "@/components/SectionFeedback";
import { usePresence } from "@/lib/usePresence";
import { useRevealLabel } from "@/lib/useNativeLabels";
import * as DropdownMenu from "@radix-ui/react-dropdown-menu";
import * as Popover from "@radix-ui/react-popover";
import { useResolvedTheme } from "@/lib/useResolvedTheme";
import { isEditableTarget, isModalOpen, matchesModifier } from "@/lib/platform";
import type { ChartLens, ChartMetric, LayoutNode } from "@/lib/types";
import CoveragePanel from "./CoveragePanel";
import ExtensionsPanel from "./ExtensionsPanel";
import HistoryPanel from "./HistoryPanel";
import Inspector, { type InspectorFilterState } from "./Inspector";
import ScanListView, { ListSortSelect } from "./ScanListView";
import { useFilterMatches, useListSort } from "./listItems";
import SearchField from "@/components/SearchField";
import ProgressBar from "@/components/ProgressBar";
import SplitResizer from "@/components/SplitResizer";
import Select from "@/components/Select";
import Switch from "@/components/Switch";
import Tooltip from "@/components/Tooltip";
import { MenuEntries, type ContextMenuEntry } from "@/components/ContextMenu";
import CleanupPanel from "@/features/cleanup/CleanupPanel";
import { useRemoteScan } from "@/features/connections/useRemoteScan";
import { isReadOnlyVolumeSummary, isRemoteSummary } from "@/lib/remote";
import Page from "@/app/Page";
import EmptyState from "@/components/EmptyState";
import ExportDialog from "@/components/ExportDialog";
import PageHeader from "@/components/PageHeader";
import Tabs from "@/components/Tabs";
import Toolbar from "@/components/Toolbar";
import "./scan.css";

import BrandIllustration from "@/components/BrandIllustration";
import Button from "@/components/Button";
import IconButton from "@/components/IconButton";
import Tag from "@/components/Tag";
import Spinner from "@/components/Spinner";
import SegmentedControl from "@/components/SegmentedControl";
import Chip from "@/components/Chip";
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
  const chartLens = useAppStore((state) => state.chartLens);
  const setChartLens = useAppStore((state) => state.setChartLens);
  const chartDepth = useAppStore((state) => state.chartDepth);
  const setChartDepth = useAppStore((state) => state.setChartDepth);
  const maxChildren = useAppStore((state) => state.chartMaxChildren);
  const chartMetric = useAppStore((state) => state.chartMetric);
  const setChartMetric = useAppStore((state) => state.setChartMetric);
  const feedback = useFeedbackState();
  const liveSwitchId = useId();
  const lensId = useId();
  const depthId = useId();
  const metricId = useId();
  const platform = useAppStore((state) => state.platform);
  const [tab, setTab] = useState<Tab>("results");
  const [viewMode, setViewMode] = useState<
    "sunburst" | "treemap" | "table" | "columns"
  >(chart);
  const listSort = useListSort();
  const [chartFilterExpr, setChartFilterExpr] = useState("");
  const [panelFilter, setPanelFilter] = useState<InspectorFilterState>({
    text: "",
    rows: [],
    remainder: null,
  });
  const handlePanelFilter = useCallback(
    (filter: InspectorFilterState) => setPanelFilter(filter),
    [],
  );
  const handlePanelFilterText = useCallback(
    (text: string) => setPanelFilter({ text, rows: [], remainder: null }),
    [],
  );
  const [hintDismissed, setHintDismissed] = useState(false);
  const [focusId, setFocusId] = useState<number | null>(null);
  const [hiddenFocus, setHiddenFocus] = useState(false);
  const [groupStack, setGroupStack] = useState<MoreGroupFrame[]>([]);
  const [hoveredNodeId, setHoveredNodeId] = useState<number | null>(null);
  const [selectedIds, setSelectedIds] = useState<number[]>([]);
  const [rightPane, setRightPane] = useState<"items" | "types">("items");
  const [activeExt, setActiveExt] = useState<string | null>(null);
  const [exportOpen, setExportOpen] = useState(false);
  const [chartSelection, setChartSelection] = useState<{
    id: number | null;
    token: number;
  } | null>(null);
  const [chartCarry, setChartCarry] = useState<ChartCarryItem | null>(null);
  const [chartOverTray, setChartOverTray] = useState(false);
  const [chartDrop, setChartDrop] = useState<
    (ChartCarryDrop & { token: number }) | null
  >(null);
  const [trayHost, setTrayHost] = useState<HTMLDivElement | null>(null);
  const [fitCount, setFitCount] = useState<number | null>(null);
  const [nowSec] = useState(() => Math.floor(Date.now() / 1000));
  const chartGhostRef = useRef<HTMLDivElement>(null);
  const chartPointRef = useRef({ x: 0, y: 0 });
  const chartOverTrayRef = useRef(false);
  const effectiveMaxChildren = fitCount ?? maxChildren;
  const handleChartSelect = useCallback((id: number | null) => {
    setChartSelection({ id, token: Date.now() });
    setSelectedIds(id === null ? [] : [id]);
  }, []);
  const selectedIdSet = useMemo(() => new Set(selectedIds), [selectedIds]);

  useLayoutEffect(() => {
    const ghost = chartGhostRef.current;
    if (!ghost) return;
    ghost.style.left = `${chartPointRef.current.x}px`;
    ghost.style.top = `${chartPointRef.current.y}px`;
  }, [chartCarry]);

  const handleChartCarryStart = useCallback(
    (item: ChartCarryItem, x: number, y: number) => {
      chartPointRef.current = { x, y };
      chartOverTrayRef.current = false;
      setChartOverTray(false);
      setChartCarry(item);
    },
    [],
  );

  const handleChartCarryPoint = useCallback(
    (x: number, y: number) => {
      chartPointRef.current = { x, y };
      const ghost = chartGhostRef.current;
      if (ghost) {
        ghost.style.left = `${x}px`;
        ghost.style.top = `${y}px`;
      }
      const box = trayHost?.getBoundingClientRect();
      const over = Boolean(
        box &&
        x >= box.left &&
        x <= box.right &&
        y >= box.top &&
        y <= box.bottom,
      );
      if (over !== chartOverTrayRef.current) {
        chartOverTrayRef.current = over;
        setChartOverTray(over);
      }
    },
    [trayHost],
  );

  const handleChartCarryEnd = useCallback((drop: ChartCarryDrop | null) => {
    chartOverTrayRef.current = false;
    setChartOverTray(false);
    setChartCarry(null);
    if (drop) setChartDrop({ ...drop, token: Date.now() });
  }, []);
  const [searchParams, setSearchParams] = useSearchParams();
  const revealLabel = useRevealLabel();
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
    setGroupStack([]);
    setActiveExt(null);
    setRightPane("items");
    setTab(view?.tab === "cleanup" ? "cleanup" : "results");
  }, [scanId]);

  useEffect(() => {
    if (!scanId) return;
    rememberView(scanId, { focusId, tab });
  }, [scanId, focusId, tab, rememberView]);

  useEffect(() => {
    setViewMode(chart);
  }, [chart]);

  useEffect(() => {
    setGroupStack([]);
    setHoveredNodeId(null);
    setSelectedIds([]);
    setChartSelection(null);
  }, [focusId, chartMetric]);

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
      if (data.status === "scanning") return isTauri() ? 5000 : 1200;
      if (data.live.enabled && data.live.state === "pending") return 1500;
      return false;
    },
  });

  const volumes = useQuery({
    queryKey: ["volumes"],
    queryFn: api.volumes,
    enabled: isTauri(),
    staleTime: 5 * 60_000,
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
            : t(hiddenKindLabelKey(row.kind)),
        bytes: row.bytes,
        kind: row.kind,
      })),
    );
  }, [coverageReport.data, chartMetric, t]);

  const listView = viewMode === "table" || viewMode === "columns";
  const layoutGroupBy: LayoutGroupBy =
    rightPane === "types" && activeExt === null && !listView
      ? "extension"
      : null;

  const layout = useQuery({
    queryKey: layoutQueryKey(
      scanId,
      focusId,
      chartDepth,
      effectiveMaxChildren,
      chartMetric,
      activeExt,
      layoutGroupBy,
    ),
    queryFn: () =>
      api.scanLayout(
        scanId!,
        focusId,
        chartDepth,
        effectiveMaxChildren,
        chartMetric,
        activeExt,
        layoutGroupBy,
      ),
    enabled: Boolean(scanId),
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
  const liveEnabled =
    !remote && Boolean(live?.enabled) && data?.status === "complete";
  const hasScan = Boolean(data);

  const remoteScan = useRemoteScan();
  const rescan = useMutation({
    mutationFn: () => api.startScan({ roots: rootPaths, save: true }),
    onSuccess: (next) => navigate(`/scan/${next.id}`),
    onError: (error) =>
      feedback.notify({
        tone: "error",
        title: t("errors.scanStart"),
        message: errorMessage(error),
      }),
  });

  const rescanPrivileged = useMutation({
    mutationFn: () =>
      api.startScan({ roots: rootPaths, save: true, privileged: true }),
    onSuccess: (next) => navigate(`/scan/${next.id}`),
    onError: (error) =>
      feedback.notify({
        tone: "error",
        title: t("errors.scanStart"),
        message: errorMessage(error),
      }),
  });

  const cancel = useMutation({
    mutationFn: () => api.scanCancel(scanId!),
  });

  const toggleLive = useMutation({
    mutationFn: (enabled: boolean) => api.scanSetLive(scanId!, enabled),
    onSuccess: () => {
      summary.refetch();
    },
    onError: (error) =>
      feedback.notify({
        tone: "error",
        title: t("errors.generic"),
        message: errorMessage(error),
      }),
  });

  const scanning = data?.status === "scanning";
  const publishChart = useScanActions((state) => state.setChart);
  const liveAvailable = hasScan && !scanning && liveEnabled;

  useEffect(() => {
    publishChart(hasScan, liveAvailable);
    return () => publishChart(false, false);
  }, [hasScan, liveAvailable, publishChart]);

  const toggleLiveMutate = toggleLive.mutate;

  useEffect(() => {
    const disposers = [
      registerCommand("sunburst", () => {
        setChart("sunburst");
        setViewMode("sunburst");
        setTab("results");
      }),
      registerCommand("treemap", () => {
        setChart("treemap");
        setViewMode("treemap");
        setTab("results");
      }),
      registerCommand("live", () => {
        if (liveAvailable) toggleLiveMutate(livePaused);
      }),
    ];
    return () => disposers.forEach((dispose) => dispose());
  }, [liveAvailable, livePaused, setChart, toggleLiveMutate]);
  const progress = data?.progress;
  const focus = layout.data?.focus;
  const biggest = layout.data?.focus.children?.[0] ?? null;
  const ancestors = layout.data?.ancestors ?? [];
  const activeGroup = groupStack[groupStack.length - 1] ?? null;
  const activeGroupLimit = activeGroup
    ? groupPageLimit(activeGroup.count, effectiveMaxChildren)
    : effectiveMaxChildren;
  const metricSortKey = chartMetric === "logical" ? "size" : "allocated";
  const groupChildren = useQuery({
    queryKey: [
      "children",
      scanId,
      focus?.id ?? 0,
      metricSortKey,
      activeGroup?.offset ?? 0,
      activeGroupLimit,
    ],
    queryFn: () =>
      api.scanChildren(
        scanId!,
        focus!.id,
        metricSortKey,
        activeGroup!.offset,
        activeGroupLimit,
      ),
    enabled: Boolean(scanId && focus && activeGroup && rightPane === "items"),
    placeholderData: keepPreviousData,
    staleTime: 3_000,
  });
  const extGroupEntries = useQuery({
    queryKey: [
      "extensions",
      scanId,
      focusId,
      chartMetric,
      layout.data?.revision ?? 0,
    ],
    queryFn: () => api.scanExtensions(scanId!, focusId, chartMetric, 500),
    enabled: Boolean(
      scanId && activeGroup && rightPane === "types" && activeExt === null,
    ),
    placeholderData: keepPreviousData,
    staleTime: 3_000,
  });
  const groupLayout = useMemo(() => {
    if (!activeGroup) return null;
    if (rightPane === "types" && activeExt === null) {
      const entries = extGroupEntries.data?.entries ?? [];
      const slice = entries.slice(
        activeGroup.offset,
        activeGroup.offset + activeGroupLimit,
      );
      return buildExtensionGroupLayoutNode(
        activeGroup,
        slice,
        entries.length,
        t("chart.otherShort", { count: activeGroup.count }),
        chartMetric,
        t("extensions.noExtension"),
      );
    }
    return buildGroupLayoutNode(
      activeGroup,
      groupChildren.data?.rows ?? [],
      groupChildren.data?.total ?? 0,
      t("chart.otherShort", { count: activeGroup.count }),
      chartMetric,
    );
  }, [
    activeExt,
    activeGroup,
    activeGroupLimit,
    chartMetric,
    extGroupEntries.data?.entries,
    groupChildren.data?.rows,
    groupChildren.data?.total,
    rightPane,
    t,
  ]);
  const activeFocusForPalette = groupLayout ?? focus;

  const reclaimableIds = useMemo(
    () => new Set((cleanup.data?.items ?? []).map((item) => item.node_id)),
    [cleanup.data?.items],
  );
  const activeLens: ChartLens =
    (remote || readOnlyVolume) && chartLens === "reclaimable"
      ? "structure"
      : chartLens;
  const legendItems = useMemo(
    () => lensLegend(activeLens, theme),
    [activeLens, theme],
  );
  const swatchById = useMemo(() => {
    const map = new Map<number, string>();
    const children = activeFocusForPalette?.children;
    if (!children?.length) return map;
    const palette = paletteFor(theme, children.length);
    const reclaimableIndex = buildReclaimableIndex(
      activeFocusForPalette,
      reclaimableIds,
    );
    const dominantTypes =
      activeLens === "type"
        ? buildDominantTypeIndex(activeFocusForPalette)
        : undefined;
    const walk = (node: LayoutNode, branch: number, level: number) => {
      if (node.is_other || node.id < 0) return;
      map.set(
        node.id,
        lensFill(
          node,
          activeLens,
          branch,
          level,
          palette,
          theme,
          reclaimableIndex,
          nowSec,
          dominantTypes,
        ),
      );
      for (const child of node.children ?? []) {
        walk(child, branch, level + 1);
      }
    };
    children.forEach((child, index) => walk(child, index, 0));
    return map;
  }, [activeFocusForPalette, activeLens, nowSec, reclaimableIds, theme]);
  const heavyFinds = useMemo(
    () =>
      (layout.data?.focus.children ?? [])
        .filter(
          (child) => !child.is_other && child.id >= 0 && child.allocated > 0,
        )
        .slice(0, 4),
    [layout.data?.focus.children],
  );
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
      feedback.notify({
        tone: "error",
        title: t("errors.generic"),
        message: errorMessage(error),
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
            feedback.notifySection("scan.copy-path", {
              tone: "success",
              title: t("common.pathCopied"),
              message: shortName(focus.name) || t("inspector.allLocations"),
            }),
          )
          .catch((err) =>
            feedback.notify({
              tone: "error",
              title: t("errors.generic"),
              message: errorMessage(err),
            }),
          );
        return;
      }
      if (typing || event.metaKey || event.ctrlKey || event.altKey) {
        return;
      }
      if (event.key.toLowerCase() === "s") {
        setChart("sunburst");
        setViewMode("sunburst");
        setTab("results");
      } else if (event.key.toLowerCase() === "t") {
        setChart("treemap");
        setViewMode("treemap");
        setTab("results");
      } else if (
        event.key.toLowerCase() === "l" &&
        hasScan &&
        !scanning &&
        liveEnabled
      ) {
        event.preventDefault();
        toggleLiveMutate(livePaused);
      } else if (event.key === "Backspace") {
        event.preventDefault();
        if (hiddenFocus) setHiddenFocus(false);
        else if (groupStack.length > 0)
          setGroupStack((stack) => stack.slice(0, -1));
        else if (activeExt !== null) setActiveExt(null);
        else setFocusId(parentId);
      }
    };
    window.addEventListener("keydown", handler);
    return () => window.removeEventListener("keydown", handler);
  }, [
    activeExt,
    focus,
    groupStack.length,
    hiddenFocus,
    parentId,
    platform,
    scanId,
    scanning,
    setChart,
    hasScan,
    feedback,
    liveEnabled,
    livePaused,
    t,
    toggleLiveMutate,
  ]);

  const reveal = async (path: string) => {
    try {
      await api.revealPath(path);
    } catch (error) {
      feedback.notify({
        tone: "error",
        title: t("errors.pathMissing"),
        message: errorMessage(error),
      });
    }
  };

  const singleRoot = data && data.roots.length === 1 ? data.roots[0] : null;
  const volumeLabel = singleRoot?.is_volume_root
    ? volumeName(volumes.data, singleRoot.display_path)
    : undefined;
  const volumeUsedBytes = useMemo(() => {
    if (!singleRoot?.is_volume_root) return null;
    const volume = volumes.data?.find(
      (entry) =>
        entry.id === singleRoot.volume_id ||
        entry.mount === singleRoot.display_path,
    );
    return volume && volume.used_bytes > 0 ? volume.used_bytes : null;
  }, [singleRoot, volumes.data]);
  const scannedShare = useSteadyShare(
    scanShare(progress, volumeUsedBytes),
    scanId,
  );
  const focusDisplay = useMemo(() => {
    if (!focus) return focus;
    let next =
      volumeLabel && ancestors.length === 0
        ? { ...focus, name: volumeLabel }
        : focus;
    if (next.children.some((child) => child.ext_group === "")) {
      next = {
        ...next,
        children: next.children.map((child) =>
          child.ext_group === ""
            ? { ...child, name: t("extensions.noExtension") }
            : child,
        ),
      };
    }
    return next;
  }, [focus, volumeLabel, ancestors.length, t]);
  const { extGroupById, extIdByExt } = useMemo(() => {
    const byId = new Map<number, string>();
    const byExt = new Map<string, number>();
    const source = activeGroup && groupLayout ? groupLayout : focusDisplay;
    for (const child of source?.children ?? []) {
      if (child.ext_group !== undefined) {
        byId.set(child.id, child.ext_group);
        byExt.set(child.ext_group, child.id);
      }
    }
    return { extGroupById: byId, extIdByExt: byExt };
  }, [activeGroup, focusDisplay, groupLayout]);
  const foldsHidden =
    rightPane === "items" &&
    Boolean(hiddenSlice) &&
    !hiddenFocus &&
    groupStack.length === 0 &&
    ancestors.length === 0 &&
    Boolean(focusDisplay);
  const chartFocus = useMemo(
    () =>
      hiddenFocus && hiddenSlice
        ? hiddenSlice
        : activeGroup && groupLayout
          ? groupLayout
          : foldsHidden && hiddenSlice && focusDisplay
            ? {
                ...focusDisplay,
                size: focusDisplay.size + hiddenSlice.size,
                allocated: focusDisplay.allocated + hiddenSlice.allocated,
                children: [...focusDisplay.children, hiddenSlice],
              }
            : focusDisplay,
    [
      hiddenFocus,
      hiddenSlice,
      activeGroup,
      groupLayout,
      foldsHidden,
      focusDisplay,
    ],
  );
  const activeChartFilter = listView ? chartFilterExpr : panelFilter.text;
  const filteredChart = useMemo(() => {
    const base = chartFocus ?? focusDisplay;
    if (!base) return null;
    return filterLayoutTree(base, activeChartFilter, chartMetric, nowSec);
  }, [chartFocus, focusDisplay, activeChartFilter, chartMetric, nowSec]);
  const filteredRowsNode = useMemo(() => {
    if (listView || rightPane !== "items" || hiddenFocus) return null;
    if (groupStack.length > 0) return null;
    if (activeChartFilter.trim() === "" || !focusDisplay) return null;
    if (!panelFilter.remainder && panelFilter.rows.length === 0) return null;
    const base = filteredChart?.node ?? focusDisplay;
    return buildFilteredRowsNode(base, panelFilter.rows, panelFilter.remainder);
  }, [
    listView,
    rightPane,
    hiddenFocus,
    groupStack.length,
    activeChartFilter,
    focusDisplay,
    panelFilter,
    filteredChart,
  ]);
  const displayChartNode =
    filteredRowsNode ?? filteredChart?.node ?? chartFocus ?? focusDisplay;
  const listMatches = useFilterMatches(
    scanId ?? "",
    (chartFocus ?? focusDisplay)?.id ?? null,
    chartFilterExpr,
    chartMetric,
    listView && groupStack.length === 0 && !hiddenFocus,
  );

  if (!scanId) return null;

  const revealNode = async (id: number) => {
    try {
      const node = await api.scanNode(scanId, id);
      await reveal(node.path);
    } catch (error) {
      feedback.notify({
        tone: "error",
        title: t("errors.pathMissing"),
        message: errorMessage(error),
      });
    }
  };

  if (summary.isLoading) {
    return (
      <Page
        mode="fill"
        className="scan-page"
        header={<header className="scan-head" />}
      >
        <span className="sr-only" role="status">
          {t("common.loading")}
        </span>
      </Page>
    );
  }

  if (summary.isError || !data) {
    return (
      <Page header={<PageHeader title={t("nav.scan")} />}>
        <EmptyState
          size="large"
          level={2}
          illustration={<BrandIllustration kind="error" />}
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

  const rootLabel = singleRoot
    ? volumeLabel || shortName(singleRoot.display_path)
    : t("scan.locations", { count: rootPaths.length });
  const primaryRoot = rootPaths[0] ?? "";
  const focusLabel = shortName(focusDisplay?.name ?? "") || rootLabel;
  const activeOther =
    !hiddenFocus && chartFocus
      ? (chartFocus.children.find((child) => child.is_other) ?? null)
      : null;
  const openMoreGroup = () => {
    if (!activeOther || !focusDisplay) return;
    const nextOffset = activeGroup
      ? activeGroup.offset +
        (groupLayout
          ? groupLayout.children.filter(
              (child) => !child.is_other && child.id >= 0,
            ).length
          : activeGroupLimit)
      : focusDisplay.children.filter(
          (child) => !child.is_other && child.id >= 0,
        ).length;
    setHoveredNodeId(null);
    setGroupStack((stack) => [
      ...stack,
      {
        offset: nextOffset,
        count: activeOther.other_count,
        allocated: activeOther.allocated,
        size: activeOther.size,
      },
    ]);
  };
  const activeExtLabel =
    activeExt === null
      ? null
      : activeExt
        ? `.${activeExt}`
        : t("extensions.noExtension");
  const stepUp = () => {
    if (hiddenFocus) setHiddenFocus(false);
    else if (groupStack.length > 0)
      setGroupStack((stack) => stack.slice(0, -1));
    else if (activeExt !== null) setActiveExt(null);
    else if (parentId !== null) setFocusId(parentId);
  };
  const canStepUp =
    hiddenFocus ||
    groupStack.length > 0 ||
    activeExt !== null ||
    parentId !== null;
  const centerCaption =
    activeExtLabel ??
    (rightPane === "types"
      ? t("extensions.title")
      : foldsHidden
        ? t("chart.inUse")
        : undefined);
  const focusChartNode = (id: number) => {
    if (id === HIDDEN_NODE_ID) {
      setGroupStack([]);
      setHiddenFocus(true);
      return;
    }
    const extGroup = extGroupById.get(id);
    if (extGroup !== undefined) {
      setGroupStack([]);
      setHoveredNodeId(null);
      setActiveExt(extGroup);
      return;
    }
    setGroupStack([]);
    setFocusId(id);
  };
  const inspectorHidden = listView && !hiddenFocus;
  const statusLabel = t(`scan.${data.status}`);
  const coverage = data.coverage_summary;
  const atVolumeRoot = !hiddenFocus && ancestors.length === 0;
  // The strip describes the chart it sits under, so it follows the size metric.
  const metricBytes =
    chartMetric === "logical" ? data.totals.logical : data.totals.allocated;
  const focusBytes =
    chartMetric === "logical"
      ? (focusDisplay?.size ?? 0)
      : (focusDisplay?.allocated ?? 0);
  const footerFigure =
    hiddenFocus || atVolumeRoot
      ? null
      : {
          value: formatPercent(percentOf(focusBytes, metricBytes), locale),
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
      icon: <FolderOpenIcon size={15} />,
      onSelect: () => void reveal(primaryRoot),
      disabled: !primaryRoot || remote,
    },
    {
      label: remote ? t("connections.reconnectTitle") : t("scan.rescan"),
      icon: <ArrowsClockwiseIcon size={15} />,
      onSelect: rescanAction,
      disabled: scanning || rescan.isPending,
    },
    ...(!remote
      ? [
          {
            label: t("scan.rescanPrivileged"),
            icon: <ShieldIcon size={15} />,
            onSelect: () => rescanPrivileged.mutate(),
            disabled:
              scanning || rescanPrivileged.isPending || rootPaths.length === 0,
          },
        ]
      : []),
    {
      label: t("export.menuAction"),
      icon: <DownloadSimpleIcon size={15} />,
      onSelect: () => setExportOpen(true),
      disabled: scanning || data.status !== "complete",
    },
  ];
  const outcome: "failed" | "canceled" | null =
    data.status === "failed"
      ? "failed"
      : data.status === "canceled"
        ? "canceled"
        : null;
  const outcomeEmpty =
    outcome !== null &&
    !filteredChart?.active &&
    Boolean(
      layout.data &&
      displayChartNode &&
      (listMatches.rows
        ? listMatches.rows.length === 0
        : displayChartNode.children.length === 0),
    );
  const liveKey = live ? liveState(live, true) : "off";
  const liveWord =
    !liveEnabled || scanning
      ? null
      : liveKey === "watching"
        ? t("history.live")
        : liveKey === "degraded"
          ? t("scan.liveDegraded")
          : liveKey === "paused"
            ? t("scan.livePausedStatus")
            : liveKey === "out_of_sync"
              ? t("scan.outOfSync")
              : null;

  type BreadcrumbEntry = {
    key: string;
    label: string;
    dir: "auto" | "ltr";
    current?: boolean;
    onClick?: () => void;
  };
  const crumbs: BreadcrumbEntry[] = hiddenFocus
    ? [
        {
          key: "root",
          label: rootLabel,
          dir: "auto",
          onClick: () => setHiddenFocus(false),
        },
        {
          key: "hidden",
          label: t("coverage.hiddenTitle"),
          dir: "auto",
          current: true,
        },
      ]
    : [
        ...ancestors.map((ancestor) => ({
          key: `ancestor-${ancestor.id}`,
          label:
            volumeName(volumes.data, ancestor.path) ?? shortName(ancestor.name),
          dir: "auto" as const,
          onClick: () => setFocusId(ancestor.id),
        })),
        {
          key: "focus",
          label: focusLabel,
          dir: "auto" as const,
          current: groupStack.length === 0 && activeExt === null,
          onClick: () => {
            setGroupStack([]);
            setActiveExt(null);
            setFocusId(focus?.id ?? null);
          },
        },
        ...(activeExtLabel !== null
          ? [
              {
                key: "ext",
                label: activeExtLabel,
                dir: "ltr" as const,
                current: groupStack.length === 0,
                onClick: () => setGroupStack([]),
              },
            ]
          : []),
        ...groupStack.map((frame, index) => ({
          key: `group-${frame.offset}`,
          label: t("chart.otherShort", { count: frame.count }),
          dir: "auto" as const,
          current: index === groupStack.length - 1,
          onClick: () => setGroupStack((stack) => stack.slice(0, index + 1)),
        })),
      ];
  const collapsedCrumbs = crumbs.length > 3 ? crumbs.slice(1, -1) : [];
  const headCrumb = crumbs[0];
  const tailCrumb = crumbs[crumbs.length - 1];
  const hasCustomDisplay =
    chartMetric !== "allocated" ||
    (!listView && (activeLens !== "structure" || chartDepth !== 4));
  const renderCrumb = (entry: BreadcrumbEntry, trailingSep: boolean) => (
    <span
      className={cn("crumb-wrap", entry.current && "is-current")}
      key={entry.key}
    >
      <Tooltip value={entry.label}>
        <button
          type="button"
          className={cn("crumb", entry.current && "current")}
          onClick={entry.onClick}
          dir={entry.dir}
        >
          {entry.label}
        </button>
      </Tooltip>
      {entry.current ? (
        <SectionFeedback anchor="scan.copy-path" calloutPlacement="center" />
      ) : null}
      {trailingSep ? <span className="crumb-sep">/</span> : null}
    </span>
  );
  return (
    <Page
      feedback={feedback}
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
                <ArrowLeftIcon size={17} className="rtl-flip" />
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
                  {liveWord ? (
                    <span className="scan-live-state" data-state={liveKey}>
                      {liveKey === "watching" ? (
                        <span className="status-dot" aria-hidden="true" />
                      ) : null}
                      {liveWord}
                    </span>
                  ) : null}
                  {data.live.updated_at && !scanning ? (
                    <span className="scan-updated">
                      {t("scan.lastUpdated", {
                        time: formatRelative(data.live.updated_at, locale),
                      })}
                    </span>
                  ) : null}
                  {scanning && progress && tab !== "results" ? (
                    <span className="scan-updated">
                      {t("scan.filesScanned", {
                        count: progress.total_files,
                        formatted: formatCount(progress.total_files, locale),
                      })}
                    </span>
                  ) : null}
                </div>
              </div>
            </div>
            <div className="scan-head-actions">
              {liveEnabled && !scanning ? (
                <Tooltip hint={t("scan.liveUpdatesHint")}>
                  <span className="scan-live-switch">
                    <label htmlFor={liveSwitchId}>
                      {t("scan.liveUpdates")}
                    </label>
                    <Switch
                      id={liveSwitchId}
                      checked={!livePaused}
                      disabled={toggleLive.isPending}
                      onCheckedChange={(checked) => toggleLive.mutate(checked)}
                    />
                  </span>
                </Tooltip>
              ) : null}
              {scanning ? (
                <Button
                  type="button"
                  onClick={() => cancel.mutate()}
                  disabled={cancel.isPending}
                  variant="danger-ghost"
                >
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
                >
                  {remote ? t("connections.reconnectTitle") : t("scan.rescan")}
                </Button>
              ) : tab === "cleanup" ? null : (
                <Button
                  type="button"
                  onClick={() => setTab("cleanup")}
                  variant="primary"
                >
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
                    <DotsThreeIcon size={16} />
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
          <div className="explorer-path">
            {canStepUp ? (
              <IconButton
                type="button"
                onClick={stepUp}
                label={t("chart.backToParent")}
              >
                <ArrowUpRightIcon className="back-up-icon" />
              </IconButton>
            ) : null}
            <nav className="breadcrumb" aria-label={t("scan.scope")}>
              {collapsedCrumbs.length > 0 && headCrumb && tailCrumb ? (
                <>
                  {renderCrumb(headCrumb, true)}
                  <span className="crumb-wrap is-ellipsis">
                    <DropdownMenu.Root>
                      <DropdownMenu.Trigger asChild>
                        <IconButton
                          type="button"
                          size="sm"
                          className="crumb-ellipsis"
                          label={t("chart.hiddenCrumbs")}
                        >
                          <DotsThreeIcon aria-hidden="true" />
                        </IconButton>
                      </DropdownMenu.Trigger>
                      <DropdownMenu.Portal>
                        <DropdownMenu.Content
                          className="menu-content crumb-menu"
                          align="start"
                          sideOffset={6}
                        >
                          {collapsedCrumbs.map((entry) => (
                            <DropdownMenu.Item
                              key={entry.key}
                              className="menu-item"
                              onSelect={() => entry.onClick?.()}
                              dir={entry.dir}
                            >
                              {entry.label}
                            </DropdownMenu.Item>
                          ))}
                        </DropdownMenu.Content>
                      </DropdownMenu.Portal>
                    </DropdownMenu.Root>
                    <span className="crumb-sep">/</span>
                  </span>
                  {renderCrumb(tailCrumb, false)}
                </>
              ) : (
                crumbs.map((entry, index) =>
                  renderCrumb(entry, index < crumbs.length - 1),
                )
              )}
            </nav>
          </div>
          <div className="explorer-controls">
            {focus && !hiddenFocus ? (
              <IconButton
                type="button"
                onClick={() => void searchHere()}
                size="sm"
                label={t("search.here")}
              >
                <MagnifyingGlassIcon aria-hidden="true" />
              </IconButton>
            ) : null}
            {!listView &&
            layout.data &&
            focusDisplay &&
            focusDisplay.children.length > 0 ? (
              <IconButton
                type="button"
                label={t("chart.exportPng")}
                onClick={() => {
                  const stage = document.querySelector(".chart-stage");
                  const source = stage?.querySelector("canvas");
                  if (!source) return;
                  const out = document.createElement("canvas");
                  out.width = source.width;
                  out.height = source.height;
                  const ctx = out.getContext("2d");
                  if (!ctx) return;
                  const bg =
                    getComputedStyle(document.documentElement)
                      .getPropertyValue("--surface")
                      .trim() || (theme === "light" ? "#ffffff" : "#15181e");
                  ctx.fillStyle = bg;
                  ctx.fillRect(0, 0, out.width, out.height);
                  ctx.drawImage(source, 0, 0);
                  const dataUrl = out.toDataURL("image/png");
                  const stem = (focusDisplay.name || "dustbunny")
                    .replace(/[^\w.-]+/g, "-")
                    .replace(/^-|-$/g, "");
                  void (async () => {
                    try {
                      const destPath = await api.pickSaveFile(
                        t("chart.exportPng"),
                        `${stem || "dustbunny"}-${chart}.png`,
                        "png",
                      );
                      if (!destPath) return;
                      const written = await api.exportChartPng(
                        destPath,
                        dataUrl,
                      );
                      feedback.notifySection("scan.chart-export", {
                        tone: "success",
                        title: t("chart.exportPngSuccess"),
                        message: formatBytes(written, locale),
                        action: {
                          label: revealLabel,
                          onClick: () =>
                            void api.revealPath(destPath).catch(() => {}),
                        },
                      });
                    } catch (err) {
                      feedback.notifySection("scan.chart-export", {
                        tone: "error",
                        title: t("errors.generic"),
                        message: errorMessage(err),
                      });
                    }
                  })();
                }}
              >
                <CameraIcon size={15} />
              </IconButton>
            ) : null}
            <Popover.Root>
              <Popover.Trigger asChild>
                <IconButton
                  type="button"
                  label={t("chart.displayOptions")}
                  className={cn(
                    "display-options-trigger",
                    hasCustomDisplay && "has-custom",
                  )}
                >
                  <SlidersHorizontalIcon aria-hidden="true" />
                </IconButton>
              </Popover.Trigger>
              <Popover.Portal>
                <Popover.Content
                  className="display-popover"
                  align="end"
                  sideOffset={6}
                  collisionPadding={8}
                  aria-label={t("chart.displayOptions")}
                >
                  {!listView ? (
                    <>
                      <div className="display-popover-field">
                        <label
                          className="display-popover-label"
                          htmlFor={lensId}
                        >
                          {t("chart.lens")}
                        </label>
                        <Select
                          id={lensId}
                          value={activeLens}
                          onValueChange={(value) =>
                            setChartLens(value as ChartLens)
                          }
                          aria-label={t("chart.lens")}
                          options={[
                            {
                              value: "structure",
                              label: t("chart.lensStructure"),
                            },
                            { value: "age", label: t("chart.lensAge") },
                            { value: "type", label: t("chart.lensType") },
                            ...(!remote && !readOnlyVolume
                              ? [
                                  {
                                    value: "reclaimable",
                                    label: t("chart.lensReclaimable"),
                                  },
                                ]
                              : []),
                          ]}
                        />
                      </div>
                      <div className="display-popover-field">
                        <label
                          className="display-popover-label"
                          htmlFor={depthId}
                        >
                          {t("chart.depth")}
                        </label>
                        <Select
                          id={depthId}
                          value={String(chartDepth)}
                          onValueChange={(value) =>
                            setChartDepth(Number(value))
                          }
                          aria-label={t("chart.depth")}
                          options={[2, 3, 4, 5, 6, 7].map((depth) => ({
                            value: String(depth),
                            label: `${t("chart.depth")} ${depth}`,
                          }))}
                        />
                      </div>
                    </>
                  ) : null}
                  <div className="display-popover-field">
                    <label className="display-popover-label" htmlFor={metricId}>
                      {t("chart.metric")}
                    </label>
                    <Select
                      id={metricId}
                      value={chartMetric}
                      onValueChange={(value) =>
                        setChartMetric(value as ChartMetric)
                      }
                      aria-label={t("chart.metric")}
                      options={[
                        {
                          value: "allocated",
                          label: remote
                            ? t("chart.size")
                            : t("chart.allocated"),
                        },
                        { value: "logical", label: t("chart.logical") },
                      ]}
                    />
                  </div>
                </Popover.Content>
              </Popover.Portal>
            </Popover.Root>
            <SegmentedControl
              label={t("chart.chartType")}
              value={viewMode}
              onChange={(next) => {
                setViewMode(next);
                if (next === "sunburst" || next === "treemap") {
                  setChart(next);
                } else {
                  setGroupStack([]);
                }
              }}
              options={[
                { value: "sunburst", label: t("chart.sunburst") },
                { value: "treemap", label: t("chart.treemap") },
                { value: "table", label: t("chart.tableView") },
                { value: "columns", label: t("chart.columnsView") },
              ]}
            />
            <SegmentedControl
              label={t("extensions.paneToggle")}
              value={rightPane}
              onChange={(next) => {
                setRightPane(next);
                if (next === "items") setActiveExt(null);
                setGroupStack([]);
                setHoveredNodeId(null);
              }}
              options={[
                { value: "items", label: t("extensions.itemsTab") },
                { value: "types", label: t("extensions.typesTab") },
              ]}
            />
          </div>
        </div>
        <SectionFeedback
          anchor="scan.chart-export"
          className="explorer-feedback"
        />

        <div
          className={cn(
            "explorer-body",
            resizingInspector && "is-resizing",
            (inspectorHidden || outcomeEmpty) && "is-solo",
          )}
          style={
            { "--inspector-width": `${inspectorWidth}px` } as CSSProperties
          }
        >
          <section className="chart-stage" data-lens={activeLens}>
            {scanning && progress ? (
              <div className="chart-scan-overlay">
                <div className="scan-progress-top">
                  <span>
                    {t("scan.currentPath", {
                      path: progress.current_path || "…",
                    })}
                  </span>
                  <span className="progress-meta">
                    {formatDuration(progress.elapsed_ms)} ·{" "}
                    <strong className="scan-speed-accent">
                      {formatSpeed(progress.files_per_sec, locale)}
                    </strong>
                  </span>
                </div>
                <ProgressBar
                  className="scan-progress-bar"
                  value={scannedShare ?? 0}
                  label={t("scan.progress")}
                />
                <div className="scan-progress-figures">
                  <span>
                    {t("scan.filesScanned", {
                      count: progress.total_files,
                      formatted: formatCount(progress.total_files, locale),
                    })}
                  </span>
                  <span>{formatBytes(progress.allocated, locale)}</span>
                  <span>
                    {t("scan.dirsScanned", {
                      count: progress.dirs_visited,
                      formatted: formatCount(progress.dirs_visited, locale),
                    })}
                  </span>
                  {progress.errors > 0 ? (
                    <span className="warn">
                      {t("scan.errors", { count: progress.errors })}
                    </span>
                  ) : null}
                </div>
                {heavyFinds.length > 1 ? (
                  <div className="scan-heavy-finds">
                    <span className="scan-heavy-label">
                      {t("scan.heaviestSoFar")}
                    </span>
                    {heavyFinds.map((item) => (
                      <Chip className="scan-heavy-chip" key={item.id}>
                        <span className="scan-heavy-name" dir="auto">
                          {shortName(item.name)}
                        </span>
                        <strong>{formatBytes(item.allocated, locale)}</strong>
                      </Chip>
                    ))}
                  </div>
                ) : biggest ? (
                  <p className="scan-progress-find">
                    {t("scan.biggestSoFar", {
                      name: biggest.name,
                      size: formatBytes(biggest.allocated, locale),
                    })}
                  </p>
                ) : null}
              </div>
            ) : null}
            {layout.data && focusDisplay && !hiddenFocus && listView ? (
              <div className="chart-filter-bar">
                <SearchField
                  value={chartFilterExpr}
                  onChange={setChartFilterExpr}
                  label={t("chart.filterLabel")}
                  placeholder={t("chart.filterPlaceholder")}
                  clearLabel={t("common.clear")}
                />
                {listMatches.total !== null ? (
                  <span className="chart-filter-badge">
                    {listMatches.truncated
                      ? t("chart.filterLargest", {
                          shown: formatCount(
                            listMatches.rows?.length ?? 0,
                            locale,
                          ),
                          total: formatCount(listMatches.total, locale),
                        })
                      : t("chart.filterMatches", {
                          count: listMatches.total,
                          formatted: formatCount(listMatches.total, locale),
                        })}
                  </span>
                ) : filteredChart?.active ? (
                  <span className="chart-filter-badge">
                    {t("chart.filterMatches", {
                      count: filteredChart.matchedCount,
                      formatted: formatCount(
                        filteredChart.matchedCount,
                        locale,
                      ),
                    })}
                  </span>
                ) : null}
                <ListSortSelect
                  sort={listSort.sort}
                  onChange={listSort.chooseField}
                />
              </div>
            ) : null}
            <div
              className="chart-stage-canvas"
              aria-busy={layout.isLoading || undefined}
            >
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
                    <XIcon size={13} />
                  </IconButton>
                </p>
              ) : null}
              {layout.isLoading ? (
                <span className="sr-only" role="status">
                  {t("chart.loading")}
                </span>
              ) : null}
              {layout.isError ? (
                <EmptyState
                  className="chart-loading error"
                  illustration={<BrandIllustration kind="error" />}
                  title={t("errors.layout")}
                  action={{
                    label: t("common.retry"),
                    onClick: () => void layout.refetch(),
                  }}
                />
              ) : null}
              {layout.data && displayChartNode ? (
                (
                  listMatches.rows
                    ? listMatches.rows.length === 0
                    : displayChartNode.children.length === 0
                ) ? (
                  outcomeEmpty ? (
                    <EmptyState
                      className="chart-empty chart-outcome"
                      illustration={<BrandIllustration kind="error" />}
                      title={
                        outcome === "failed"
                          ? t("scan.failed")
                          : t("scan.stoppedTitle")
                      }
                      body={
                        outcome === "failed"
                          ? t(scanFailureKey(data.error_code))
                          : t("scan.stoppedBody")
                      }
                      detail={
                        outcome === "failed"
                          ? (data.error ?? undefined)
                          : undefined
                      }
                      action={
                        outcome === "failed" &&
                        data.error_code === "permission_denied" &&
                        platform === "macos" &&
                        !remote
                          ? {
                              label: t("access.openSettings"),
                              primary: true,
                              onClick: () =>
                                void api.openPrivacySettings().catch((error) =>
                                  feedback.notify({
                                    tone: "error",
                                    title: t("access.openError"),
                                    message: errorMessage(error),
                                  }),
                                ),
                            }
                          : {
                              label: remote
                                ? t("connections.reconnectTitle")
                                : t("scan.rescan"),
                              primary: true,
                              loading: rescan.isPending,
                              onClick: rescanAction,
                            }
                      }
                      secondaryAction={
                        outcome === "failed" &&
                        data.error_code === "permission_denied" &&
                        platform === "macos" &&
                        !remote
                          ? {
                              label: t("scan.rescan"),
                              disabled: rescan.isPending,
                              onClick: rescanAction,
                            }
                          : undefined
                      }
                    />
                  ) : (
                    <EmptyState
                      className="chart-empty"
                      illustration={
                        <BrandIllustration
                          kind={
                            filteredChart?.active ? "search-empty" : "clean"
                          }
                        />
                      }
                      title={
                        filteredChart?.active
                          ? t("chart.filterEmpty")
                          : t("chart.empty")
                      }
                    />
                  )
                ) : listView ? (
                  <ScanListView
                    view={viewMode === "table" ? "table" : "columns"}
                    pane={rightPane}
                    scanId={scanId}
                    root={
                      listMatches.rows
                        ? (chartFocus ?? displayChartNode)
                        : displayChartNode
                    }
                    focusId={focusId}
                    metric={chartMetric}
                    locale={locale}
                    readOnly={remote || readOnlyVolume}
                    filterActive={Boolean(filteredChart?.active)}
                    hoveredId={hoveredNodeId}
                    onHoverId={setHoveredNodeId}
                    onSelectionIdsChange={setSelectedIds}
                    onFocus={focusChartNode}
                    sort={listSort.sort}
                    onToggleSort={listSort.toggleField}
                    matches={listMatches.rows}
                    complete={
                      rightPane === "items" &&
                      activeExt === null &&
                      groupStack.length === 0 &&
                      !filteredChart?.active
                    }
                    trayContainer={trayHost}
                  />
                ) : viewMode === "sunburst" ? (
                  <SunburstCanvas
                    focus={displayChartNode}
                    metric={chartMetric}
                    lens={activeLens}
                    reclaimableIds={reclaimableIds}
                    hoveredId={hoveredNodeId}
                    onHoverId={setHoveredNodeId}
                    selectedIds={selectedIdSet}
                    onSelect={handleChartSelect}
                    centerCaption={centerCaption}
                    locale={locale}
                    theme={theme}
                    onFocus={focusChartNode}
                    onReveal={remote ? undefined : revealNode}
                    onUp={canStepUp ? stepUp : undefined}
                    onGroup={
                      activeExt === null &&
                      activeOther &&
                      !filteredChart?.active
                        ? openMoreGroup
                        : undefined
                    }
                    onCarryStart={
                      remote || readOnlyVolume || hiddenFocus
                        ? undefined
                        : handleChartCarryStart
                    }
                    onCarryPoint={
                      remote || readOnlyVolume || hiddenFocus
                        ? undefined
                        : handleChartCarryPoint
                    }
                    onCarryEnd={
                      remote || readOnlyVolume || hiddenFocus
                        ? undefined
                        : handleChartCarryEnd
                    }
                  />
                ) : (
                  <TreemapCanvas
                    focus={displayChartNode}
                    metric={chartMetric}
                    lens={activeLens}
                    reclaimableIds={reclaimableIds}
                    hoveredId={hoveredNodeId}
                    onHoverId={setHoveredNodeId}
                    selectedIds={selectedIdSet}
                    onSelect={handleChartSelect}
                    locale={locale}
                    theme={theme}
                    onFocus={focusChartNode}
                    onReveal={remote ? undefined : revealNode}
                    onGroup={
                      activeExt === null &&
                      activeOther &&
                      !filteredChart?.active
                        ? openMoreGroup
                        : undefined
                    }
                    onCarryStart={
                      remote || readOnlyVolume || hiddenFocus
                        ? undefined
                        : handleChartCarryStart
                    }
                    onCarryPoint={
                      remote || readOnlyVolume || hiddenFocus
                        ? undefined
                        : handleChartCarryPoint
                    }
                    onCarryEnd={
                      remote || readOnlyVolume || hiddenFocus
                        ? undefined
                        : handleChartCarryEnd
                    }
                  />
                )
              ) : null}
              {!listView && legendItems.length > 0 ? (
                <div
                  className="chart-lens-legend"
                  role="list"
                  aria-label={t("chart.lens")}
                >
                  {legendItems.map((item) => (
                    <span
                      className="chart-lens-pill"
                      role="listitem"
                      key={item.id}
                    >
                      <span
                        className={cn(
                          "chart-lens-swatch",
                          item.hatched && "is-hatched",
                        )}
                        style={{ backgroundColor: item.color }}
                        aria-hidden="true"
                      />
                      <span>{t(item.labelKey)}</span>
                    </span>
                  ))}
                </div>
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
              <div className="chart-stage-footer-end">
                {footerFigure ? (
                  <div className="chart-stage-figures">
                    <span>{footerFigure.value}</span>
                    <small>{footerFigure.label}</small>
                  </div>
                ) : null}
                <div className="chart-tray-slot" ref={setTrayHost} />
              </div>
            </footer>
          </section>
          {focusDisplay && !inspectorHidden && !outcomeEmpty ? (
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
              ) : rightPane === "types" ? (
                <ExtensionsPanel
                  scanId={scanId}
                  focusId={focusId}
                  revision={layout.data?.revision ?? 0}
                  metric={chartMetric}
                  locale={locale}
                  activeExt={activeExt}
                  readOnly={remote || readOnlyVolume}
                  hoveredId={hoveredNodeId}
                  onHoverId={setHoveredNodeId}
                  externalSelection={chartSelection}
                  onSelectionIdsChange={setSelectedIds}
                  onFilterChange={handlePanelFilterText}
                  swatchById={swatchById}
                  extIdByExt={extIdByExt}
                  chartCarrying={Boolean(chartCarry)}
                  chartOverTray={chartOverTray}
                  chartDrop={chartDrop}
                  trayContainer={trayHost}
                  onFitCountChange={setFitCount}
                  pageSlice={
                    activeExt === null
                      ? {
                          offset: activeGroup?.offset ?? 0,
                          limit: activeGroup
                            ? activeGroupLimit
                            : Math.max(
                                1,
                                focusDisplay.children.filter(
                                  (child) => !child.is_other && child.id >= 0,
                                ).length || effectiveMaxChildren,
                              ),
                          totalBytes: activeGroup
                            ? chartMetric === "logical"
                              ? activeGroup.size
                              : activeGroup.allocated
                            : chartMetric === "logical"
                              ? focusDisplay.size
                              : focusDisplay.allocated,
                          moreGroup: activeOther
                            ? {
                                id: activeOther.id,
                                count: activeOther.other_count,
                                bytes:
                                  chartMetric === "logical"
                                    ? activeOther.size
                                    : activeOther.allocated,
                                onOpen: openMoreGroup,
                              }
                            : null,
                          moreColor: neutralFill(theme, "other"),
                          onExitGroup: () => setGroupStack([]),
                        }
                      : null
                  }
                  onSelectExt={(nextExt) => {
                    setGroupStack([]);
                    setActiveExt(nextExt);
                  }}
                  onReveal={reveal}
                  onOpenFolder={(folderId) => {
                    setActiveExt(null);
                    setRightPane("items");
                    focusChartNode(folderId);
                  }}
                />
              ) : (
                <Inspector
                  scanId={scanId}
                  focus={
                    activeGroup && groupLayout ? groupLayout : focusDisplay
                  }
                  metric={chartMetric}
                  locale={locale}
                  onFocus={focusChartNode}
                  readOnly={remote || readOnlyVolume}
                  hoveredId={hoveredNodeId}
                  onHoverId={setHoveredNodeId}
                  externalSelection={chartSelection}
                  onSelectionIdsChange={setSelectedIds}
                  onFilterChange={handlePanelFilter}
                  swatchById={swatchById}
                  chartCarrying={Boolean(chartCarry)}
                  chartOverTray={chartOverTray}
                  chartDrop={chartDrop}
                  trayContainer={trayHost}
                  onFitCountChange={setFitCount}
                  hiddenSpace={
                    foldsHidden && hiddenSlice
                      ? {
                          bytes: hiddenSlice.allocated,
                          onOpen: () => setHiddenFocus(true),
                        }
                      : null
                  }
                  pageSlice={{
                    nodeId: focusDisplay.id,
                    offset: activeGroup?.offset ?? 0,
                    limit: activeGroup
                      ? activeGroupLimit
                      : Math.max(
                          1,
                          focusDisplay.children.filter(
                            (child) => !child.is_other && child.id >= 0,
                          ).length || effectiveMaxChildren,
                        ),
                    totalBytes: activeGroup
                      ? chartMetric === "logical"
                        ? activeGroup.size
                        : activeGroup.allocated
                      : chartMetric === "logical"
                        ? focusDisplay.size
                        : focusDisplay.allocated,
                    moreGroup: activeOther
                      ? {
                          id: activeOther.id,
                          count: activeOther.other_count,
                          bytes:
                            chartMetric === "logical"
                              ? activeOther.size
                              : activeOther.allocated,
                          onOpen: openMoreGroup,
                        }
                      : null,
                    moreColor: neutralFill(theme, "other"),
                    onExitGroup: () => setGroupStack([]),
                  }}
                />
              )}
            </>
          ) : null}
        </div>
        {chartCarry ? (
          <div
            ref={chartGhostRef}
            className="carry-ghost is-chart-carry"
            aria-hidden="true"
          >
            {chartCarry.is_dir ? (
              <FolderIcon size={14} />
            ) : (
              <FileIcon size={14} />
            )}
            <span dir="auto">{shortName(chartCarry.name)}</span>
            <strong>{formatBytes(chartCarry.bytes, locale)}</strong>
          </div>
        ) : null}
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
        <CleanupPanel scanId={scanId} />
      </TabPanel>

      <ExportDialog
        open={exportOpen}
        onOpenChange={setExportOpen}
        scanId={scanId}
        target="scan"
        focusId={focusId}
        defaultStem="dustbunny-scan"
        locale={locale}
      />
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
      <Toolbar variant="inline" className="inspector-toolbar">
        <h3>{t("coverage.hiddenTitle")}</h3>
        <span className="section-count">
          {formatBytes(focus.allocated, locale)}
        </span>
      </Toolbar>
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
