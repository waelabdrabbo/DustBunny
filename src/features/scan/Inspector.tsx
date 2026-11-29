import {
  memo,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type KeyboardEvent as ReactKeyboardEvent,
  type MouseEvent as ReactMouseEvent,
  type PointerEvent as ReactPointerEvent,
} from "react";
import { createPortal } from "react-dom";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  ArrowUpRightIcon,
  CaretRightIcon,
  EyeIcon,
  FileIcon,
  FolderIcon,
  LinkIcon,
  MagnifyingGlassIcon,
  SortAscendingIcon,
  StackIcon,
  TrashIcon,
  WarningCircleIcon,
} from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { api } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { cn, formatBytes, formatPercent, percentOf } from "@/lib/format";
import type {
  ChartMetric,
  DeleteMode,
  LayoutNode,
  NodeRow,
  SortKey,
} from "@/lib/types";
import { useListNavigation } from "@/hooks/useListNavigation";
import { copyPath, copyPaths } from "@/lib/clipboard";
import { registerCommand } from "@/lib/commands";
import { confirmDestructive } from "@/lib/confirm";
import { matchesModifier } from "@/lib/platform";
import { canQuickLook, previewPaths } from "@/lib/quickLook";
import {
  EMPTY_SELECTION,
  effectiveIds,
  pruneSelection,
  selectRow,
  type SelectMode,
  type SelectionState,
} from "@/lib/selection";
import { useRevealLabel } from "@/lib/useNativeLabels";
import { useScanActions } from "@/lib/scan-actions";
import { useAppStore } from "@/lib/store";
import { useStartScan } from "./useStartScan";
import Button from "@/components/Button";
import ContextMenu, { type ContextMenuEntry } from "@/components/ContextMenu";
import ReclaimDialog, { type ReclaimDialogMode } from "./ReclaimDialog";
import SearchField from "@/components/SearchField";
import Select from "@/components/Select";
import Toolbar from "@/components/Toolbar";
import Tooltip from "@/components/Tooltip";
import TextButton from "@/components/TextButton";

import { DEFAULT_INSPECTOR_ROW_HEIGHT, fitItemCount } from "@/lib/moreGroup";
import type { ChartCarryDrop } from "@/charts/SunburstCanvas";
import LoadingState from "@/components/LoadingState";
import SizeFigure from "@/components/SizeFigure";
import RowMark from "@/components/RowMark";
interface Props {
  scanId: string;
  focus: LayoutNode;
  /** The chart's size metric: the list reads and orders by the same bytes. */
  metric: ChartMetric;
  locale: string;
  onFocus: (id: number) => void;
  onReveal: (path: string) => void;
  hoveredId?: number | null;
  onHoverId?: (id: number | null) => void;
  externalSelection?: { id: number | null; token: number } | null;
  onSelectionIdsChange?: (ids: number[]) => void;
  swatchById?: ReadonlyMap<number, string>;
  chartCarrying?: boolean;
  chartOverTray?: boolean;
  chartDrop?: (ChartCarryDrop & { token: number }) | null;
  /** Remote scans cannot open, reveal, or delete a remote path. */
  readOnly?: boolean;
  /** Space in use that no child accounts for; only a volume root has it. */
  hiddenSpace?: { bytes: number; onOpen: () => void } | null;
  /** Optional external host (e.g. chart corner) to render the trash tray into. */
  trayContainer?: HTMLElement | null;
  /** Reports how many rows fit cleanly in the list viewport as window height changes. */
  onFitCountChange?: (count: number) => void;
  /** Fixed chart-aligned slice for the current folder or remainder group. */
  pageSlice?: {
    nodeId: number;
    offset: number;
    limit: number;
    totalBytes: number;
    moreGroup: {
      id: number;
      count: number;
      bytes: number;
      onOpen: () => void;
    } | null;
    moreColor?: string;
    onExitGroup?: () => void;
  } | null;
}

type SortOption = "size" | "name" | "mtime";

const rowBytes = (row: NodeRow, metric: ChartMetric) =>
  metric === "logical" ? row.size : row.allocated;

/** How far the pointer travels before a press becomes a carried row. */
const CARRY_INTENT = 8;

type Carry = { rows: NodeRow[] };

type Queue = {
  /** The scan the collected rows belong to, persisted across folders. */
  scanId: string;
  rows: NodeRow[];
};

const EMPTY_QUEUE: NodeRow[] = [];
type TrayActionMode = DeleteMode | ReclaimDialogMode;

function isCloudSyncPath(path: string): boolean {
  const lower = path.toLowerCase();
  return (
    lower.includes("/library/mobile documents/") ||
    lower.includes("\\onedrive") ||
    lower.includes("/onedrive")
  );
}

type Press = {
  /** The rows that travel together: the selection, or the pressed row alone. */
  rows: NodeRow[];
  pointerId: number;
  x: number;
  y: number;
  active: boolean;
};

type ItemProps = { tabIndex?: number; onFocus?: () => void };

interface ChildRowProps {
  row: NodeRow;
  /** The row's size in the chart's metric. */
  bytes: number;
  itemProps: ItemProps;
  fraction: number;
  locale: string;
  menuItems: ContextMenuEntry[];
  selected: boolean;
  chartHovered: boolean;
  swatch?: string;
  onHover?: (hovering: boolean) => void;
  onSelect: (mode: SelectMode) => void;
  onActivate: () => void;
  /** Queuing into the trash tray; absent on a read-only scan. */
  stage?: {
    /** This row is already queued. */
    queued: boolean;
    /** This row is the one under the pointer. */
    carried: boolean;
    onGrab: (event: ReactPointerEvent<HTMLButtonElement>) => void;
  };
}

export default function Inspector({
  scanId,
  focus,
  metric,
  locale,
  onFocus,
  onReveal,
  hoveredId = null,
  onHoverId,
  externalSelection = null,
  onSelectionIdsChange,
  swatchById,
  chartCarrying = false,
  chartOverTray = false,
  chartDrop = null,
  readOnly = false,
  hiddenSpace,
  trayContainer = null,
  onFitCountChange,
  pageSlice = null,
}: Props) {
  const { t } = useTranslation();
  const [sort, setSort] = useState<SortOption>(() => {
    const stored = localStorage.getItem("dustbunny.childSort");
    return stored === "name" || stored === "mtime" || stored === "size"
      ? stored
      : "size";
  });
  const effectiveSort: SortOption =
    pageSlice && pageSlice.offset > 0 ? "size" : sort;
  const sortParam: SortKey =
    effectiveSort === "size"
      ? metric === "logical"
        ? "size"
        : "allocated"
      : effectiveSort;
  const [filterText, setFilterText] = useState("");
  const trimmedFilter = filterText.trim();
  const [limit, setLimit] = useState(120);
  useEffect(() => {
    localStorage.setItem("dustbunny.childSort", sort);
  }, [sort]);
  const sliced = Boolean(
    pageSlice &&
    !trimmedFilter &&
    (pageSlice.offset > 0 || effectiveSort === "size"),
  );
  const queryNodeId = pageSlice ? pageSlice.nodeId : focus.id;
  const queryOffset = sliced ? pageSlice!.offset : 0;
  const queryLimit = sliced ? pageSlice!.limit : limit;
  const scope = `${scanId}:${queryNodeId}`;
  useEffect(() => {
    setFilterText("");
  }, [scope]);
  const [queue, setQueue] = useState<Queue>({ scanId: "", rows: EMPTY_QUEUE });
  const queued = queue.scanId === scanId ? queue.rows : EMPTY_QUEUE;
  const [trayModeOverride, setTrayModeOverride] =
    useState<TrayActionMode | null>(null);
  const [reclaimDialog, setReclaimDialog] = useState<{
    open: boolean;
    mode: ReclaimDialogMode;
    rows: NodeRow[];
  }>({ open: false, mode: "offload", rows: [] });
  const [carry, setCarry] = useState<Carry | null>(null);
  const [overTray, setOverTray] = useState(false);
  const press = useRef<Press | null>(null);
  const overTrayRef = useRef(false);
  const suppressClick = useRef(0);
  const ghostRef = useRef<HTMLDivElement>(null);
  const trayRef = useRef<HTMLDivElement>(null);
  const point = useRef({ x: 0, y: 0 });
  const queryClient = useQueryClient();
  const toast = useAppStore((state) => state.toast);
  const { scan } = useStartScan();
  const children = useQuery({
    queryKey: [
      "children",
      scanId,
      queryNodeId,
      sortParam,
      queryOffset,
      queryLimit,
      trimmedFilter,
    ],
    queryFn: () =>
      trimmedFilter
        ? api.scanChildren(
            scanId,
            queryNodeId,
            sortParam,
            queryOffset,
            queryLimit,
            trimmedFilter,
          )
        : api.scanChildren(
            scanId,
            queryNodeId,
            sortParam,
            queryOffset,
            queryLimit,
          ),
    staleTime: 3_000,
  });
  const total =
    (sliced
      ? pageSlice!.totalBytes
      : metric === "logical"
        ? focus.size
        : focus.allocated) || 1;
  const revealLabel = useRevealLabel();
  const droppedToken = useRef(0);
  const platform = useAppStore((state) => state.platform);
  const { containerRef, onKeyDown, getItemProps, activeIndex } =
    useListNavigation<HTMLDivElement>({
      itemSelector: ".child-main",
      roving: true,
    });
  const hasHiddenRow = Boolean(hiddenSpace);

  useEffect(() => {
    if (!onFitCountChange) return;
    const list = containerRef.current;
    if (!list) return;
    let lastReported: number | null = null;
    const measure = () => {
      const style = window.getComputedStyle(list);
      const padBottom = Number.parseFloat(style.paddingBottom) || 0;
      const available = list.clientHeight - padBottom;
      const sample = list.querySelector<HTMLElement>(".child-row");
      const rowHeight =
        sample && sample.offsetHeight >= 28
          ? sample.offsetHeight
          : DEFAULT_INSPECTOR_ROW_HEIGHT;
      const fit = fitItemCount(available, rowHeight, hasHiddenRow ? 1 : 0);
      if (fit !== null && fit !== lastReported) {
        lastReported = fit;
        onFitCountChange(fit);
      }
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(list);
    return () => observer.disconnect();
  }, [containerRef, hasHiddenRow, onFitCountChange]);
  const queuedIds = useMemo(
    () => new Set(queued.map((row) => row.id)),
    [queued],
  );
  const carriedIds = useMemo(
    () => new Set((carry?.rows ?? EMPTY_QUEUE).map((row) => row.id)),
    [carry],
  );
  const queuedBytes = queued.reduce(
    (sum, row) => sum + rowBytes(row, metric),
    0,
  );

  const rows = children.data?.rows;
  const order = useMemo(() => (rows ?? []).map((row) => row.id), [rows]);
  const rowsById = useMemo(
    () => new Map((rows ?? []).map((row) => [row.id, row])),
    [rows],
  );
  const [selection, setSelection] = useState<SelectionState>(EMPTY_SELECTION);
  const selectedSet = useMemo(() => new Set(selection.ids), [selection.ids]);
  const externalSelectionToken = useRef(0);
  const focusedId = order[Math.min(activeIndex, order.length - 1)];
  const actedIds = useMemo(
    () => effectiveIds(selection, order, focusedId),
    [selection, order, focusedId],
  );

  useEffect(() => {
    setSelection(EMPTY_SELECTION);
  }, [scope]);

  useEffect(() => {
    setSelection((current) => pruneSelection(current, order));
  }, [order]);

  useEffect(() => {
    if (
      !externalSelection ||
      externalSelection.token === externalSelectionToken.current
    ) {
      return;
    }
    externalSelectionToken.current = externalSelection.token;
    if (externalSelection.id === null) {
      setSelection(EMPTY_SELECTION);
    } else {
      setSelection({
        ids: [externalSelection.id],
        anchor: externalSelection.id,
      });
    }
  }, [externalSelection]);

  useEffect(() => {
    onSelectionIdsChange?.(selection.ids);
  }, [onSelectionIdsChange, selection.ids]);

  useEffect(() => {
    if (selection.ids.length === 0) return;
    const onPointerDown = (event: PointerEvent) => {
      const target = event.target;
      if (!(target instanceof Element)) return;
      if (
        target.closest(
          ".child-row, .chart-canvas, .inspector-tray, [role='menu'], [role='dialog'], [role='alertdialog']",
        )
      ) {
        return;
      }
      setSelection(EMPTY_SELECTION);
    };
    window.addEventListener("pointerdown", onPointerDown);
    return () => window.removeEventListener("pointerdown", onPointerDown);
  }, [selection.ids.length]);

  const activateRow = useCallback(
    (row: NodeRow) => {
      if (row.is_dir) onFocus(row.id);
      else if (!readOnly) onReveal(row.path);
    },
    [onFocus, onReveal, readOnly],
  );

  const selectRowWith = useCallback(
    (row: NodeRow, mode: SelectMode) => {
      setSelection((current) => selectRow(current, order, row.id, mode));
    },
    [order],
  );

  const copyRows = useCallback(
    async (ids: number[]) => {
      const picked = ids
        .map((id) => rowsById.get(id))
        .filter((row): row is NodeRow => Boolean(row));
      if (picked.length === 0) return;
      const written = await copyPaths(picked.map((row) => row.path));
      if (!written) return;
      toast({
        title:
          picked.length === 1
            ? t("common.pathCopied")
            : t("common.pathsCopied", { count: picked.length }),
        message: picked.length === 1 ? picked[0]!.name : undefined,
        tone: "success",
      });
    },
    [rowsById, t, toast],
  );

  const previewRow = useCallback(
    (row: NodeRow, group?: number[]) => {
      const ids = group?.includes(row.id) ? group : [row.id];
      const items = ids
        .map((id) => rowsById.get(id))
        .filter((item): item is NodeRow => item !== undefined);
      if (items.length === 0) return;
      const index = Math.max(
        items.findIndex((item) => item.id === row.id),
        0,
      );
      void previewPaths(
        items.map((item) => item.path),
        index,
      ).catch((error) =>
        toast({
          title: t("errors.generic"),
          message: errorMessage(error),
          tone: "danger",
        }),
      );
    },
    [rowsById, t, toast],
  );

  const queueRows = useCallback(
    (ids: number[]) => {
      setQueue((current) => {
        const existing = current.scanId === scanId ? current.rows : EMPTY_QUEUE;
        const additions = ids
          .map((id) => rowsById.get(id))
          .filter((row): row is NodeRow => Boolean(row))
          .filter((row) => !existing.some((item) => item.id === row.id));
        if (additions.length === 0) return current;
        return { scanId, rows: [...existing, ...additions] };
      });
    },
    [rowsById, scanId],
  );

  const setRowActions = useScanActions((state) => state.setRows);
  const actedRef = useRef<number[]>([]);

  useEffect(() => {
    actedRef.current = actedIds;
  }, [actedIds]);

  useEffect(() => {
    setRowActions(order.length > 0, readOnly);
    return () => setRowActions(false, readOnly);
  }, [order.length, readOnly, setRowActions]);

  const handleListKeyDown = useCallback(
    (event: ReactKeyboardEvent<HTMLDivElement>) => {
      onKeyDown(event);
      if (event.defaultPrevented) return;
      const target = event.target;
      const onRow =
        target instanceof Element && Boolean(target.closest(".child-main"));
      const mod = matchesModifier(event, platform);
      const row =
        focusedId === undefined ? null : (rowsById.get(focusedId) ?? null);

      if (event.key === "Escape" && selection.ids.length > 0) {
        event.preventDefault();
        setSelection(EMPTY_SELECTION);
        return;
      }
      if (!onRow) return;

      if (event.key === "Enter" && !mod && !event.altKey) {
        if (!row) return;
        event.preventDefault();
        activateRow(row);
        return;
      }
      if (event.key === " " && !mod && !event.altKey) {
        if (!row || readOnly || !canQuickLook()) return;
        event.preventDefault();
        previewRow(row);
        return;
      }
      if (event.key === "Delete" && !readOnly && actedIds.length > 0) {
        event.preventDefault();
        queueRows(actedIds);
      }
    },
    [
      activateRow,
      actedIds,
      focusedId,
      onKeyDown,
      platform,
      previewRow,
      queueRows,
      readOnly,
      rowsById,
      selection.ids.length,
    ],
  );

  useLayoutEffect(() => {
    const ghost = ghostRef.current;
    if (!ghost) return;
    ghost.style.left = `${point.current.x}px`;
    ghost.style.top = `${point.current.y}px`;
  }, [carry]);

  // Browser delivery of `pointerover` can trail the pointer by a frame, so the
  // release also asks the tray's box where it landed.
  const releaseLandsOnTray = useCallback((x: number, y: number) => {
    if (overTrayRef.current) return true;
    const box = trayRef.current?.getBoundingClientRect();
    if (!box) return false;
    return x >= box.left && x <= box.right && y >= box.top && y <= box.bottom;
  }, []);

  useEffect(() => {
    if (!chartDrop || chartDrop.token === droppedToken.current) return;
    droppedToken.current = chartDrop.token;
    const box = trayRef.current?.getBoundingClientRect();
    if (
      !box ||
      chartDrop.x < box.left ||
      chartDrop.x > box.right ||
      chartDrop.y < box.top ||
      chartDrop.y > box.bottom
    ) {
      return;
    }
    const existingRow = rowsById.get(chartDrop.id);
    const staged: NodeRow = existingRow ?? {
      id: chartDrop.id,
      name: chartDrop.name,
      path: chartDrop.name,
      kind: chartDrop.is_dir ? "dir" : "file",
      size: chartDrop.bytes,
      allocated: chartDrop.bytes,
      mtime: 0,
      file_count: chartDrop.is_dir ? 0 : 1,
      flags: 0,
      is_dir: chartDrop.is_dir,
    };
    setQueue((current) => {
      const existing = current.scanId === scanId ? current.rows : EMPTY_QUEUE;
      if (existing.some((item) => item.id === staged.id)) return current;
      return { scanId, rows: [...existing, staged] };
    });
  }, [chartDrop, rowsById, scanId]);

  const grabRow = useCallback(
    (event: ReactPointerEvent<HTMLButtonElement>, row: NodeRow) => {
      if (event.button !== 0 || event.pointerType === "touch") return;
      const group = actedIds.includes(row.id)
        ? actedIds
            .map((id) => rowsById.get(id))
            .filter((item): item is NodeRow => Boolean(item))
        : [row];
      press.current = {
        rows: group,
        pointerId: event.pointerId,
        x: event.clientX,
        y: event.clientY,
        active: false,
      };
    },
    [actedIds, rowsById],
  );

  useEffect(() => {
    const drop = () => {
      press.current = null;
      overTrayRef.current = false;
      setCarry(null);
      setOverTray(false);
    };
    const move = (event: PointerEvent) => {
      const current = press.current;
      if (!current || current.pointerId !== event.pointerId) return;
      if (!current.active) {
        if (
          Math.hypot(event.clientX - current.x, event.clientY - current.y) <
          CARRY_INTENT
        ) {
          return;
        }
        current.active = true;
        setCarry({ rows: current.rows });
      }
      event.preventDefault();
      point.current = { x: event.clientX, y: event.clientY };
      const ghost = ghostRef.current;
      if (!ghost) return;
      ghost.style.left = `${event.clientX}px`;
      ghost.style.top = `${event.clientY}px`;
    };
    const release = (event: PointerEvent) => {
      const current = press.current;
      if (!current || current.pointerId !== event.pointerId) return;
      const carried = current.active;
      const droppedOnTray =
        carried && releaseLandsOnTray(event.clientX, event.clientY);
      drop();
      if (!carried) return;
      suppressClick.current = performance.now() + 300;
      if (droppedOnTray) queueRows(current.rows.map((row) => row.id));
    };
    const cancel = (event: KeyboardEvent | PointerEvent) => {
      if (event instanceof KeyboardEvent && event.key !== "Escape") return;
      if (press.current?.active) {
        suppressClick.current = performance.now() + 300;
      }
      drop();
    };
    const swallowClick = (event: MouseEvent) => {
      if (performance.now() >= suppressClick.current) return;
      const target = event.target;
      if (!(target instanceof Element) || !target.closest(".child-main"))
        return;
      event.preventDefault();
      event.stopPropagation();
    };
    // Tracked on the window: the row stops receiving the pointer as soon as a
    // carry leaves it, and the release has to end the gesture either way.
    window.addEventListener("pointermove", move, { passive: false });
    window.addEventListener("pointerup", release);
    window.addEventListener("pointercancel", cancel);
    window.addEventListener("keydown", cancel);
    window.addEventListener("blur", drop);
    window.addEventListener("click", swallowClick, true);
    return () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", release);
      window.removeEventListener("pointercancel", cancel);
      window.removeEventListener("keydown", cancel);
      window.removeEventListener("blur", drop);
      window.removeEventListener("click", swallowClick, true);
    };
  }, [queueRows, releaseLandsOnTray]);

  const deleteMode = useAppStore((state) => state.deleteMode);
  const trayMode: TrayActionMode = trayModeOverride ?? deleteMode;

  const evictCloudRow = async (row: NodeRow) => {
    try {
      const result = await api.reclaimEvictCloud(scanId, [row.id]);
      useAppStore.getState().toast({
        title: t("reclaim.evictDoneTitle"),
        message:
          result.warnings.length > 0
            ? result.warnings[0]!
            : t("reclaim.reclaimedSummary", {
                size: formatBytes(result.bytes_reclaimed, locale),
              }),
        tone: result.warnings.length > 0 ? "neutral" : "success",
      });
      await queryClient.invalidateQueries({ queryKey: ["children", scanId] });
      await queryClient.invalidateQueries({ queryKey: ["layout", scanId] });
    } catch (error) {
      useAppStore.getState().toast({
        title: t("reclaim.evictFailed"),
        message: errorMessage(error),
        tone: "danger",
      });
    }
  };

  const trash = useMutation({
    mutationFn: async ({
      rows,
      mode,
    }: {
      rows: NodeRow[];
      mode: DeleteMode;
    }) => {
      const plan = await api.cleanupPreview(
        scanId,
        rows.map((row) => ({
          node_id: row.id,
          category: "manual" as const,
          safety: "review" as const,
        })),
      );
      if (plan.items.length === 0) throw new Error(t("inspector.broken"));
      return api.cleanupExecute(plan.token, mode, true);
    },
    onSuccess: (result, { rows, mode }) => {
      const first = rows[0];
      const permanent = mode === "permanent";
      if (result.failed > 0) {
        toast({
          title: t("errors.generic"),
          message: result.errors[0]?.message ?? first?.path ?? "",
          tone: "danger",
        });
      } else {
        toast({
          title: t(permanent ? "inspector.deleted" : "inspector.trashed"),
          message:
            rows.length === 1
              ? (first?.name ?? "")
              : t(
                  permanent ? "inspector.deletedMany" : "inspector.trashedMany",
                  { count: rows.length },
                ),
          tone: "success",
        });
      }
      setQueue((current) => ({
        scanId,
        rows: current.rows.filter(
          (item) => !rows.some((row) => row.id === item.id),
        ),
      }));
      void queryClient.invalidateQueries({ queryKey: ["children", scanId] });
      void queryClient.invalidateQueries({ queryKey: ["layout", scanId] });
      void queryClient.invalidateQueries({ queryKey: ["scan", scanId] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupScan", scanId] });
      void queryClient.invalidateQueries({ queryKey: ["coverage", scanId] });
      void queryClient.invalidateQueries({ queryKey: ["history"] });
    },
    onError: (error) => {
      toast({
        title: t("errors.generic"),
        message: errorMessage(error),
        tone: "danger",
      });
    },
  });

  const trashMutate = trash.mutate;
  const trashPending = trash.isPending;

  const requestTrash = useCallback(
    async (rows: NodeRow[], modeOverride?: DeleteMode) => {
      if (trashPending || rows.length === 0) return;
      const mode = modeOverride ?? deleteMode;
      const permanent = mode === "permanent";
      const returnFocus =
        document.activeElement instanceof HTMLElement
          ? document.activeElement
          : null;
      const only = rows.length === 1 ? rows[0] : null;
      const confirmed = await confirmDestructive({
        title: t(permanent ? "inspector.deleteTitle" : "inspector.trashTitle"),
        message: only
          ? t(
              permanent
                ? only.is_dir
                  ? "inspector.deleteFolderBody"
                  : "inspector.deleteBody"
                : only.is_dir
                  ? "inspector.trashFolderBody"
                  : "inspector.trashBody",
              {
                name: only.name,
                size: formatBytes(rowBytes(only, metric), locale),
              },
            )
          : t(
              permanent
                ? "inspector.deleteManyBody"
                : "inspector.trashManyBody",
              {
                count: rows.length,
                size: formatBytes(
                  rows.reduce((sum, row) => sum + rowBytes(row, metric), 0),
                  locale,
                ),
              },
            ),
        okLabel: t(permanent ? "inspector.delete" : "inspector.trash"),
        cancelLabel: t("common.cancel"),
        tone: permanent ? "danger" : undefined,
        returnFocus,
      });
      if (confirmed) trashMutate({ rows, mode });
    },
    [deleteMode, locale, metric, t, trashMutate, trashPending],
  );

  useEffect(() => {
    const disposers = [
      registerCommand("quick-look", () => {
        const first = actedRef.current[0];
        const row = first === undefined ? undefined : rowsById.get(first);
        if (row && !readOnly && canQuickLook())
          previewRow(row, actedRef.current);
      }),
      registerCommand("reveal", () => {
        const first = actedRef.current[0];
        const row = first === undefined ? undefined : rowsById.get(first);
        if (row && !readOnly) onReveal(row.path);
      }),
      registerCommand("copy-path", () => {
        void copyRows(actedRef.current);
      }),
      registerCommand("move-to-trash", () => {
        if (readOnly) return;
        const picked = actedRef.current
          .map((id) => rowsById.get(id))
          .filter((row): row is NodeRow => Boolean(row));
        if (picked.length > 0) void requestTrash(picked);
      }),
    ];
    return () => disposers.forEach((dispose) => dispose());
  }, [copyRows, onReveal, previewRow, readOnly, requestTrash, rowsById]);

  return (
    <aside
      className={cn("inspector", carry && "is-carrying")}
      aria-label={t("inspector.children")}
    >
      <Toolbar variant="inline" className="inspector-toolbar">
        <h3>{t("inspector.children")}</h3>
        <div className="inspector-sort">
          <Select
            icon={SortAscendingIcon}
            id="child-sort"
            className="compact"
            value={effectiveSort}
            onValueChange={(value) => {
              const next = value as SortOption;
              setSort(next);
              if (next !== "size" && pageSlice && pageSlice.offset > 0) {
                pageSlice.onExitGroup?.();
              }
            }}
            aria-label={t("inspector.sort")}
            options={[
              { value: "size", label: t("inspector.size") },
              { value: "name", label: t("inspector.sortName") },
              { value: "mtime", label: t("inspector.sortMtime") },
            ]}
          />
        </div>
      </Toolbar>

      <div className="inspector-filter">
        <SearchField
          value={filterText}
          onChange={setFilterText}
          label={t("inspector.filterLabel")}
          placeholder={t("inspector.filterPlaceholder")}
          clearLabel={t("common.clear")}
        />
      </div>

      <div
        className={cn("child-list", sliced && "is-sliced")}
        role="list"
        ref={containerRef}
        onKeyDown={handleListKeyDown}
      >
        {children.isLoading ? (
          <LoadingState rows={7} label={t("inspector.loading")} />
        ) : null}
        {children.isError ? (
          <p className="form-error">{errorMessage(children.error)}</p>
        ) : null}
        {(rows ?? []).map((row, index) => {
          const fraction = percentOf(rowBytes(row, metric), total);
          const selected = selectedSet.has(row.id);
          const menuItems: ContextMenuEntry[] = [];
          if (!readOnly) {
            menuItems.push(
              {
                label: t("common.open"),
                onSelect: () => activateRow(row),
              },
              {
                label: revealLabel,
                onSelect: () => onReveal(row.path),
              },
            );
            if (canQuickLook()) {
              menuItems.push({
                label: t("common.quickLook"),
                icon: <EyeIcon size={14} />,
                onSelect: () => previewRow(row),
              });
            }
          }
          menuItems.push({
            label: t("shortcuts.copyPath"),
            onSelect: () => void copyPath(row.path),
          });
          if (row.is_dir) {
            menuItems.push({
              label: t("search.inFolder"),
              icon: <MagnifyingGlassIcon size={14} />,
              onSelect: () => {
                const store = useAppStore.getState();
                store.openSearchInFolder(row.path);
              },
            });
            if (!readOnly) {
              menuItems.push({
                label: t("home.scanFolder"),
                onSelect: () => scan([row.path]),
              });
            }
          }
          if (!readOnly) {
            menuItems.push(
              { separator: true },
              {
                label: t("reclaim.moveToFolderMenu"),
                onSelect: () =>
                  setReclaimDialog({
                    open: true,
                    mode: "offload",
                    rows: [row],
                  }),
              },
              {
                label: t("reclaim.compressMenu"),
                onSelect: () =>
                  setReclaimDialog({
                    open: true,
                    mode: "archive",
                    rows: [row],
                  }),
              },
              ...(isCloudSyncPath(row.path)
                ? [
                    {
                      label: t("reclaim.evictCloudMenu"),
                      onSelect: () => void evictCloudRow(row),
                    },
                  ]
                : []),
              { separator: true },
              {
                label: t("inspector.trash"),
                icon: <TrashIcon size={14} />,
                danger: true,
                onSelect: () => void requestTrash([row]),
              },
            );
          }
          return (
            <ChildRow
              key={row.id}
              row={row}
              bytes={rowBytes(row, metric)}
              itemProps={getItemProps(index)}
              fraction={fraction}
              locale={locale}
              menuItems={menuItems}
              selected={selected}
              chartHovered={hoveredId === row.id}
              swatch={swatchById?.get(row.id)}
              onHover={
                onHoverId
                  ? (hovering) => onHoverId(hovering ? row.id : null)
                  : undefined
              }
              onSelect={(mode) => selectRowWith(row, mode)}
              onActivate={() => activateRow(row)}
              stage={
                readOnly
                  ? undefined
                  : {
                      queued: queuedIds.has(row.id),
                      carried: carriedIds.has(row.id),
                      onGrab: (event) => grabRow(event, row),
                    }
              }
            />
          );
        })}
        {children.data &&
        children.data.rows.length === 0 &&
        !children.isLoading ? (
          <div className="empty-inline">{t("inspector.noChildren")}</div>
        ) : null}
        {!sliced && children.data?.has_more ? (
          <TextButton
            type="button"
            className="show-more"
            onClick={() => setLimit((value) => value + 200)}
          >
            {t("inspector.showMore")}
          </TextButton>
        ) : null}
        {sliced && pageSlice?.moreGroup ? (
          <div
            className={cn(
              "child-row is-more-group",
              hoveredId === pageSlice.moreGroup.id && "is-chart-hovered",
            )}
            style={
              pageSlice.moreColor
                ? ({ "--row-swatch": pageSlice.moreColor } as CSSProperties)
                : undefined
            }
            role="listitem"
            onPointerEnter={() => onHoverId?.(pageSlice.moreGroup!.id)}
            onPointerLeave={() => onHoverId?.(null)}
          >
            <button
              type="button"
              className="child-main is-folder"
              onClick={pageSlice.moreGroup.onOpen}
            >
              <RowMark className="child-icon" tile>
                <StackIcon size={15} />
              </RowMark>
              <span className="child-copy">
                <span className="child-name">
                  {t("chart.otherShort", { count: pageSlice.moreGroup.count })}
                </span>
              </span>
              <SizeFigure
                className="child-figures"
                value={formatBytes(pageSlice.moreGroup.bytes, locale)}
                caption={formatPercent(
                  percentOf(pageSlice.moreGroup.bytes, total),
                  locale,
                )}
              />
              <CaretRightIcon size={14} className="rtl-flip child-chevron" />
              <span
                className="child-bar"
                style={{
                  inlineSize: `${Math.max(1.5, percentOf(pageSlice.moreGroup.bytes, total) * 100)}%`,
                  backgroundColor: pageSlice.moreColor,
                }}
              />
            </button>
          </div>
        ) : null}
        {hiddenSpace ? (
          <div className="child-row is-hidden-space" role="listitem">
            <Tooltip hint={t("coverage.hiddenHint")}>
              <button
                type="button"
                className="child-main"
                onClick={hiddenSpace.onOpen}
              >
                <RowMark className="child-icon" tile>
                  <WarningCircleIcon size={15} />
                </RowMark>
                <span className="child-copy">
                  <span className="child-name">
                    {t("coverage.hiddenTitle")}
                  </span>
                </span>
                <SizeFigure
                  className="child-figures"
                  value={formatBytes(hiddenSpace.bytes, locale)}
                />
                <CaretRightIcon size={14} className="rtl-flip child-chevron" />
              </button>
            </Tooltip>
          </div>
        ) : null}
      </div>

      {readOnly
        ? null
        : (() => {
            const trayNode = (
              <div
                ref={trayRef}
                className={cn(
                  "inspector-tray",
                  trayContainer && "is-floating",
                  queued.length > 0 && "is-filled",
                  (carry || chartCarrying) && "is-ready",
                  ((carry && overTray) || chartOverTray) && "is-over",
                )}
                aria-live="polite"
                onPointerOver={() => {
                  overTrayRef.current = true;
                  setOverTray(true);
                }}
                onPointerOut={(event) => {
                  if (
                    event.currentTarget.contains(event.relatedTarget as Node)
                  ) {
                    return;
                  }
                  overTrayRef.current = false;
                  setOverTray(false);
                }}
              >
                {queued.length === 0 ? (
                  <p className="inspector-tray-hint">
                    <span>{t("inspector.dropHint")}</span>
                  </p>
                ) : (
                  <>
                    <div className="inspector-tray-figure">
                      <strong>
                        {queued.length === 1
                          ? t("inspector.queuedOne")
                          : t("inspector.queuedMany", { count: queued.length })}
                      </strong>
                      <span>{formatBytes(queuedBytes, locale)}</span>
                    </div>
                    <div className="inspector-tray-actions">
                      <Select
                        className="compact"
                        value={trayMode}
                        onValueChange={(value) =>
                          setTrayModeOverride(value as TrayActionMode)
                        }
                        aria-label={t("inspector.collectorMode")}
                        options={[
                          { value: "trash", label: t("cleanup.modeTrash") },
                          {
                            value: "permanent",
                            label: t("cleanup.modePermanent"),
                          },
                          {
                            value: "offload",
                            label: t("reclaim.moveToFolderMenu"),
                          },
                          {
                            value: "archive",
                            label: t("reclaim.compressMenu"),
                          },
                        ]}
                      />
                      <TextButton
                        type="button"
                        onClick={() => setQueue({ scanId, rows: EMPTY_QUEUE })}
                        disabled={trash.isPending}
                      >
                        {t("common.clear")}
                      </TextButton>
                      <Button
                        size="sm"
                        variant={
                          trayMode === "offload" || trayMode === "archive"
                            ? "primary"
                            : "danger"
                        }
                        loading={trash.isPending}
                        onClick={() => {
                          if (
                            trayMode === "offload" ||
                            trayMode === "archive"
                          ) {
                            setReclaimDialog({
                              open: true,
                              mode: trayMode,
                              rows: queued,
                            });
                          } else {
                            void requestTrash(queued, trayMode);
                          }
                        }}
                      >
                        {t(
                          trayMode === "offload"
                            ? "reclaim.offloadAction"
                            : trayMode === "archive"
                              ? "reclaim.archiveAction"
                              : trayMode === "permanent"
                                ? "inspector.delete"
                                : "inspector.trash",
                        )}
                      </Button>
                    </div>
                  </>
                )}
              </div>
            );
            return trayContainer
              ? createPortal(trayNode, trayContainer)
              : trayNode;
          })()}
      {carry ? (
        <div className="carry-ghost" ref={ghostRef} aria-hidden="true">
          {carry.rows[0]?.is_dir ? (
            <FolderIcon size={14} />
          ) : (
            <FileIcon size={14} />
          )}
          <span dir="auto">
            {carry.rows.length === 1
              ? carry.rows[0]?.name
              : t("inspector.queuedMany", { count: carry.rows.length })}
          </span>
        </div>
      ) : null}
      <ReclaimDialog
        open={reclaimDialog.open}
        onOpenChange={(open) => setReclaimDialog((prev) => ({ ...prev, open }))}
        mode={reclaimDialog.mode}
        scanId={scanId}
        rows={reclaimDialog.rows}
        readOnly={readOnly}
        onCompleted={(result) => {
          if (result.trashed_originals) {
            setQueue({ scanId, rows: EMPTY_QUEUE });
          }
          void queryClient.invalidateQueries({
            queryKey: ["children", scanId],
          });
          void queryClient.invalidateQueries({ queryKey: ["layout", scanId] });
        }}
      />
    </aside>
  );
}

const ChildRow = memo(function ChildRow({
  row,
  bytes,
  itemProps,
  fraction,
  locale,
  menuItems,
  selected,
  chartHovered,
  swatch,
  onHover,
  onSelect,
  onActivate,
  stage,
}: ChildRowProps) {
  const { t } = useTranslation();
  const Icon = row.is_dir
    ? FolderIcon
    : row.kind === "symlink"
      ? LinkIcon
      : FileIcon;
  const choose = (event: ReactMouseEvent<HTMLElement>) =>
    onSelect(
      event.shiftKey
        ? "extend"
        : event.metaKey || event.ctrlKey
          ? "toggle"
          : "replace",
    );
  return (
    <div
      className={cn(
        "child-row",
        selected && "is-selected",
        chartHovered && "is-chart-hovered",
        stage?.queued && "is-queued",
        stage?.carried && "is-carried",
      )}
      style={swatch ? ({ "--row-swatch": swatch } as CSSProperties) : undefined}
      role="listitem"
      data-name={row.name}
      data-selected={selected ? "true" : "false"}
      onPointerEnter={() => onHover?.(true)}
      onPointerLeave={() => onHover?.(false)}
    >
      <ContextMenu items={menuItems}>
        <button
          type="button"
          className={cn("child-main", row.is_dir && "is-folder")}
          data-name={row.name}
          aria-pressed={selected}
          onClick={choose}
          onDoubleClick={onActivate}
          onContextMenu={() => {
            if (!selected) onSelect("replace");
          }}
          onPointerDown={stage?.onGrab}
          onDragStart={(event) => event.preventDefault()}
          aria-keyshortcuts={stage ? "Delete" : undefined}
          {...itemProps}
        >
          <RowMark className="child-icon" tile>
            <Icon size={15} />
          </RowMark>
          <span className="child-copy">
            <span className="child-name" dir="auto">
              {row.name}
            </span>
          </span>
          <SizeFigure
            className="child-figures"
            value={formatBytes(bytes, locale)}
            caption={formatPercent(fraction, locale)}
          />
          {row.is_dir ? (
            <CaretRightIcon size={14} className="rtl-flip child-chevron" />
          ) : (
            <ArrowUpRightIcon size={13} className="child-chevron" />
          )}
          <Tooltip
            hint={t("inspector.shareOfFolder", {
              percent: formatPercent(fraction, locale),
            })}
          >
            <span
              className="child-bar"
              style={{
                inlineSize: `${Math.max(1.5, fraction * 100)}%`,
                backgroundColor: swatch,
              }}
            />
          </Tooltip>
        </button>
      </ContextMenu>
    </div>
  );
});
