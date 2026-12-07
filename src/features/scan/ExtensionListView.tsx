import {
  memo,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
  type MouseEvent as ReactMouseEvent,
  type PointerEvent as ReactPointerEvent,
} from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import RowFeedback from "@/components/RowFeedback";
import { useTranslation } from "react-i18next";
import { CaretRightIcon, FileIcon } from "@phosphor-icons/react";
import { DisclosureChevron } from "@/components/Disclosure";
import BrandIllustration from "@/components/BrandIllustration";
import EmptyState from "@/components/EmptyState";
import LoadingState from "@/components/LoadingState";
import { useListNavigation } from "@/hooks/useListNavigation";
import { errorMessage } from "@/lib/errors";
import type { FeedbackItem } from "@/lib/feedback";
import {
  cn,
  formatBytes,
  formatCount,
  formatPercent,
  formatRelativeEpoch,
  percentOf,
} from "@/lib/format";
import { matchesModifier } from "@/lib/platform";
import { canQuickLook } from "@/lib/quickLook";
import { effectiveIds, type SelectMode } from "@/lib/selection";
import { useAppStore } from "@/lib/store";
import type { ChartMetric, NodeRow } from "@/lib/types";
import {
  extensionLabel,
  extensionSortKey,
  sortExtensions,
  useExtensionEntries,
  useExtensionFileRows,
  type ExtensionEntry,
} from "./extensionItems";
import {
  selectModeFor,
  sortRows,
  useRowSelection,
  type ListSort,
} from "./listItems";
import type { ListKit } from "./ScanListView";
import { rowBytes } from "./useRowActions";

const ROW_SELECTOR = ".pro-table-row";
const COLUMN_ITEM_SELECTOR = ".miller-item";
const TABLE_ROW_HEIGHT = 36;
const COLUMN_ROW_HEIGHT = 28;
const COLUMN_ROW_GAP = 2;

function measureWithFallback(fallback: number) {
  return (element: Element, entry: ResizeObserverEntry | undefined) => {
    const box = entry?.borderBoxSize?.[0];
    const size = box ? box.blockSize : element.getBoundingClientRect().height;
    return size ? Math.round(size) : fallback;
  };
}

const measureTableRow = measureWithFallback(TABLE_ROW_HEIGHT);
const measureColumnRow = measureWithFallback(COLUMN_ROW_HEIGHT);

interface ListProps {
  scanId: string;
  focusId: number | null;
  metric: ChartMetric;
  locale: string;
  hoveredId?: number | null;
  onHoverId?: (id: number | null) => void;
  onSelectionIdsChange: (ids: number[]) => void;
  kit: ListKit;
}

type TableLine =
  | { kind: "extension"; key: string; entry: ExtensionEntry }
  | {
      kind: "file";
      key: string;
      row: NodeRow;
      parentBytes: number;
    };

interface ColumnItem {
  kind: "extension" | "file";
  id: number;
  key: string;
  name: string;
  bytes: number;
  share: number;
  row: NodeRow | null;
  ext: string | null;
}

function parentPath(path: string): string {
  const cut = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  return cut > 0 ? path.slice(0, cut) : path;
}

function tableState(
  loading: boolean,
  error: unknown,
  empty: boolean,
  t: (key: string) => string,
) {
  if (error) {
    return (
      <EmptyState
        className="scan-ext-state"
        illustration={<BrandIllustration kind="error" />}
        title={t("errors.generic")}
        body={errorMessage(error)}
      />
    );
  }
  if (loading) {
    return (
      <div className="scan-ext-state">
        <LoadingState rows={7} label={t("inspector.loading")} />
      </div>
    );
  }
  if (empty) {
    return (
      <EmptyState
        className="scan-ext-state"
        illustration={<BrandIllustration kind="search-empty" />}
        title={t("extensions.empty")}
      />
    );
  }
  return null;
}

export default function ExtensionListView({
  view,
  scanId,
  focusId,
  metric,
  locale,
  hoveredId = null,
  onHoverId,
  onSelectionIdsChange,
  kit,
}: ListProps & { view: "table" | "columns" }) {
  if (view === "table") {
    return (
      <ExtensionTable
        scanId={scanId}
        focusId={focusId}
        metric={metric}
        locale={locale}
        hoveredId={hoveredId}
        onHoverId={onHoverId}
        onSelectionIdsChange={onSelectionIdsChange}
        kit={kit}
      />
    );
  }
  return (
    <ExtensionColumns
      scanId={scanId}
      focusId={focusId}
      metric={metric}
      locale={locale}
      hoveredId={hoveredId}
      onHoverId={onHoverId}
      onSelectionIdsChange={onSelectionIdsChange}
      kit={kit}
    />
  );
}

interface ExtensionGroupRowProps {
  entry: ExtensionEntry;
  index: number;
  start: number;
  tabIndex: number;
  totalBytes: number;
  locale: string;
  label: string;
  collapseLabel: string;
  expandLabel: string;
  isExpanded: boolean;
  isSelected: boolean;
  onSelect: (id: number, mode: SelectMode) => void;
  onToggleOpen: (ext: string, open: boolean) => void;
  onFocusIndex: (index: number) => void;
}

const ExtensionGroupRow = memo(function ExtensionGroupRow({
  entry,
  index,
  start,
  tabIndex,
  totalBytes,
  locale,
  label,
  collapseLabel,
  expandLabel,
  isExpanded,
  isSelected,
  onSelect,
  onToggleOpen,
  onFocusIndex,
}: ExtensionGroupRowProps) {
  const share = percentOf(entry.bytes, totalBytes);
  return (
    <div
      role="row"
      aria-level={1}
      aria-expanded={isExpanded}
      aria-selected={isSelected}
      data-index={index}
      data-name={label}
      tabIndex={tabIndex}
      className={cn("pro-table-row", isSelected && "is-selected")}
      style={{ transform: `translateY(${start}px)` }}
      onClick={(event) => onSelect(entry.id, selectModeFor(event))}
      onDoubleClick={() => onToggleOpen(entry.ext, !isExpanded)}
      onFocus={() => onFocusIndex(index)}
    >
      <div className="pro-table-cell is-name">
        <button
          type="button"
          className="pro-table-twist"
          tabIndex={-1}
          aria-label={isExpanded ? collapseLabel : expandLabel}
          onClick={(event) => {
            event.stopPropagation();
            onToggleOpen(entry.ext, !isExpanded);
          }}
          onDoubleClick={(event) => event.stopPropagation()}
        >
          <DisclosureChevron open={isExpanded} placement="leading" size={12} />
        </button>
        <FileIcon size={14} className="pro-table-icon" />
        <span className="pro-table-name" dir="auto">
          {label}
        </span>
      </div>
      <div className="pro-table-cell is-location" />
      <div className="pro-table-cell is-size">
        <span className="pro-table-bar-wrap">
          <span
            className="pro-table-bar"
            style={{ inlineSize: `${Math.max(2, share * 100)}%` }}
          />
        </span>
        <strong>{formatBytes(entry.bytes, locale)}</strong>
      </div>
      <div className="pro-table-cell is-share">
        {formatPercent(share, locale)}
      </div>
      <div className="pro-table-cell is-items">
        {formatCount(entry.stat.files, locale)}
      </div>
      <div className="pro-table-cell is-mtime">—</div>
    </div>
  );
});

interface ExtensionFileTableRowProps {
  row: NodeRow;
  parentBytes: number;
  index: number;
  start: number;
  tabIndex: number;
  metric: ChartMetric;
  locale: string;
  isSelected: boolean;
  isHovered: boolean;
  isQueued: boolean;
  isCarried: boolean;
  readOnly: boolean;
  feedback: FeedbackItem | null;
  measureRef?: (node: Element | null) => void;
  onHoverId?: (id: number | null) => void;
  onGrabRow: (event: ReactPointerEvent<HTMLDivElement>, row: NodeRow) => void;
  onSelect: (id: number, mode: SelectMode) => void;
  onActivateRow: (row: NodeRow) => void;
  onContextRow: (row: NodeRow, isSelected: boolean) => void;
  onFocusIndex: (index: number) => void;
  onClearFeedback: (id: number) => void;
}

const ExtensionFileTableRow = memo(function ExtensionFileTableRow({
  row,
  parentBytes,
  index,
  start,
  tabIndex,
  metric,
  locale,
  isSelected,
  isHovered,
  isQueued,
  isCarried,
  readOnly,
  feedback,
  measureRef,
  onHoverId,
  onGrabRow,
  onSelect,
  onActivateRow,
  onContextRow,
  onFocusIndex,
  onClearFeedback,
}: ExtensionFileTableRowProps) {
  const bytes = rowBytes(row, metric);
  const share = percentOf(bytes, parentBytes);
  return (
    <div
      role="row"
      aria-level={2}
      aria-selected={isSelected}
      aria-keyshortcuts={readOnly ? undefined : "Delete"}
      data-index={index}
      data-name={row.name}
      tabIndex={tabIndex}
      ref={measureRef}
      className={cn(
        "pro-table-row",
        isSelected && "is-selected",
        isHovered && "is-hovered",
        isQueued && "is-queued",
        isCarried && "is-carried",
      )}
      style={{ transform: `translateY(${start}px)` }}
      onMouseEnter={onHoverId ? () => onHoverId(row.id) : undefined}
      onMouseLeave={onHoverId ? () => onHoverId(null) : undefined}
      onPointerDown={(event) => onGrabRow(event, row)}
      onClick={(event) => onSelect(row.id, selectModeFor(event))}
      onDoubleClick={() => onActivateRow(row)}
      onContextMenu={() => onContextRow(row, isSelected)}
      onDragStart={(event) => event.preventDefault()}
      onFocus={() => onFocusIndex(index)}
    >
      <div
        className="pro-table-cell is-name"
        style={{ paddingInlineStart: "18px" }}
      >
        <span className="pro-table-twist-spacer" aria-hidden="true" />
        <FileIcon size={14} className="pro-table-icon" />
        <span className="pro-table-name" dir="auto">
          {row.name}
        </span>
      </div>
      <div className="pro-table-cell is-location">
        <span className="pro-table-name" dir="auto">
          {parentPath(row.path)}
        </span>
      </div>
      <div className="pro-table-cell is-size">
        <span className="pro-table-bar-wrap">
          <span
            className="pro-table-bar"
            style={{ inlineSize: `${Math.max(2, share * 100)}%` }}
          />
        </span>
        <strong>{formatBytes(bytes, locale)}</strong>
      </div>
      <div className="pro-table-cell is-share">
        {formatPercent(share, locale)}
      </div>
      <div className="pro-table-cell is-items">—</div>
      <div className="pro-table-cell is-mtime">
        {formatRelativeEpoch(row.mtime, locale)}
      </div>
      {feedback ? (
        <RowFeedback
          feedback={feedback}
          onDismiss={() => onClearFeedback(row.id)}
        />
      ) : null}
    </div>
  );
});

function ExtensionTable({
  scanId,
  focusId,
  metric,
  locale,
  hoveredId = null,
  onHoverId,
  onSelectionIdsChange,
  kit,
}: ListProps) {
  const { t } = useTranslation();
  const platform = useAppStore((state) => state.platform);
  const { sort, setActed, actions, readOnly, grab, menuFor, clearRowFeedback } =
    kit;
  const resetKey = `${scanId}:${focusId ?? "root"}`;
  const [expanded, setExpanded] = useState<Set<string>>(() => new Set());
  const stats = useExtensionEntries(scanId, focusId, metric);
  const entries = useMemo(
    () => sortExtensions(stats.entries, sort),
    [sort, stats.entries],
  );
  const openExts = useMemo(
    () =>
      entries
        .filter((entry) => expanded.has(entry.ext))
        .map((entry) => entry.ext),
    [entries, expanded],
  );
  const files = useExtensionFileRows(
    scanId,
    focusId,
    openExts,
    extensionSortKey(sort),
    metric,
  );

  useEffect(() => {
    setExpanded(new Set());
  }, [resetKey]);

  const lines = useMemo<TableLine[]>(() => {
    const out: TableLine[] = [];
    for (const entry of entries) {
      out.push({ kind: "extension", key: `ext:${entry.ext}`, entry });
      if (!expanded.has(entry.ext)) continue;
      const rows = sortRows(files.get(entry.ext) ?? [], sort, metric);
      for (const row of rows) {
        out.push({
          kind: "file",
          key: `file:${row.id}`,
          row,
          parentBytes: Math.max(1, entry.bytes),
        });
      }
    }
    return out;
  }, [entries, expanded, files, metric, sort]);

  const rowsById = useMemo(() => {
    const map = new Map<number, NodeRow>();
    for (const line of lines) {
      if (line.kind === "file") map.set(line.row.id, line.row);
    }
    return map;
  }, [lines]);
  const order = useMemo(
    () =>
      lines.map((line) =>
        line.kind === "extension" ? line.entry.id : line.row.id,
      ),
    [lines],
  );
  const { selection, selected, select, clear } = useRowSelection(
    order,
    ROW_SELECTOR,
    onSelectionIdsChange,
  );

  const { containerRef, onKeyDown, activeIndex, setActiveIndex } =
    useListNavigation<HTMLDivElement>({
      itemSelector: ROW_SELECTOR,
      roving: true,
      count: lines.length,
      onActivate: (index) => virtualizer.scrollToIndex(index),
    });

  // eslint-disable-next-line react-hooks/incompatible-library
  const virtualizer = useVirtualizer({
    count: lines.length,
    getScrollElement: () => containerRef.current,
    estimateSize: () => TABLE_ROW_HEIGHT,
    overscan: 6,
    getItemKey: (index) => lines[index]?.key ?? index,
    measureElement: measureTableRow,
  });

  const focused = lines[Math.min(activeIndex, lines.length - 1)];
  const focusedRowId = focused?.kind === "file" ? focused.row.id : undefined;
  const actedRows = useMemo(
    () =>
      effectiveIds(selection, order, focusedRowId)
        .map((id) => rowsById.get(id))
        .filter((row): row is NodeRow => Boolean(row)),
    [focusedRowId, order, rowsById, selection],
  );
  const actedRowsRef = useRef(actedRows);
  useEffect(() => {
    actedRowsRef.current = actedRows;
  }, [actedRows]);
  useEffect(() => {
    setActed(() => actedRows);
  }, [actedRows, setActed]);

  const setOpen = useCallback((ext: string, open: boolean) => {
    setExpanded((current) => {
      if (current.has(ext) === open) return current;
      const next = new Set(current);
      if (open) next.add(ext);
      else next.delete(ext);
      return next;
    });
  }, []);

  const onGrabRow = useCallback(
    (event: ReactPointerEvent<HTMLDivElement>, row: NodeRow) => {
      if (readOnly) return;
      const current = actedRowsRef.current;
      grab(
        event,
        current.some((acted) => acted.id === row.id) ? current : [row],
      );
    },
    [grab, readOnly],
  );

  const onActivateRow = useCallback(
    (row: NodeRow) => actions.activate(row),
    [actions],
  );

  const onContextRow = useCallback(
    (row: NodeRow, isSelected: boolean) => {
      if (!isSelected) select(row.id, "replace");
      menuFor(row, isSelected ? actedRowsRef.current : [row]);
    },
    [menuFor, select],
  );

  const activate = (line: TableLine) => {
    if (line.kind === "extension") {
      setOpen(line.entry.ext, !expanded.has(line.entry.ext));
      return;
    }
    kit.actions.activate(line.row);
  };

  const handleKeyDown = (event: ReactKeyboardEvent<HTMLDivElement>) => {
    onKeyDown(event);
    if (event.defaultPrevented) return;
    const mod = matchesModifier(event, platform);
    if (event.key === "Escape" && selection.ids.length > 0) {
      event.preventDefault();
      clear();
      return;
    }
    const onRow =
      event.target instanceof Element &&
      Boolean(event.target.closest(ROW_SELECTOR));
    if (!onRow || !focused) return;
    if (event.key === "Enter" && !mod && !event.altKey) {
      event.preventDefault();
      activate(focused);
      return;
    }
    if (focused.kind === "extension") {
      if (event.key !== "ArrowRight" && event.key !== "ArrowLeft") return;
      const opening =
        (event.key === "ArrowRight") !==
        (document.documentElement.dir === "rtl");
      event.preventDefault();
      setOpen(focused.entry.ext, opening);
      return;
    }
    if (kit.readOnly) return;
    if (event.key === " " && !mod && !event.altKey && canQuickLook()) {
      event.preventDefault();
      void kit.actions.preview(
        actedRows.length > 0 ? actedRows : [focused.row],
      );
      return;
    }
    if (event.key === "Delete" && actedRows.length > 0) {
      event.preventDefault();
      kit.queue(actedRows);
    }
  };

  const sortIndicator = (field: ListSort["field"]) =>
    sort.field === field ? (sort.desc ? " ↓" : " ↑") : "";
  const ariaSort = (field: ListSort["field"]) =>
    sort.field === field ? (sort.desc ? "descending" : "ascending") : "none";
  const { toggleSort } = kit;
  const totalBytes = Math.max(1, stats.totalBytes);
  const noExtensionLabel = t("extensions.noExtension");
  const collapseLabel = t("common.collapse");
  const expandLabel = t("common.expand");
  const state = tableState(
    stats.isLoading,
    stats.isError ? stats.error : null,
    stats.isSuccess && entries.length === 0,
    t,
  );

  return (
    <div
      className="pro-table-view has-location"
      role="treegrid"
      aria-label={t("chart.tableView")}
      aria-multiselectable="true"
    >
      <div className="pro-table-head" role="row">
        <span
          className="pro-table-col is-name"
          role="columnheader"
          aria-sort={ariaSort("name")}
        >
          <button type="button" onClick={() => toggleSort("name")}>
            {t("extensions.title")}
            {sortIndicator("name")}
          </button>
        </span>
        <span className="pro-table-col is-location" role="columnheader">
          {t("chart.location")}
        </span>
        <span
          className="pro-table-col is-size"
          role="columnheader"
          aria-sort={ariaSort("size")}
        >
          <button type="button" onClick={() => toggleSort("size")}>
            {metric === "logical" ? t("chart.logical") : t("chart.allocated")}
            {sortIndicator("size")}
          </button>
        </span>
        <span className="pro-table-col is-share" role="columnheader">
          {t("inspector.share")}
        </span>
        <span
          className="pro-table-col is-items"
          role="columnheader"
          aria-sort={ariaSort("items")}
        >
          <button type="button" onClick={() => toggleSort("items")}>
            {t("history.files")}
            {sortIndicator("items")}
          </button>
        </span>
        <span
          className="pro-table-col is-mtime"
          role="columnheader"
          aria-sort={ariaSort("mtime")}
        >
          <button type="button" onClick={() => toggleSort("mtime")}>
            {t("inspector.modified")}
            {sortIndicator("mtime")}
          </button>
        </span>
      </div>
      {state ? (
        state
      ) : (
        <div
          className="pro-table-scroll"
          ref={containerRef}
          onKeyDown={handleKeyDown}
        >
          <div
            className="pro-table-body"
            style={{ blockSize: `${virtualizer.getTotalSize()}px` }}
          >
            {virtualizer.getVirtualItems().map((vRow) => {
              const line = lines[vRow.index];
              if (!line) return null;
              const tabIndex = vRow.index === activeIndex ? 0 : -1;

              if (line.kind === "extension") {
                return (
                  <ExtensionGroupRow
                    key={line.key}
                    entry={line.entry}
                    index={vRow.index}
                    start={vRow.start}
                    tabIndex={tabIndex}
                    totalBytes={totalBytes}
                    locale={locale}
                    label={extensionLabel(line.entry.ext, noExtensionLabel)}
                    collapseLabel={collapseLabel}
                    expandLabel={expandLabel}
                    isExpanded={expanded.has(line.entry.ext)}
                    isSelected={selected.has(line.entry.id)}
                    onSelect={select}
                    onToggleOpen={setOpen}
                    onFocusIndex={setActiveIndex}
                  />
                );
              }

              const { row, parentBytes } = line;
              const rowFeedback = kit.feedback.get(row.id) ?? null;
              return (
                <ExtensionFileTableRow
                  key={line.key}
                  row={row}
                  parentBytes={parentBytes}
                  index={vRow.index}
                  start={vRow.start}
                  tabIndex={tabIndex}
                  metric={metric}
                  locale={locale}
                  isSelected={selected.has(row.id)}
                  isHovered={hoveredId === row.id}
                  isQueued={kit.queuedIds.has(row.id)}
                  isCarried={kit.carriedIds.has(row.id)}
                  readOnly={readOnly}
                  feedback={rowFeedback}
                  measureRef={
                    rowFeedback ? virtualizer.measureElement : undefined
                  }
                  onHoverId={onHoverId}
                  onGrabRow={onGrabRow}
                  onSelect={select}
                  onActivateRow={onActivateRow}
                  onContextRow={onContextRow}
                  onFocusIndex={setActiveIndex}
                  onClearFeedback={clearRowFeedback}
                />
              );
            })}
          </div>
        </div>
      )}
    </div>
  );
}

function ExtensionColumns({
  scanId,
  focusId,
  metric,
  locale,
  hoveredId = null,
  onHoverId,
  onSelectionIdsChange,
  kit,
}: ListProps) {
  const { t } = useTranslation();
  const scrollerRef = useRef<HTMLDivElement>(null);
  const resetKey = `${scanId}:${focusId ?? "root"}`;
  const [openExt, setOpenExt] = useState<string | null>(null);
  const [selectionColumn, setSelectionColumn] = useState(0);
  const [focusedId, setFocusedId] = useState<number | undefined>(undefined);
  const pendingFocusColumn = useRef<number | null>(null);
  const { sort, setActed, actions, readOnly, grab, menuFor, queue } = kit;
  const stats = useExtensionEntries(scanId, focusId, metric);
  const entries = useMemo(
    () => sortExtensions(stats.entries, sort),
    [sort, stats.entries],
  );
  const openEntry = useMemo(
    () => entries.find((entry) => entry.ext === openExt) ?? null,
    [entries, openExt],
  );
  const openExts = useMemo(
    () => (openEntry ? [openEntry.ext] : []),
    [openEntry],
  );
  const files = useExtensionFileRows(
    scanId,
    focusId,
    openExts,
    extensionSortKey(sort),
    metric,
  );
  const fileRows = useMemo(
    () =>
      openEntry ? sortRows(files.get(openEntry.ext) ?? [], sort, metric) : [],
    [files, metric, openEntry, sort],
  );

  useEffect(() => {
    setOpenExt(null);
    setSelectionColumn(0);
  }, [resetKey]);

  const selectionFiles = Boolean(openEntry && selectionColumn > 0);
  const order = useMemo(
    () =>
      selectionFiles
        ? fileRows.map((row) => row.id)
        : entries.map((entry) => entry.id),
    [entries, fileRows, selectionFiles],
  );
  const rowsById = useMemo(
    () => new Map(fileRows.map((row) => [row.id, row])),
    [fileRows],
  );
  const { selection, selected, select, clear } = useRowSelection(
    order,
    COLUMN_ITEM_SELECTOR,
    onSelectionIdsChange,
  );
  const actedRows = useMemo(
    () =>
      effectiveIds(
        selection,
        order,
        focusedId !== undefined && order.includes(focusedId)
          ? focusedId
          : undefined,
      )
        .map((id) => rowsById.get(id))
        .filter((row): row is NodeRow => Boolean(row)),
    [focusedId, order, rowsById, selection],
  );
  const actedRowsRef = useRef(actedRows);
  const selectionRef = useRef(selection);
  const selectedRef = useRef(selected);
  const selectionColumnRef = useRef(selectionColumn);
  useEffect(() => {
    actedRowsRef.current = actedRows;
    selectionRef.current = selection;
    selectedRef.current = selected;
    selectionColumnRef.current = selectionColumn;
  }, [actedRows, selection, selected, selectionColumn]);

  useEffect(() => {
    setActed(() => actedRows);
  }, [actedRows, setActed]);

  useEffect(() => {
    const el = scrollerRef.current;
    if (el?.scrollTo) {
      el.scrollTo({ left: el.scrollWidth, behavior: "smooth" });
    }
  }, [openEntry?.ext]);

  useEffect(() => {
    const column = pendingFocusColumn.current;
    if (column === null) return;
    const target = columnElement(
      scrollerRef.current,
      column,
    )?.querySelector<HTMLElement>(COLUMN_ITEM_SELECTOR);
    if (target) {
      pendingFocusColumn.current = null;
      target.focus();
    }
  });

  const choose = useCallback(
    (columnIndex: number, item: ColumnItem, mode: SelectMode) => {
      const sameColumn = columnIndex === selectionColumnRef.current;
      setSelectionColumn(columnIndex);
      const effective = sameColumn ? mode : "replace";
      select(item.id, effective);
      if (item.kind === "extension" && item.ext !== null) {
        if (effective === "replace") setOpenExt(item.ext);
        else setOpenExt(null);
      }
    },
    [select],
  );

  const activate = useCallback(
    (item: ColumnItem) => {
      if (!item.row) {
        if (item.ext !== null) setOpenExt(item.ext);
        return;
      }
      actions.activate(item.row);
    },
    [actions],
  );

  const onGrabRow = useCallback(
    (event: ReactPointerEvent<HTMLButtonElement>, row: NodeRow) => {
      if (readOnly) return;
      const current = actedRowsRef.current;
      grab(
        event,
        current.some((acted) => acted.id === row.id) ? current : [row],
      );
    },
    [grab, readOnly],
  );

  const chooseContext = useCallback(
    (item: ColumnItem) => {
      if (item.kind !== "file" || !item.row) return;
      const inSelection =
        selectionColumnRef.current === 1 && selectedRef.current.has(item.id);
      if (!inSelection) {
        choose(1, item, "replace");
      }
      menuFor(item.row, inSelection ? actedRowsRef.current : [item.row]);
    },
    [choose, menuFor],
  );

  const handleKey = useCallback(
    (
      columnIndex: number,
      event: ReactKeyboardEvent<HTMLDivElement>,
      item: ColumnItem | undefined,
    ) => {
      const mod = matchesModifier(event, useAppStore.getState().platform);
      if (event.key === "Escape" && selectionRef.current.ids.length > 0) {
        event.preventDefault();
        clear();
        return;
      }
      if (!item) return;
      if (event.key === "Enter" && !mod && !event.altKey) {
        event.preventDefault();
        activate(item);
        return;
      }
      const rtl = document.documentElement.dir === "rtl";
      const forward = rtl ? "ArrowLeft" : "ArrowRight";
      const back = rtl ? "ArrowRight" : "ArrowLeft";
      if (event.key === back && columnIndex > 0) {
        event.preventDefault();
        const parent = columnElement(
          scrollerRef.current,
          columnIndex - 1,
        )?.querySelector<HTMLElement>(`${COLUMN_ITEM_SELECTOR}.is-active`);
        parent?.focus();
        return;
      }
      if (item.kind === "extension") {
        if (event.key === forward) {
          event.preventDefault();
          choose(columnIndex, item, "replace");
          pendingFocusColumn.current = columnIndex + 1;
        }
        return;
      }
      if (!item.row || readOnly) return;
      const currentActed = actedRowsRef.current;
      if (event.key === " " && !mod && !event.altKey && canQuickLook()) {
        event.preventDefault();
        void actions.preview(
          currentActed.length > 0 ? currentActed : [item.row],
        );
        return;
      }
      if (event.key === "Delete" && currentActed.length > 0) {
        event.preventDefault();
        queue(currentActed);
      }
    },
    [actions, activate, choose, clear, queue, readOnly],
  );

  const extensionItems = useMemo<ColumnItem[]>(
    () =>
      entries.map((entry) => ({
        kind: "extension",
        id: entry.id,
        key: `ext:${entry.ext}`,
        name: extensionLabel(entry.ext, t("extensions.noExtension")),
        bytes: entry.bytes,
        share: percentOf(entry.bytes, Math.max(1, stats.totalBytes)),
        row: null,
        ext: entry.ext,
      })),
    [entries, stats.totalBytes, t],
  );
  const fileItems = useMemo<ColumnItem[]>(() => {
    if (!openEntry) return [];
    const parentBytes = Math.max(1, openEntry.bytes);
    return fileRows.map((row) => ({
      kind: "file" as const,
      id: row.id,
      key: `file:${row.id}`,
      name: row.name,
      bytes: rowBytes(row, metric),
      share: percentOf(rowBytes(row, metric), parentBytes),
      row,
      ext: openEntry.ext,
    }));
  }, [fileRows, metric, openEntry]);

  const state = tableState(
    stats.isLoading,
    stats.isError ? stats.error : null,
    stats.isSuccess && entries.length === 0,
    t,
  );

  if (state) return state;

  return (
    <div
      className="miller-columns-view"
      ref={scrollerRef}
      role="region"
      aria-label={t("chart.columnsView")}
    >
      <ExtensionColumn
        columnIndex={0}
        title={t("extensions.title")}
        count={extensionItems.length}
        items={extensionItems}
        activeId={openEntry ? openEntry.id : null}
        selected={selectionColumn === 0 ? selected : undefined}
        hoveredId={hoveredId}
        locale={locale}
        kit={kit}
        onHoverId={onHoverId}
        onFocusItem={setFocusedId}
        onGrabRow={onGrabRow}
        onChoose={choose}
        onActivate={activate}
        onContextRow={chooseContext}
        onKey={handleKey}
      />
      {openEntry ? (
        <ExtensionColumn
          columnIndex={1}
          title={extensionLabel(openEntry.ext, t("extensions.noExtension"))}
          count={fileItems.length}
          items={fileItems}
          activeId={null}
          selected={selectionColumn > 0 ? selected : undefined}
          hoveredId={hoveredId}
          locale={locale}
          kit={kit}
          onHoverId={onHoverId}
          onFocusItem={setFocusedId}
          onGrabRow={onGrabRow}
          onChoose={choose}
          onActivate={activate}
          onContextRow={chooseContext}
          onKey={handleKey}
        />
      ) : null}
    </div>
  );
}

function columnElement(
  scroller: HTMLElement | null,
  index: number,
): HTMLElement | undefined {
  const columns = scroller?.querySelectorAll<HTMLElement>(".miller-column");
  return columns?.[index];
}

interface ExtensionColumnRowProps {
  columnIndex: number;
  item: ColumnItem;
  index: number;
  start: number;
  tabIndex: number;
  locale: string;
  isActive: boolean;
  isSelected: boolean;
  isHovered: boolean;
  isQueued: boolean;
  isCarried: boolean;
  readOnly: boolean;
  feedback: FeedbackItem | null;
  measureRef?: (node: Element | null) => void;
  onHoverId?: (id: number | null) => void;
  onFocusIndex: (index: number) => void;
  onFocusItem: (id: number | undefined) => void;
  onGrabRow: (
    event: ReactPointerEvent<HTMLButtonElement>,
    row: NodeRow,
  ) => void;
  onChoose: (columnIndex: number, item: ColumnItem, mode: SelectMode) => void;
  onActivate: (item: ColumnItem) => void;
  onContextRow: (item: ColumnItem) => void;
  onClearFeedback: (id: number) => void;
}

const ExtensionColumnRow = memo(function ExtensionColumnRow({
  columnIndex,
  item,
  index,
  start,
  tabIndex,
  locale,
  isActive,
  isSelected,
  isHovered,
  isQueued,
  isCarried,
  readOnly,
  feedback,
  measureRef,
  onHoverId,
  onFocusIndex,
  onFocusItem,
  onGrabRow,
  onChoose,
  onActivate,
  onContextRow,
  onClearFeedback,
}: ExtensionColumnRowProps) {
  const isFile = item.kind === "file";
  const row = item.row;

  const handleClick = (event: ReactMouseEvent<HTMLButtonElement>) => {
    event.currentTarget.focus({ preventScroll: true });
    onChoose(columnIndex, item, selectModeFor(event));
  };

  return (
    <div
      role="listitem"
      data-index={index}
      ref={measureRef}
      className="miller-item-slot"
      style={{ transform: `translateY(${start}px)` }}
    >
      <button
        type="button"
        className={cn(
          "miller-item",
          (isActive || isSelected) && "is-active",
          isHovered && "is-hovered",
          isQueued && "is-queued",
          isCarried && "is-carried",
        )}
        data-index={index}
        data-name={item.name}
        tabIndex={tabIndex}
        aria-pressed={isSelected}
        aria-keyshortcuts={isFile && !readOnly ? "Delete" : undefined}
        onMouseEnter={onHoverId && row ? () => onHoverId(row.id) : undefined}
        onMouseLeave={onHoverId && row ? () => onHoverId(null) : undefined}
        onPointerDown={(event) => {
          if (row) onGrabRow(event, row);
        }}
        onClick={handleClick}
        onDoubleClick={() => onActivate(item)}
        onContextMenu={() => {
          if (isFile) onContextRow(item);
        }}
        onDragStart={(event) => event.preventDefault()}
        onFocus={() => {
          onFocusIndex(index);
          onFocusItem(isFile ? item.id : undefined);
        }}
      >
        <span
          className="miller-item-bar"
          style={{ inlineSize: `${Math.max(2, item.share * 100)}%` }}
          aria-hidden="true"
        />
        <FileIcon size={14} className="miller-item-icon" />
        <span className="miller-item-name" dir="auto">
          {item.name}
        </span>
        <span className="miller-item-size">
          {formatBytes(item.bytes, locale)}
        </span>
        {item.kind === "extension" ? (
          <CaretRightIcon size={12} className="miller-item-chevron rtl-flip" />
        ) : null}
      </button>
      {row && feedback ? (
        <RowFeedback
          feedback={feedback}
          onDismiss={() => onClearFeedback(row.id)}
        />
      ) : null}
    </div>
  );
});

interface ExtensionColumnProps {
  columnIndex: number;
  title: string;
  count: number;
  items: ColumnItem[];
  activeId: number | null;
  selected: ReadonlySet<number> | undefined;
  hoveredId: number | null;
  locale: string;
  kit: ListKit;
  onHoverId?: (id: number | null) => void;
  onFocusItem: (id: number | undefined) => void;
  onGrabRow: (
    event: ReactPointerEvent<HTMLButtonElement>,
    row: NodeRow,
  ) => void;
  onChoose: (columnIndex: number, item: ColumnItem, mode: SelectMode) => void;
  onActivate: (item: ColumnItem) => void;
  onContextRow: (item: ColumnItem) => void;
  onKey: (
    columnIndex: number,
    event: ReactKeyboardEvent<HTMLDivElement>,
    item: ColumnItem | undefined,
  ) => void;
}

const ExtensionColumn = memo(function ExtensionColumn({
  columnIndex,
  title,
  count,
  items,
  activeId,
  selected,
  hoveredId,
  locale,
  kit,
  onHoverId,
  onFocusItem,
  onGrabRow,
  onChoose,
  onActivate,
  onContextRow,
  onKey,
}: ExtensionColumnProps) {
  const { t } = useTranslation();
  const { containerRef, onKeyDown, activeIndex, setActiveIndex } =
    useListNavigation<HTMLDivElement>({
      itemSelector: COLUMN_ITEM_SELECTOR,
      roving: true,
      count: items.length,
      onActivate: (index) => virtualizer.scrollToIndex(index),
    });

  // eslint-disable-next-line react-hooks/incompatible-library
  const virtualizer = useVirtualizer({
    count: items.length,
    getScrollElement: () => containerRef.current,
    estimateSize: () => COLUMN_ROW_HEIGHT,
    gap: COLUMN_ROW_GAP,
    paddingStart: 4,
    paddingEnd: 4,
    overscan: 6,
    getItemKey: (index) => items[index]?.key ?? index,
    measureElement: measureColumnRow,
  });

  return (
    <section className="miller-column" aria-label={title}>
      <header className="miller-column-head">
        <span className="miller-column-title" dir="auto">
          {title}
        </span>
        <span className="miller-column-count">{count}</span>
      </header>
      <div
        className="miller-column-list"
        role="list"
        ref={containerRef}
        onKeyDown={(event) => {
          onKeyDown(event);
          if (event.defaultPrevented) return;
          const index =
            event.target instanceof HTMLElement
              ? Number(event.target.dataset.index)
              : Number.NaN;
          onKey(
            columnIndex,
            event,
            Number.isInteger(index) ? items[index] : undefined,
          );
        }}
      >
        {items.length === 0 ? (
          <div className="miller-column-empty">{t("chart.empty")}</div>
        ) : (
          <div
            className="miller-column-body"
            style={{ blockSize: `${virtualizer.getTotalSize()}px` }}
          >
            {virtualizer.getVirtualItems().map((vRow) => {
              const item = items[vRow.index];
              if (!item) return null;
              const row = item.row;
              const rowFeedback = row
                ? (kit.feedback.get(row.id) ?? null)
                : null;
              return (
                <ExtensionColumnRow
                  key={item.key}
                  columnIndex={columnIndex}
                  item={item}
                  index={vRow.index}
                  start={vRow.start}
                  tabIndex={vRow.index === activeIndex ? 0 : -1}
                  locale={locale}
                  isActive={activeId === item.id}
                  isSelected={selected?.has(item.id) ?? false}
                  isHovered={Boolean(row && hoveredId === row.id)}
                  isQueued={Boolean(row && kit.queuedIds.has(row.id))}
                  isCarried={Boolean(row && kit.carriedIds.has(row.id))}
                  readOnly={kit.readOnly}
                  feedback={rowFeedback}
                  measureRef={
                    rowFeedback ? virtualizer.measureElement : undefined
                  }
                  onHoverId={onHoverId}
                  onFocusIndex={setActiveIndex}
                  onFocusItem={onFocusItem}
                  onGrabRow={onGrabRow}
                  onChoose={onChoose}
                  onActivate={onActivate}
                  onContextRow={onContextRow}
                  onClearFeedback={kit.clearRowFeedback}
                />
              );
            })}
          </div>
        )}
      </div>
    </section>
  );
});
