import {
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
  type ReactNode,
} from "react";
import { createPortal } from "react-dom";
import {
  keepPreviousData,
  useMutation,
  useQuery,
  useQueryClient,
} from "@tanstack/react-query";
import {
  ArrowUpRightIcon,
  CaretRightIcon,
  EyeIcon,
  FileIcon,
  FolderIcon,
  SortAscendingIcon,
  StackIcon,
  TrashIcon,
} from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { api } from "@/lib/api";
import { FILTER_SETTLE_MS } from "@/lib/chartFilter";
import { copyPaths } from "@/lib/clipboard";
import { registerCommand } from "@/lib/commands";
import { errorMessage } from "@/lib/errors";
import {
  cn,
  compactPath,
  formatBytes,
  formatCount,
  formatPercent,
  percentOf,
} from "@/lib/format";
import { DEFAULT_INSPECTOR_ROW_HEIGHT, fitItemCount } from "@/lib/moreGroup";
import { matchesModifier } from "@/lib/platform";
import { canQuickLook, previewPaths } from "@/lib/quickLook";
import { useScanActions } from "@/lib/scan-actions";
import {
  EMPTY_SELECTION,
  effectiveIds,
  pruneSelection,
  selectAll,
  selectRow,
  type SelectMode,
  type SelectionState,
} from "@/lib/selection";
import { fileTypeColor } from "@/charts/lenses";
import { useAppStore } from "@/lib/store";
import { useFeedback } from "@/lib/feedback";
import { useRowFeedback } from "@/lib/useRowFeedback";
import { useRevealLabel } from "@/lib/useNativeLabels";
import { useCleanupProgress } from "@/lib/useCleanupProgress";
import { useResolvedTheme } from "@/lib/useResolvedTheme";
import { useListNavigation } from "@/hooks/useListNavigation";
import RowFeedback from "@/components/RowFeedback";
import SectionFeedback from "@/components/SectionFeedback";
import type { ChartCarryDrop } from "@/charts/SunburstCanvas";
import type {
  ChartMetric,
  CleanupPlan,
  DeleteMode,
  ExtensionFileRow,
  ExtensionStat,
  NodeRow,
} from "@/lib/types";
import { useQueuedRows, useTrashQueue } from "./trashQueue";
import BrandIllustration from "@/components/BrandIllustration";
import Button from "@/components/Button";
import CleanupResultDialog, {
  type CleanupResultSummary,
} from "@/components/CleanupResultDialog";
import ContextMenu, { type ContextMenuEntry } from "@/components/ContextMenu";
import DeleteReviewDialog, {
  type DeleteReviewItem,
} from "@/components/DeleteReviewDialog";
import EmptyState from "@/components/EmptyState";
import LoadingState from "@/components/LoadingState";
import SearchField from "@/components/SearchField";
import Toolbar from "@/components/Toolbar";
import Select from "@/components/Select";
import TextButton from "@/components/TextButton";
import Tooltip from "@/components/Tooltip";
import SizeFigure from "@/components/SizeFigure";
import RowMark from "@/components/RowMark";

type ExtSort = "size" | "files" | "name";
type FileSort = "size" | "name" | "mtime";

interface StagedItem {
  id: number;
  name: string;
  path?: string;
  bytes: number;
  is_dir: boolean;
}

function toNodeRow(item: StagedItem): NodeRow {
  return {
    id: item.id,
    name: item.name,
    path: item.path ?? "",
    kind: item.is_dir ? "dir" : "file",
    is_dir: item.is_dir,
    size: item.bytes,
    allocated: item.bytes,
    file_count: item.is_dir ? 0 : 1,
    flags: 0,
    mtime: 0,
  };
}

const CARRY_INTENT = 8;

export interface ExtensionsPageSlice {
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
}

interface Props {
  scanId: string;
  focusId: number | null;
  revision: number;
  metric: ChartMetric;
  locale: string;
  activeExt: string | null;
  readOnly?: boolean;
  hoveredId?: number | null;
  onHoverId?: (id: number | null) => void;
  externalSelection?: { id: number | null; token: number } | null;
  onSelectionIdsChange?: (ids: number[]) => void;
  /** Reports the extension filter text, so the chart narrows to the same types. */
  onFilterChange?: (value: string) => void;
  /** Reports the filtered extensions, so a filtered chart can include them all. */
  onRowsChange?: (rows: ExtensionStat[]) => void;
  swatchById?: ReadonlyMap<number, string>;
  extIdByExt?: ReadonlyMap<string, number>;
  chartCarrying?: boolean;
  chartOverTray?: boolean;
  chartDrop?: (ChartCarryDrop & { token: number }) | null;
  trayContainer?: HTMLElement | null;
  onFitCountChange?: (count: number) => void;
  pageSlice?: ExtensionsPageSlice | null;
  onSelectExt: (ext: string | null) => void;
  onReveal: (path: string) => void;
  onOpenFolder: (folderId: number) => void;
}

const statBytes = (row: ExtensionStat, metric: ChartMetric) =>
  metric === "logical" ? row.logical : row.allocated;

const fileBytes = (row: ExtensionFileRow, metric: ChartMetric) =>
  metric === "logical" ? row.size : row.allocated;

export default function ExtensionsPanel({
  scanId,
  focusId,
  revision,
  metric,
  locale,
  activeExt,
  readOnly = false,
  hoveredId = null,
  onHoverId,
  externalSelection = null,
  onSelectionIdsChange,
  onFilterChange,
  onRowsChange,
  swatchById,
  extIdByExt,
  chartCarrying = false,
  chartOverTray = false,
  chartDrop = null,
  trayContainer = null,
  onFitCountChange,
  pageSlice = null,
  onSelectExt,
  onReveal,
  onOpenFolder,
}: Props) {
  const { t } = useTranslation();
  const queryClient = useQueryClient();

  const queuedRows = useQueuedRows(scanId);
  const addQueued = useTrashQueue((state) => state.add);
  const removeQueued = useTrashQueue((state) => state.remove);
  const clearQueued = useTrashQueue((state) => state.clear);
  const [carry, setCarry] = useState<{ rows: StagedItem[] } | null>(null);
  const [overTray, setOverTray] = useState(false);

  const trayRef = useRef<HTMLDivElement>(null);
  const overTrayRef = useRef(false);
  const ghostRef = useRef<HTMLDivElement>(null);
  const pointRef = useRef({ x: 0, y: 0 });
  const suppressClickRef = useRef(0);
  const droppedTokenRef = useRef<number | null>(null);
  const pressRef = useRef<{
    rows: StagedItem[];
    pointerId: number;
    x: number;
    y: number;
    active: boolean;
  } | null>(null);

  const queued = useMemo<StagedItem[]>(
    () =>
      queuedRows.map((row) => ({
        id: row.id,
        name: row.name,
        path: row.path || undefined,
        bytes: metric === "logical" ? row.size : row.allocated,
        is_dir: row.is_dir,
      })),
    [metric, queuedRows],
  );
  const queuedIds = useMemo(
    () => new Set(queued.map((item) => item.id)),
    [queued],
  );
  const carriedIds = useMemo(
    () => new Set(carry?.rows.map((item) => item.id) ?? []),
    [carry],
  );
  const queuedBytes = useMemo(
    () => queued.reduce((sum, item) => sum + item.bytes, 0),
    [queued],
  );

  const stageItems = useCallback(
    (items: StagedItem[]) => {
      if (readOnly || items.length === 0) return;
      addQueued(scanId, items.map(toNodeRow));
    },
    [addQueued, readOnly, scanId],
  );

  useLayoutEffect(() => {
    const ghost = ghostRef.current;
    if (!ghost) return;
    ghost.style.left = `${pointRef.current.x}px`;
    ghost.style.top = `${pointRef.current.y}px`;
  }, [carry]);

  const releaseLandsOnTray = useCallback((x: number, y: number) => {
    if (overTrayRef.current) return true;
    const box = trayRef.current?.getBoundingClientRect();
    if (!box) return false;
    return x >= box.left && x <= box.right && y >= box.top && y <= box.bottom;
  }, []);

  useEffect(() => {
    if (!chartDrop || chartDrop.token === droppedTokenRef.current) return;
    droppedTokenRef.current = chartDrop.token;
    if (readOnly) return;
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
    stageItems([
      {
        id: chartDrop.id,
        name: chartDrop.name,
        bytes: chartDrop.bytes,
        is_dir: chartDrop.is_dir,
      },
    ]);
  }, [chartDrop, readOnly, stageItems]);

  const grabFileRows = useCallback(
    (event: ReactPointerEvent<HTMLButtonElement>, items: StagedItem[]) => {
      if (
        readOnly ||
        event.button !== 0 ||
        event.pointerType === "touch" ||
        items.length === 0
      ) {
        return;
      }
      pressRef.current = {
        rows: items,
        pointerId: event.pointerId,
        x: event.clientX,
        y: event.clientY,
        active: false,
      };
    },
    [readOnly],
  );

  useEffect(() => {
    const drop = () => {
      pressRef.current = null;
      overTrayRef.current = false;
      setCarry(null);
      setOverTray(false);
    };
    const move = (event: PointerEvent) => {
      const current = pressRef.current;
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
      pointRef.current = { x: event.clientX, y: event.clientY };
      const ghost = ghostRef.current;
      if (!ghost) return;
      ghost.style.left = `${event.clientX}px`;
      ghost.style.top = `${event.clientY}px`;
    };
    const release = (event: PointerEvent) => {
      const current = pressRef.current;
      if (!current || current.pointerId !== event.pointerId) return;
      const carried = current.active;
      const droppedOnTray =
        carried && releaseLandsOnTray(event.clientX, event.clientY);
      drop();
      if (!carried) return;
      suppressClickRef.current = performance.now() + 300;
      if (droppedOnTray) stageItems(current.rows);
    };
    const cancel = (event: KeyboardEvent | PointerEvent) => {
      if (event instanceof KeyboardEvent && event.key !== "Escape") return;
      if (pressRef.current?.active) {
        suppressClickRef.current = performance.now() + 300;
      }
      drop();
    };
    const swallowClick = (event: MouseEvent) => {
      if (performance.now() >= suppressClickRef.current) return;
      const target = event.target;
      if (!(target instanceof Element) || !target.closest(".child-main")) {
        return;
      }
      event.preventDefault();
      event.stopPropagation();
    };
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
  }, [releaseLandsOnTray, stageItems]);

  const deleteMode = useAppStore((state) => state.deleteMode);
  const [deleteReview, setDeleteReview] = useState<{
    open: boolean;
    items: StagedItem[];
    plan: CleanupPlan | null;
    planItems: StagedItem[];
    error: string | null;
    executeError: string | null;
  }>({
    open: false,
    items: [],
    plan: null,
    planItems: [],
    error: null,
    executeError: null,
  });
  const [resultSummary, setResultSummary] =
    useState<CleanupResultSummary | null>(null);
  const [resultOpen, setResultOpen] = useState(false);

  const previewSeq = useRef(0);
  const previewDelete = useMutation({
    mutationFn: async (items: StagedItem[]) => {
      const plan = await api.cleanupPreview(
        scanId,
        items.map((item) => ({
          node_id: item.id,
          category: "manual" as const,
          safety: "review" as const,
        })),
      );
      if (plan.items.length === 0) throw new Error(t("inspector.broken"));
      return plan;
    },
    onMutate: () => ({ seq: ++previewSeq.current }),
    onSuccess: (plan, items, context) => {
      if (context?.seq !== previewSeq.current) return;
      setDeleteReview((prev) => ({
        ...prev,
        plan,
        planItems: items,
        error: null,
      }));
    },
    onError: (err, _items, context) => {
      if (context?.seq !== previewSeq.current) return;
      setDeleteReview((prev) => ({ ...prev, error: errorMessage(err) }));
    },
  });

  const trash = useMutation({
    mutationFn: async ({
      token,
      mode,
    }: {
      token: string;
      items: StagedItem[];
      mode: DeleteMode;
      beforeBytes: number;
    }) => api.cleanupExecute(token, mode, true),
    onSuccess: (result, { items, mode, beforeBytes }) => {
      setDeleteReview((prev) => ({
        ...prev,
        open: false,
        plan: null,
        planItems: [],
        executeError: null,
      }));
      setResultSummary({
        removed: result.removed,
        failed: result.failed,
        bytes: result.bytes,
        beforeBytes,
        mode,
        errors: result.errors,
      });
      setResultOpen(true);
      const failedPaths = new Set(result.errors.map((error) => error.path));
      removeQueued(
        scanId,
        items
          .filter((item) => !(item.path && failedPaths.has(item.path)))
          .map((item) => item.id),
      );
      void queryClient.invalidateQueries({ queryKey: ["scan", scanId] });
      void queryClient.invalidateQueries({ queryKey: ["layout", scanId] });
      void queryClient.invalidateQueries({ queryKey: ["children", scanId] });
      void queryClient.invalidateQueries({ queryKey: ["extensions", scanId] });
      void queryClient.invalidateQueries({
        queryKey: ["extensionFiles", scanId],
      });
      void queryClient.invalidateQueries({ queryKey: ["cleanupScan", scanId] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupActivity"] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupJournal"] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupReceipts"] });
      void queryClient.invalidateQueries({ queryKey: ["trashOverview"] });
      void queryClient.invalidateQueries({ queryKey: ["coverage", scanId] });
      void queryClient.invalidateQueries({ queryKey: ["history"] });
    },
    onError: (err) =>
      setDeleteReview((prev) => ({
        ...prev,
        executeError: errorMessage(err),
      })),
  });

  const cleanupProgress = useCleanupProgress(
    trash.isPending ? trash.variables?.token : undefined,
  );

  const previewMutate = previewDelete.mutate;
  const trashPending = trash.isPending;

  const requestTrash = useCallback(
    async (items: StagedItem[]) => {
      if (trashPending || items.length === 0) return;
      const list = [...items];
      setDeleteReview({
        open: true,
        items: list,
        plan: null,
        planItems: [],
        error: null,
        executeError: null,
      });
      previewMutate(list);
    },
    [previewMutate, trashPending],
  );

  const trayElement = readOnly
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
              if (event.currentTarget.contains(event.relatedTarget as Node)) {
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
                  <TextButton
                    type="button"
                    onClick={() => clearQueued(scanId)}
                    disabled={trash.isPending}
                  >
                    {t("common.clear")}
                  </TextButton>
                  <Button
                    size="sm"
                    variant="danger"
                    loading={trash.isPending}
                    onClick={() => void requestTrash(queued)}
                  >
                    {t(
                      deleteMode === "permanent"
                        ? "inspector.delete"
                        : "inspector.trash",
                    )}
                  </Button>
                </div>
              </>
            )}
          </div>
        );
        return trayContainer ? createPortal(trayNode, trayContainer) : trayNode;
      })();

  const ghostElement = carry ? (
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
  ) : null;

  const deleteReviewItems = useMemo<DeleteReviewItem[]>(() => {
    if (deleteReview.plan) {
      return deleteReview.plan.items.map((item) => ({
        key: `${item.node_id}-${item.path_b64}`,
        path: item.path,
        safety: item.safety,
        size: formatBytes(item.allocated, locale),
      }));
    }
    return deleteReview.items.map((item) => ({
      key: String(item.id),
      path: item.path || item.name,
      display: item.path ? undefined : item.name,
      safety: "review",
      size: formatBytes(item.bytes, locale),
    }));
  }, [deleteReview.items, deleteReview.plan, locale]);

  const deleteReviewTotalBytes =
    deleteReview.plan?.total_allocated ??
    deleteReview.items.reduce((sum, item) => sum + item.bytes, 0);

  const dialogsElement = (
    <>
      <DeleteReviewDialog
        open={deleteReview.open}
        onOpenChange={(open) =>
          setDeleteReview((prev) => ({
            ...prev,
            open,
            ...(open ? {} : { executeError: null }),
          }))
        }
        items={deleteReviewItems}
        totalBytes={deleteReviewTotalBytes}
        warnings={deleteReview.plan?.warnings ?? []}
        loading={previewDelete.isPending}
        error={deleteReview.error ?? deleteReview.executeError}
        onRetry={
          deleteReview.error
            ? () => previewMutate(deleteReview.items)
            : undefined
        }
        executing={trash.isPending}
        progress={cleanupProgress}
        initialMode={deleteMode}
        onExecute={(mode) => {
          if (!deleteReview.plan) return;
          setDeleteReview((prev) => ({ ...prev, executeError: null }));
          trash.mutate({
            token: deleteReview.plan.token,
            items: deleteReview.planItems,
            mode,
            beforeBytes: deleteReviewTotalBytes,
          });
        }}
      />
      <CleanupResultDialog
        open={resultOpen}
        onOpenChange={setResultOpen}
        summary={resultSummary}
      />
    </>
  );

  useEffect(() => {
    if (activeExt === null) onSelectionIdsChange?.([]);
  }, [activeExt, onSelectionIdsChange]);

  if (activeExt !== null) {
    return (
      <>
        <ExtensionFilesInspector
          scanId={scanId}
          focusId={focusId}
          revision={revision}
          metric={metric}
          locale={locale}
          ext={activeExt}
          readOnly={readOnly}
          hoveredId={hoveredId}
          onHoverId={onHoverId}
          externalSelection={externalSelection}
          onSelectionIdsChange={onSelectionIdsChange}
          swatchById={swatchById}
          queuedIds={queuedIds}
          carriedIds={carriedIds}
          carrying={Boolean(carry)}
          onGrabRows={grabFileRows}
          onStageItems={stageItems}
          onRequestTrash={(items) => void requestTrash(items)}
          onReveal={onReveal}
          onOpenFolder={onOpenFolder}
          tray={trayContainer ? null : trayElement}
        />
        {trayContainer ? trayElement : null}
        {ghostElement}
        {dialogsElement}
      </>
    );
  }

  return (
    <>
      <ExtensionsList
        scanId={scanId}
        focusId={focusId}
        revision={revision}
        metric={metric}
        locale={locale}
        hoveredId={hoveredId}
        onHoverId={onHoverId}
        swatchById={swatchById}
        extIdByExt={extIdByExt}
        onFitCountChange={onFitCountChange}
        onFilterChange={onFilterChange}
        onRowsChange={onRowsChange}
        pageSlice={pageSlice}
        onSelectExt={(ext) => onSelectExt(ext)}
        tray={trayContainer ? null : trayElement}
      />
      {trayContainer ? trayElement : null}
      {ghostElement}
      {dialogsElement}
    </>
  );
}

function ExtensionsList({
  scanId,
  focusId,
  revision,
  metric,
  locale,
  hoveredId,
  onHoverId,
  swatchById,
  extIdByExt,
  onFitCountChange,
  onFilterChange,
  onRowsChange,
  pageSlice,
  onSelectExt,
  tray,
}: {
  scanId: string;
  focusId: number | null;
  revision: number;
  metric: ChartMetric;
  locale: string;
  hoveredId: number | null;
  onHoverId?: (id: number | null) => void;
  swatchById?: ReadonlyMap<number, string>;
  extIdByExt?: ReadonlyMap<string, number>;
  onFitCountChange?: (count: number) => void;
  onFilterChange?: (value: string) => void;
  onRowsChange?: (rows: ExtensionStat[]) => void;
  pageSlice: ExtensionsPageSlice | null;
  onSelectExt: (ext: string) => void;
  tray: ReactNode;
}) {
  const { t } = useTranslation();
  const theme = useResolvedTheme();
  const [filter, setFilter] = useState("");
  const [settledFilter, setSettledFilter] = useState("");
  const [sort, setSort] = useState<ExtSort>("size");

  useEffect(() => {
    const timer = window.setTimeout(
      () => setSettledFilter(filter),
      FILTER_SETTLE_MS,
    );
    return () => window.clearTimeout(timer);
  }, [filter]);
  useEffect(() => {
    onFilterChange?.(settledFilter);
  }, [settledFilter, onFilterChange]);
  useEffect(() => () => onFilterChange?.(""), [onFilterChange]);

  const effectiveSort: ExtSort =
    pageSlice && pageSlice.offset > 0 ? "size" : sort;

  const query = useQuery({
    queryKey: ["extensions", scanId, focusId, metric, revision],
    queryFn: () => api.scanExtensions(scanId, focusId, metric, 500),
    enabled: Boolean(scanId),
    placeholderData: keepPreviousData,
  });

  const data = query.data;
  const sliced = Boolean(
    pageSlice &&
    filter.trim() === "" &&
    (pageSlice.offset > 0 || effectiveSort === "size"),
  );
  const totalBytes =
    sliced && pageSlice
      ? pageSlice.totalBytes
      : data
        ? metric === "logical"
          ? data.total_logical
          : data.total_allocated
        : 0;

  const rows = useMemo(() => {
    const entries = data?.entries ?? [];
    const needle = filter.trim().replace(/^\./, "").toLowerCase();
    const filtered = needle
      ? entries.filter((entry) =>
          (entry.ext || t("extensions.noExtension"))
            .toLowerCase()
            .includes(needle),
        )
      : entries;
    const copy = [...filtered];
    copy.sort((left, right) => {
      if (effectiveSort === "files") {
        return (
          right.files - left.files ||
          statBytes(right, metric) - statBytes(left, metric)
        );
      }
      if (effectiveSort === "name") {
        return left.ext.localeCompare(right.ext);
      }
      return (
        statBytes(right, metric) - statBytes(left, metric) ||
        right.files - left.files
      );
    });
    return copy;
  }, [data?.entries, effectiveSort, filter, metric, t]);
  useEffect(() => {
    onRowsChange?.(rows);
  }, [rows, onRowsChange]);

  const visibleRows = useMemo(
    () =>
      sliced && pageSlice
        ? rows.slice(pageSlice.offset, pageSlice.offset + pageSlice.limit)
        : rows,
    [pageSlice, rows, sliced],
  );

  const { containerRef, onKeyDown, getItemProps } =
    useListNavigation<HTMLDivElement>({
      itemSelector: ".ext-row-main",
      count: visibleRows.length,
      roving: true,
    });

  useEffect(() => {
    if (!onFitCountChange) return;
    const list = containerRef.current;
    if (!list) return;
    let lastReported: number | null = null;
    const measure = () => {
      const style = window.getComputedStyle(list);
      const padBottom = Number.parseFloat(style.paddingBottom) || 0;
      const gap = Number.parseFloat(style.rowGap) || 0;
      const available = list.clientHeight - padBottom;
      const sample = list.querySelector<HTMLElement>(".child-row");
      const rowHeight =
        sample && sample.offsetHeight >= 28
          ? sample.offsetHeight
          : DEFAULT_INSPECTOR_ROW_HEIGHT;
      const fit = fitItemCount(available, rowHeight, 0, gap);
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
  }, [containerRef, onFitCountChange, visibleRows.length]);

  return (
    <aside
      className="inspector extensions-panel"
      aria-label={t("extensions.title")}
    >
      <Toolbar
        variant="inline"
        className="inspector-toolbar ext-controls-toolbar"
      >
        <SearchField
          value={filter}
          onChange={setFilter}
          placeholder={t("extensions.filterPlaceholder")}
          label={t("extensions.filterPlaceholder")}
          clearLabel={t("common.clear")}
          containerClassName="ext-filter-search"
        />
        <div className="inspector-sort">
          <Select
            icon={SortAscendingIcon}
            className="compact"
            value={effectiveSort}
            onValueChange={(value) => {
              const next = value as ExtSort;
              setSort(next);
              if (next !== "size" && pageSlice && pageSlice.offset > 0) {
                pageSlice.onExitGroup?.();
              }
            }}
            aria-label={t("inspector.sort")}
            options={[
              { value: "size", label: t("inspector.size") },
              { value: "files", label: t("extensions.sortFiles") },
              { value: "name", label: t("inspector.sortName") },
            ]}
          />
        </div>
      </Toolbar>

      <SectionFeedback anchor="extensions-cleanup" />
      <SectionFeedback anchor="extensions-copy" />

      {query.isLoading ? (
        <div className="child-list ext-list">
          <LoadingState rows={7} label={t("inspector.loading")} />
        </div>
      ) : query.isError ? (
        <div className="child-list ext-list">
          <p className="form-error">{errorMessage(query.error)}</p>
        </div>
      ) : visibleRows.length === 0 ? (
        <EmptyState
          illustration={<BrandIllustration kind="search-empty" />}
          title={t("extensions.empty")}
          action={
            filter
              ? { label: t("common.clear"), onClick: () => setFilter("") }
              : undefined
          }
        />
      ) : (
        <div
          className={cn("child-list ext-list", sliced && "is-sliced")}
          role="list"
          ref={containerRef}
          onKeyDown={onKeyDown}
        >
          {visibleRows.map((row, index) => {
            const bytes = statBytes(row, metric);
            const share = percentOf(bytes, totalBytes || 1);
            const label = row.ext ? `.${row.ext}` : t("extensions.noExtension");
            const chartNodeId = extIdByExt?.get(row.ext);
            const color =
              (chartNodeId !== undefined
                ? swatchById?.get(chartNodeId)
                : undefined) ?? fileTypeColor(row.file_type, theme);
            const chartHovered =
              chartNodeId !== undefined && hoveredId === chartNodeId;
            return (
              <div
                key={row.ext || "__none__"}
                className={cn(
                  "child-row ext-row",
                  chartHovered && "is-chart-hovered",
                )}
                style={{ "--row-swatch": color } as CSSProperties}
                role="listitem"
                data-name={label}
                onPointerEnter={() => {
                  if (chartNodeId !== undefined) onHoverId?.(chartNodeId);
                }}
                onPointerLeave={() => {
                  if (chartNodeId !== undefined) onHoverId?.(null);
                }}
              >
                <button
                  type="button"
                  className="child-main is-folder ext-row-main"
                  data-index={index}
                  data-name={label}
                  onClick={() => onSelectExt(row.ext)}
                  {...getItemProps(index)}
                >
                  <RowMark className="child-icon" tile>
                    <span
                      className="ext-swatch"
                      style={{ backgroundColor: color }}
                    />
                  </RowMark>
                  <span className="child-copy">
                    <span className="child-name" dir="ltr">
                      {label}
                    </span>
                    <span className="ext-meta">
                      {t(`types.${row.file_type}`)} ·{" "}
                      {t("extensions.fileCount", {
                        count: row.files,
                        formatted: formatCount(row.files, locale),
                      })}
                    </span>
                  </span>
                  <SizeFigure
                    className="child-figures"
                    value={formatBytes(bytes, locale)}
                    caption={formatPercent(share, locale)}
                  />
                  <CaretRightIcon
                    size={14}
                    className="rtl-flip child-chevron"
                    aria-hidden="true"
                  />
                  <Tooltip
                    hint={t("inspector.shareOfFolder", {
                      percent: formatPercent(share, locale),
                    })}
                  >
                    <span
                      className="child-bar"
                      style={{
                        inlineSize: `${Math.max(1.5, share * 100)}%`,
                        backgroundColor: color,
                      }}
                    />
                  </Tooltip>
                </button>
              </div>
            );
          })}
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
                    {t("chart.otherShort", {
                      count: pageSlice.moreGroup.count,
                    })}
                  </span>
                </span>
                <SizeFigure
                  className="child-figures"
                  value={formatBytes(pageSlice.moreGroup.bytes, locale)}
                  caption={formatPercent(
                    percentOf(pageSlice.moreGroup.bytes, totalBytes || 1),
                    locale,
                  )}
                />
                <CaretRightIcon size={14} className="rtl-flip child-chevron" />
                <span
                  className="child-bar"
                  style={{
                    inlineSize: `${Math.max(1.5, percentOf(pageSlice.moreGroup.bytes, totalBytes || 1) * 100)}%`,
                    backgroundColor: pageSlice.moreColor,
                  }}
                />
              </button>
            </div>
          ) : null}
          {!sliced && data?.truncated ? (
            <div className="empty-inline">{t("extensions.truncated")}</div>
          ) : null}
        </div>
      )}
      {tray}
    </aside>
  );
}

function ExtensionFilesInspector({
  scanId,
  focusId,
  revision,
  metric,
  locale,
  ext,
  readOnly,
  hoveredId,
  onHoverId,
  externalSelection,
  onSelectionIdsChange,
  swatchById,
  queuedIds,
  carriedIds,
  carrying,
  onGrabRows,
  onStageItems,
  onRequestTrash,
  onReveal,
  onOpenFolder,
  tray,
}: {
  scanId: string;
  focusId: number | null;
  revision: number;
  metric: ChartMetric;
  locale: string;
  ext: string;
  readOnly: boolean;
  hoveredId: number | null;
  onHoverId?: (id: number | null) => void;
  externalSelection: { id: number | null; token: number } | null;
  onSelectionIdsChange?: (ids: number[]) => void;
  swatchById?: ReadonlyMap<number, string>;
  queuedIds: ReadonlySet<number>;
  carriedIds: ReadonlySet<number>;
  carrying: boolean;
  onGrabRows: (
    event: ReactPointerEvent<HTMLButtonElement>,
    items: StagedItem[],
  ) => void;
  onStageItems: (items: StagedItem[]) => void;
  onRequestTrash: (items: StagedItem[]) => void;
  onReveal: (path: string) => void;
  onOpenFolder: (folderId: number) => void;
  tray: ReactNode;
}) {
  const { t } = useTranslation();
  const theme = useResolvedTheme();
  const platform = useAppStore((state) => state.platform);
  const feedback = useFeedback();
  const rowFeedback = useRowFeedback<number>();
  const revealLabel = useRevealLabel();
  const [sort, setSort] = useState<FileSort>("size");
  const [filter, setFilter] = useState("");
  const [settledFilter, setSettledFilter] = useState("");
  const [limit, setLimit] = useState(100);
  const [selection, setSelection] = useState<SelectionState>(EMPTY_SELECTION);
  const externalSelectionToken = useRef(0);

  useEffect(() => {
    const timer = window.setTimeout(
      () => setSettledFilter(filter),
      FILTER_SETTLE_MS,
    );
    return () => window.clearTimeout(timer);
  }, [filter]);

  useEffect(() => {
    setLimit(100);
    setFilter("");
    setSettledFilter("");
    setSelection(EMPTY_SELECTION);
  }, [ext, focusId]);

  const query = useQuery({
    queryKey: [
      "extensionFiles",
      scanId,
      focusId,
      ext,
      sort,
      metric,
      limit,
      settledFilter,
      revision,
    ],
    queryFn: () =>
      api.scanExtensionFiles(
        scanId,
        focusId,
        ext,
        sort,
        metric,
        0,
        limit,
        settledFilter,
      ),
    enabled: Boolean(scanId),
    placeholderData: keepPreviousData,
  });

  const data = query.data;
  const rows = useMemo(() => data?.rows ?? [], [data?.rows]);
  const order = useMemo(() => rows.map((row) => row.id), [rows]);
  const rowsById = useMemo(
    () => new Map(rows.map((row) => [row.id, row])),
    [rows],
  );
  const totalBytes = data
    ? metric === "logical"
      ? data.total_logical
      : data.total_allocated
    : 0;
  const extLabel = ext ? `.${ext}` : t("extensions.noExtension");

  const { containerRef, onKeyDown, getItemProps, activeIndex } =
    useListNavigation<HTMLDivElement>({
      itemSelector: ".ext-file-main",
      count: rows.length,
      roving: true,
    });

  const selectedSet = useMemo(() => new Set(selection.ids), [selection.ids]);
  const focusedId = order[Math.min(activeIndex, order.length - 1)];
  const actedIds = useMemo(
    () => effectiveIds(selection, order, focusedId),
    [selection, order, focusedId],
  );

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

  const selectRowWith = useCallback(
    (row: ExtensionFileRow, mode: SelectMode) => {
      setSelection((current) => selectRow(current, order, row.id, mode));
    },
    [order],
  );

  const toStaged = useCallback(
    (row: ExtensionFileRow): StagedItem => ({
      id: row.id,
      name: row.name,
      path: row.path,
      bytes: fileBytes(row, metric),
      is_dir: false,
    }),
    [metric],
  );

  const stagedForIds = useCallback(
    (ids: number[]) =>
      ids
        .map((id) => rowsById.get(id))
        .filter((row): row is ExtensionFileRow => Boolean(row))
        .map(toStaged),
    [rowsById, toStaged],
  );

  const copyRows = useCallback(
    async (ids: number[]) => {
      const picked = ids
        .map((id) => rowsById.get(id))
        .filter((row): row is ExtensionFileRow => Boolean(row));
      if (picked.length === 0) return;
      const written = await copyPaths(picked.map((row) => row.path));
      if (!written) return;
      const notice = {
        tone: "success" as const,
        title:
          picked.length === 1
            ? t("common.pathCopied")
            : t("common.pathsCopied", { count: picked.length }),
        message: picked.length === 1 ? picked[0]!.name : undefined,
      };
      if (picked.length === 1) rowFeedback.report(picked[0]!.id, notice);
      else feedback.notifySection("extensions-copy", notice);
    },
    [feedback, rowFeedback, rowsById, t],
  );

  const previewRow = useCallback(
    (row: ExtensionFileRow, group?: number[]) => {
      const ids = group?.includes(row.id) ? group : [row.id];
      const items = ids
        .map((id) => rowsById.get(id))
        .filter((item): item is ExtensionFileRow => item !== undefined);
      if (items.length === 0) return;
      const index = Math.max(
        items.findIndex((item) => item.id === row.id),
        0,
      );
      void previewPaths(
        items.map((item) => item.path),
        index,
      ).catch((error) =>
        rowFeedback.report(row.id, {
          tone: "error",
          title: t("errors.generic"),
          message: errorMessage(error),
        }),
      );
    },
    [rowFeedback, rowsById, t],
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

  useEffect(() => {
    const disposers = [
      registerCommand("quick-look", () => {
        const first = actedRef.current[0];
        const row = first === undefined ? undefined : rowsById.get(first);
        if (row && !readOnly && canQuickLook()) {
          previewRow(row, actedRef.current);
        }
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
        const picked = stagedForIds(actedRef.current);
        if (picked.length > 0) onRequestTrash(picked);
      }),
    ];
    return () => disposers.forEach((dispose) => dispose());
  }, [
    copyRows,
    onRequestTrash,
    onReveal,
    previewRow,
    readOnly,
    rowsById,
    stagedForIds,
  ]);

  const handleKeyDown = useCallback(
    (event: ReactKeyboardEvent<HTMLDivElement>) => {
      onKeyDown(event);
      if (event.defaultPrevented) return;
      const target = event.target;
      const onRow =
        target instanceof Element && Boolean(target.closest(".ext-file-main"));
      const mod = matchesModifier(event, platform);
      const row =
        focusedId === undefined ? null : (rowsById.get(focusedId) ?? null);

      if (event.key === "Escape" && selection.ids.length > 0) {
        event.preventDefault();
        setSelection(EMPTY_SELECTION);
        return;
      }
      if (!onRow) return;

      if (mod && event.key.toLowerCase() === "a") {
        event.preventDefault();
        setSelection(selectAll(order));
        return;
      }
      if (event.key === "Enter" && !mod && !event.altKey) {
        if (!row) return;
        event.preventDefault();
        if (!readOnly) onReveal(row.path);
        else onOpenFolder(row.parent_id);
        return;
      }
      if (event.key === " " && !mod && !event.altKey) {
        if (!row || readOnly || !canQuickLook()) return;
        event.preventDefault();
        previewRow(row, actedIds);
        return;
      }
      if (event.key === "Delete" && !readOnly && actedIds.length > 0) {
        event.preventDefault();
        onStageItems(stagedForIds(actedIds));
      }
    },
    [
      actedIds,
      focusedId,
      onKeyDown,
      onOpenFolder,
      onReveal,
      onStageItems,
      order,
      platform,
      previewRow,
      readOnly,
      rowsById,
      selection.ids.length,
      stagedForIds,
    ],
  );

  const buildMenu = (row: ExtensionFileRow): ContextMenuEntry[] => {
    const groupIds = selectedSet.has(row.id) ? actedIds : [row.id];
    const entries: ContextMenuEntry[] = [];
    if (!readOnly) {
      entries.push(
        {
          label: t("common.open"),
          onSelect: () =>
            void api.openPath(row.path).catch((err) =>
              rowFeedback.report(row.id, {
                tone: "error",
                title: t("errors.pathMissing"),
                message: errorMessage(err),
              }),
            ),
        },
        {
          label: revealLabel,
          onSelect: () => onReveal(row.path),
        },
      );
      if (canQuickLook()) {
        entries.push({
          label: t("common.quickLook"),
          icon: <EyeIcon size={14} />,
          onSelect: () => previewRow(row, groupIds),
        });
      }
    }
    entries.push({
      label: t("extensions.openFolder"),
      onSelect: () => onOpenFolder(row.parent_id),
    });
    entries.push({
      label: t("shortcuts.copyPath"),
      onSelect: () => void copyRows(groupIds),
    });
    if (!readOnly) {
      entries.push({ separator: true });
      entries.push({
        label: t("inspector.trash"),
        icon: <TrashIcon size={14} />,
        danger: true,
        onSelect: () => onRequestTrash(stagedForIds(groupIds)),
      });
    }
    return entries;
  };

  return (
    <aside
      className={cn("inspector extensions-panel", carrying && "is-carrying")}
      aria-label={`${t("extensions.title")} — ${extLabel}`}
    >
      <Toolbar
        variant="inline"
        className="inspector-toolbar ext-controls-toolbar"
      >
        <SearchField
          value={filter}
          onChange={setFilter}
          placeholder={t("extensions.filterFiles")}
          label={t("extensions.filterFiles")}
          clearLabel={t("common.clear")}
          containerClassName="ext-filter-search"
        />
        <div className="inspector-sort">
          <Select
            icon={SortAscendingIcon}
            className="compact"
            value={sort}
            onValueChange={(value) => setSort(value as FileSort)}
            aria-label={t("inspector.sort")}
            options={[
              { value: "size", label: t("inspector.size") },
              { value: "name", label: t("inspector.sortName") },
              { value: "mtime", label: t("inspector.sortMtime") },
            ]}
          />
        </div>
      </Toolbar>

      <SectionFeedback anchor="extensions-cleanup" />
      <SectionFeedback anchor="extensions-copy" />

      {query.isLoading ? (
        <div className="child-list ext-list">
          <LoadingState rows={7} label={t("inspector.loading")} />
        </div>
      ) : query.isError ? (
        <div className="child-list ext-list">
          <p className="form-error">{errorMessage(query.error)}</p>
        </div>
      ) : rows.length === 0 ? (
        <EmptyState
          illustration={<BrandIllustration kind="search-empty" />}
          title={t("extensions.emptyFiles")}
          action={
            filter
              ? { label: t("common.clear"), onClick: () => setFilter("") }
              : undefined
          }
        />
      ) : (
        <div
          className="child-list ext-list"
          role="list"
          ref={containerRef}
          onKeyDown={handleKeyDown}
        >
          {rows.map((row, index) => {
            const bytes = fileBytes(row, metric);
            const share = percentOf(bytes, totalBytes || 1);
            const color =
              swatchById?.get(row.id) ?? fileTypeColor(row.file_type, theme);
            const selected = selectedSet.has(row.id);
            const choose = (event: ReactMouseEvent<HTMLButtonElement>) => {
              event.currentTarget.focus({ preventScroll: true });
              selectRowWith(
                row,
                event.shiftKey
                  ? "extend"
                  : event.metaKey || event.ctrlKey
                    ? "toggle"
                    : "replace",
              );
            };
            const grabGroup = (event: ReactPointerEvent<HTMLButtonElement>) => {
              const group = actedIds.includes(row.id)
                ? stagedForIds(actedIds)
                : [toStaged(row)];
              onGrabRows(event, group);
            };
            return (
              <div
                key={row.id}
                className={cn(
                  "child-row",
                  hoveredId === row.id && "is-chart-hovered",
                  selected && "is-selected",
                  queuedIds.has(row.id) && "is-queued",
                  carriedIds.has(row.id) && "is-carried",
                )}
                style={{ "--row-swatch": color } as CSSProperties}
                role="listitem"
                data-name={row.name}
                data-selected={selected ? "true" : "false"}
                onPointerEnter={() => onHoverId?.(row.id)}
                onPointerLeave={() => onHoverId?.(null)}
              >
                <ContextMenu items={buildMenu(row)}>
                  <button
                    type="button"
                    className="child-main ext-file-main"
                    data-index={index}
                    data-name={row.name}
                    aria-pressed={selected}
                    aria-keyshortcuts={readOnly ? undefined : "Delete"}
                    onClick={choose}
                    onDoubleClick={() => {
                      if (!readOnly) onReveal(row.path);
                      else onOpenFolder(row.parent_id);
                    }}
                    onContextMenu={() => {
                      if (!selected) selectRowWith(row, "replace");
                    }}
                    onPointerDown={readOnly ? undefined : grabGroup}
                    onDragStart={(event) => event.preventDefault()}
                    {...getItemProps(index)}
                  >
                    <RowMark className="child-icon" tile>
                      <FileIcon size={15} />
                    </RowMark>
                    <span className="child-copy">
                      <span className="child-name" dir="auto">
                        {row.name}
                      </span>
                      <span className="ext-meta ext-file-path" dir="ltr">
                        {compactPath(row.path, 48)}
                      </span>
                    </span>
                    <SizeFigure
                      className="child-figures"
                      value={formatBytes(bytes, locale)}
                      caption={formatPercent(share, locale)}
                    />
                    <ArrowUpRightIcon
                      size={13}
                      className="child-chevron"
                      aria-hidden="true"
                    />
                    <Tooltip
                      hint={t("inspector.shareOfFolder", {
                        percent: formatPercent(share, locale),
                      })}
                    >
                      <span
                        className="child-bar"
                        style={{
                          inlineSize: `${Math.max(1.5, share * 100)}%`,
                          backgroundColor: color,
                        }}
                      />
                    </Tooltip>
                  </button>
                </ContextMenu>
                <RowFeedback
                  feedback={rowFeedback.items.get(row.id) ?? null}
                  onDismiss={() => rowFeedback.clear(row.id)}
                />
              </div>
            );
          })}
          {data?.has_more ? (
            <TextButton
              type="button"
              className="show-more"
              onClick={() => setLimit((current) => current + 100)}
            >
              {t("inspector.showMore")}
            </TextButton>
          ) : null}
        </div>
      )}
      {tray}
    </aside>
  );
}
