import {
  memo,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type KeyboardEvent as ReactKeyboardEvent,
  type MouseEvent as ReactMouseEvent,
  type PointerEvent as ReactPointerEvent,
} from "react";
import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { FILTER_SETTLE_MS, toScanFilterClauses } from "@/lib/chartFilter";
import {
  ArrowUpRightIcon,
  CaretRightIcon,
  FileIcon,
  FolderIcon,
  LinkIcon,
  SortAscendingIcon,
  StackIcon,
  WarningCircleIcon,
} from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { api } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { cn, formatBytes, formatPercent, percentOf } from "@/lib/format";
import type { ChartMetric, LayoutNode, NodeRow, SortKey } from "@/lib/types";
import { useListNavigation } from "@/hooks/useListNavigation";
import { matchesModifier } from "@/lib/platform";
import { canQuickLook } from "@/lib/quickLook";
import {
  EMPTY_SELECTION,
  effectiveIds,
  pruneSelection,
  selectRow,
  type SelectMode,
  type SelectionState,
} from "@/lib/selection";
import { useAppStore } from "@/lib/store";
import type { ContextMenuEntry } from "@/components/ContextMenu";
import ContextMenu from "@/components/ContextMenu";
import SearchField from "@/components/SearchField";
import Select from "@/components/Select";
import Toolbar from "@/components/Toolbar";
import Tooltip from "@/components/Tooltip";
import TextButton from "@/components/TextButton";

import {
  DEFAULT_INSPECTOR_ROW_HEIGHT,
  FILTER_MORE_NODE_ID,
  fitItemCount,
  type FilteredRemainder,
} from "@/lib/moreGroup";
import type { ChartCarryDrop } from "@/charts/SunburstCanvas";
import LoadingState from "@/components/LoadingState";
import SizeFigure from "@/components/SizeFigure";
import RowMark from "@/components/RowMark";
import TrashTray from "./TrashTray";
import { useQueuedRows, useTrashQueue } from "./trashQueue";
import { rowBytes, useRowActions, useRowCommands } from "./useRowActions";
import {
  useFeedback,
  type FeedbackItem,
  type FeedbackNotice,
} from "@/lib/feedback";
import { useRowFeedback } from "@/lib/useRowFeedback";
import RowFeedback from "@/components/RowFeedback";
import { useRowCarry } from "./useRowCarry";

/** The settled filter text and the listing it answered with. */
export interface InspectorFilterState {
  text: string;
  rows: NodeRow[];
  /** Matches the capped listing folds into the chart's remainder slice. */
  remainder: FilteredRemainder | null;
}

interface Props {
  scanId: string;
  focus: LayoutNode;
  /** The chart's size metric: the list reads and orders by the same bytes. */
  metric: ChartMetric;
  locale: string;
  onFocus: (id: number) => void;
  hoveredId?: number | null;
  onHoverId?: (id: number | null) => void;
  externalSelection?: { id: number | null; token: number } | null;
  onSelectionIdsChange?: (ids: number[]) => void;
  /** Reports the settled filter and its matches together, so the chart narrows once. */
  onFilterChange?: (filter: InspectorFilterState) => void;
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
  /** The row's own inline report, when it has one. */
  feedback?: FeedbackItem | null;
  onDismissFeedback?: () => void;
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
  hoveredId = null,
  onHoverId,
  externalSelection = null,
  onSelectionIdsChange,
  onFilterChange,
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
  const [settledFilter, setSettledFilter] = useState("");
  const [limit, setLimit] = useState(120);
  const [showAllMatches, setShowAllMatches] = useState(false);
  useEffect(() => {
    const timer = window.setTimeout(
      () => setSettledFilter(filterText),
      FILTER_SETTLE_MS,
    );
    return () => window.clearTimeout(timer);
  }, [filterText]);
  const settledTrimmed = settledFilter.trim();
  const clauses = useMemo(
    () => toScanFilterClauses(settledTrimmed),
    [settledTrimmed],
  );
  const filtering = clauses.length > 0;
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
    setSettledFilter("");
    setShowAllMatches(false);
  }, [scope]);
  useEffect(() => {
    setShowAllMatches(false);
  }, [filterText]);
  useEffect(
    () => () => onFilterChange?.({ text: "", rows: [], remainder: null }),
    [onFilterChange],
  );
  const queued = useQueuedRows(scanId);
  const addQueued = useTrashQueue((state) => state.add);
  const children = useQuery({
    queryKey: [
      "children",
      scanId,
      queryNodeId,
      sortParam,
      queryOffset,
      queryLimit,
      clauses,
    ],
    queryFn: () =>
      filtering
        ? api.scanChildrenFiltered(
            scanId,
            queryNodeId,
            clauses,
            metric,
            sortParam,
            queryOffset,
            queryLimit,
          )
        : api.scanChildren(
            scanId,
            queryNodeId,
            sortParam,
            queryOffset,
            queryLimit,
          ),
    staleTime: 3_000,
    placeholderData: keepPreviousData,
  });
  const total =
    (sliced
      ? pageSlice!.totalBytes
      : metric === "logical"
        ? focus.size
        : focus.allocated) || 1;
  const droppedToken = useRef(0);
  const platform = useAppStore((state) => state.platform);
  const { containerRef, onKeyDown, getItemProps, activeIndex } =
    useListNavigation<HTMLDivElement>({
      itemSelector: ".child-main",
      roving: true,
    });
  const hasHiddenRow = Boolean(hiddenSpace);
  const feedback = useFeedback();
  const rowFeedback = useRowFeedback<number>();
  const onRowFeedback = useCallback(
    (rows: readonly NodeRow[], notice: FeedbackNotice) => {
      if (rows.length === 1) rowFeedback.report(rows[0]!.id, notice);
      else feedback.notify(notice);
    },
    [feedback, rowFeedback],
  );
  const actions = useRowActions({
    scanId,
    metric,
    locale,
    readOnly,
    onFocus,
    onFeedback: onRowFeedback,
  });
  const queueRows = useCallback(
    (rows: NodeRow[]) => addQueued(scanId, rows),
    [addQueued, scanId],
  );
  const carry = useRowCarry(".child-main", queueRows);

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
      const fit = fitItemCount(available, rowHeight, hasHiddenRow ? 1 : 0, gap);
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

  const rows = children.data?.rows;
  const filterCap =
    filtering && pageSlice ? Math.max(1, pageSlice.limit) : null;
  const visibleRows = useMemo(() => {
    const all = rows ?? [];
    return filterCap !== null && !showAllMatches
      ? all.slice(0, filterCap)
      : all;
  }, [rows, filterCap, showAllMatches]);
  const matchedBytes = children.data?.total_bytes ?? null;
  const shownBytes = useMemo(
    () => visibleRows.reduce((sum, row) => sum + rowBytes(row, metric), 0),
    [visibleRows, metric],
  );
  const hiddenMatches =
    filterCap !== null && matchedBytes !== null && children.data
      ? Math.max(0, children.data.total - visibleRows.length)
      : 0;
  const hiddenBytes =
    matchedBytes === null ? 0 : Math.max(0, matchedBytes - shownBytes);
  const filterCapped = filtering && !showAllMatches && hiddenMatches > 0;
  const hiddenIds = useMemo(
    () =>
      filterCapped
        ? (rows ?? []).slice(filterCap ?? 0).map((row) => row.id)
        : [],
    [filterCapped, filterCap, rows],
  );
  useEffect(() => {
    if (!onFilterChange || filtering) return;
    onFilterChange({ text: settledFilter, rows: [], remainder: null });
  }, [onFilterChange, filtering, settledFilter]);
  useEffect(() => {
    if (!onFilterChange || !filtering || !children.data) return;
    onFilterChange({
      text: settledFilter,
      rows: children.data.rows,
      remainder: filterCapped
        ? { ids: hiddenIds, count: hiddenMatches, bytes: hiddenBytes }
        : null,
    });
  }, [
    onFilterChange,
    filtering,
    settledFilter,
    children.data,
    filterCapped,
    hiddenIds,
    hiddenMatches,
    hiddenBytes,
  ]);
  const order = useMemo(() => visibleRows.map((row) => row.id), [visibleRows]);
  const rowsById = useMemo(
    () => new Map(visibleRows.map((row) => [row.id, row])),
    [visibleRows],
  );
  const revealMatches = useCallback(() => {
    setShowAllMatches(true);
    const totalMatches = children.data?.total ?? 0;
    if (totalMatches > limit) setLimit(totalMatches);
  }, [children.data?.total, limit]);
  const [selection, setSelection] = useState<SelectionState>(EMPTY_SELECTION);
  const selectedSet = useMemo(() => new Set(selection.ids), [selection.ids]);
  const externalSelectionToken = useRef(0);
  const focusedId = activeIndex < order.length ? order[activeIndex] : undefined;
  const actedIds = useMemo(
    () => effectiveIds(selection, order, focusedId),
    [selection, order, focusedId],
  );
  const pickRows = useCallback(
    (ids: readonly number[]) =>
      ids
        .map((id) => rowsById.get(id))
        .filter((row): row is NodeRow => Boolean(row)),
    [rowsById],
  );
  const actedRows = useCallback(() => pickRows(actedIds), [actedIds, pickRows]);
  useRowCommands(actions, order.length > 0, actedRows);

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

  const { activate: activateRow, preview } = actions;

  const selectRowWith = useCallback(
    (row: NodeRow, mode: SelectMode) => {
      setSelection((current) => selectRow(current, order, row.id, mode));
    },
    [order],
  );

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
        const rows = pickRows(actedIds);
        void preview(rows.length > 0 ? rows : [row]);
        return;
      }
      if (event.key === "Delete" && !readOnly && row && actedIds.length > 0) {
        event.preventDefault();
        queueRows(pickRows(actedIds));
      }
    },
    [
      activateRow,
      actedIds,
      focusedId,
      onKeyDown,
      pickRows,
      platform,
      preview,
      queueRows,
      readOnly,
      rowsById,
      selection.ids.length,
    ],
  );

  useEffect(() => {
    if (!chartDrop || chartDrop.token === droppedToken.current) return;
    droppedToken.current = chartDrop.token;
    const box = carry.trayRef.current?.getBoundingClientRect();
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
      path: "",
      kind: chartDrop.is_dir ? "dir" : "file",
      size: chartDrop.bytes,
      allocated: chartDrop.bytes,
      mtime: 0,
      file_count: chartDrop.is_dir ? 0 : 1,
      flags: 0,
      is_dir: chartDrop.is_dir,
    };
    queueRows([staged]);
  }, [carry.trayRef, chartDrop, queueRows, rowsById]);

  const { grab } = carry;
  const grabRow = useCallback(
    (event: ReactPointerEvent<HTMLButtonElement>, row: NodeRow) => {
      grab(event, actedIds.includes(row.id) ? pickRows(actedIds) : [row]);
    },
    [actedIds, grab, pickRows],
  );

  return (
    <aside
      className={cn("inspector", carry.carrying && "is-carrying")}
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
        className={cn("child-list", (sliced || filterCapped) && "is-sliced")}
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
        {visibleRows.map((row, index) => (
          <ChildRow
            key={row.id}
            row={row}
            bytes={rowBytes(row, metric)}
            itemProps={getItemProps(index)}
            fraction={percentOf(rowBytes(row, metric), total)}
            locale={locale}
            menuItems={actions.menuFor(
              row,
              selectedSet.has(row.id) ? pickRows(actedIds) : undefined,
            )}
            selected={selectedSet.has(row.id)}
            chartHovered={hoveredId === row.id}
            swatch={swatchById?.get(row.id)}
            feedback={rowFeedback.items.get(row.id) ?? null}
            onDismissFeedback={() => rowFeedback.clear(row.id)}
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
                    carried: carry.carriedIds.has(row.id),
                    onGrab: (event) => grabRow(event, row),
                  }
            }
          />
        ))}
        {children.data &&
        children.data.rows.length === 0 &&
        !children.isLoading ? (
          <div className="empty-inline">
            {filtering ? t("chart.filterEmpty") : t("inspector.noChildren")}
          </div>
        ) : null}
        {!sliced && !filterCapped && children.data?.has_more ? (
          <TextButton
            type="button"
            className="show-more"
            onClick={() => setLimit((value) => value + 200)}
          >
            {t("inspector.showMore")}
          </TextButton>
        ) : null}
        {sliced && pageSlice?.moreGroup ? (
          <MoreRow
            count={pageSlice.moreGroup.count}
            bytes={pageSlice.moreGroup.bytes}
            total={total}
            locale={locale}
            color={pageSlice.moreColor}
            hovered={hoveredId === pageSlice.moreGroup.id}
            onHover={
              onHoverId
                ? (hovering) =>
                    onHoverId(hovering ? pageSlice.moreGroup!.id : null)
                : undefined
            }
            onOpen={pageSlice.moreGroup.onOpen}
          />
        ) : null}
        {filterCapped ? (
          <MoreRow
            count={hiddenMatches}
            bytes={hiddenBytes}
            total={total}
            locale={locale}
            color={pageSlice?.moreColor}
            hovered={hoveredId === FILTER_MORE_NODE_ID}
            onHover={
              onHoverId
                ? (hovering) => onHoverId(hovering ? FILTER_MORE_NODE_ID : null)
                : undefined
            }
            onOpen={revealMatches}
          />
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

      {readOnly ? null : (
        <TrashTray
          scanId={scanId}
          metric={metric}
          locale={locale}
          actions={actions}
          trayRef={carry.trayRef}
          ready={carry.carrying || chartCarrying}
          over={(carry.carrying && carry.overTray) || chartOverTray}
          container={trayContainer}
          {...carry.trayHandlers}
        />
      )}
      {carry.ghost}
      {actions.reclaimDialog}
    </aside>
  );
}

interface MoreRowProps {
  count: number;
  bytes: number;
  total: number;
  locale: string;
  color?: string;
  hovered?: boolean;
  onHover?: (hovering: boolean) => void;
  onOpen: () => void;
}

function MoreRow({
  count,
  bytes,
  total,
  locale,
  color,
  hovered = false,
  onHover,
  onOpen,
}: MoreRowProps) {
  const { t } = useTranslation();
  const fraction = percentOf(bytes, total);
  return (
    <div
      className={cn("child-row is-more-group", hovered && "is-chart-hovered")}
      style={color ? ({ "--row-swatch": color } as CSSProperties) : undefined}
      role="listitem"
      onPointerEnter={onHover ? () => onHover(true) : undefined}
      onPointerLeave={onHover ? () => onHover(false) : undefined}
    >
      <button type="button" className="child-main is-folder" onClick={onOpen}>
        <RowMark className="child-icon" tile>
          <StackIcon size={15} />
        </RowMark>
        <span className="child-copy">
          <span className="child-name">{t("chart.otherShort", { count })}</span>
        </span>
        <SizeFigure
          className="child-figures"
          value={formatBytes(bytes, locale)}
          caption={formatPercent(fraction, locale)}
        />
        <CaretRightIcon size={14} className="rtl-flip child-chevron" />
        <span
          className="child-bar"
          style={{
            inlineSize: `${Math.max(1.5, fraction * 100)}%`,
            backgroundColor: color,
          }}
        />
      </button>
    </div>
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
  feedback,
  onDismissFeedback,
  stage,
}: ChildRowProps) {
  const { t } = useTranslation();
  const Icon = row.is_dir
    ? FolderIcon
    : row.kind === "symlink"
      ? LinkIcon
      : FileIcon;
  const choose = (event: ReactMouseEvent<HTMLButtonElement>) => {
    event.currentTarget.focus({ preventScroll: true });
    onSelect(
      event.shiftKey
        ? "extend"
        : event.metaKey || event.ctrlKey
          ? "toggle"
          : "replace",
    );
  };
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
      <RowFeedback feedback={feedback ?? null} onDismiss={onDismissFeedback} />
    </div>
  );
});
