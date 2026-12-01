import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
} from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import RowFeedback from "@/components/RowFeedback";
import { useTranslation } from "react-i18next";
import {
  CaretRightIcon,
  FileIcon,
  WarningCircleIcon,
} from "@phosphor-icons/react";
import { DisclosureChevron } from "@/components/Disclosure";
import EmptyState from "@/components/EmptyState";
import LoadingState from "@/components/LoadingState";
import { useListNavigation } from "@/hooks/useListNavigation";
import { errorMessage } from "@/lib/errors";
import {
  cn,
  formatBytes,
  formatCount,
  formatPercent,
  formatRelative,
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

interface ListProps {
  scanId: string;
  focusId: number | null;
  metric: ChartMetric;
  locale: string;
  hoveredId: number | null;
  onHoverId: (id: number | null) => void;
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
        icon={WarningCircleIcon}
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
        icon={FileIcon}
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
  hoveredId,
  onHoverId,
  onSelectionIdsChange,
  kit,
}: ListProps & { view: "table" | "columns" }) {
  return view === "table" ? (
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
  ) : (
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

function ExtensionTable({
  scanId,
  focusId,
  metric,
  locale,
  hoveredId,
  onHoverId,
  onSelectionIdsChange,
  kit,
}: ListProps) {
  const { t } = useTranslation();
  const platform = useAppStore((state) => state.platform);
  const { sort } = kit;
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

  const { containerRef, onKeyDown, getItemProps, activeIndex } =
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
    estimateSize: () => 36,
    overscan: 12,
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
  const { setActed } = kit;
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
              const line = lines[vRow.index]!;
              const itemProps = getItemProps(vRow.index);
              const position = { transform: `translateY(${vRow.start}px)` };

              if (line.kind === "extension") {
                const label = extensionLabel(
                  line.entry.ext,
                  t("extensions.noExtension"),
                );
                const isExpanded = expanded.has(line.entry.ext);
                const isSelected = selected.has(line.entry.id);
                const share = percentOf(line.entry.bytes, totalBytes);
                return (
                  <div
                    key={line.key}
                    role="row"
                    aria-level={1}
                    aria-expanded={isExpanded}
                    aria-selected={isSelected}
                    data-index={vRow.index}
                    data-name={label}
                    ref={virtualizer.measureElement}
                    className={cn("pro-table-row", isSelected && "is-selected")}
                    style={position}
                    onClick={(event) =>
                      select(line.entry.id, selectModeFor(event))
                    }
                    onDoubleClick={() => setOpen(line.entry.ext, !isExpanded)}
                    {...itemProps}
                  >
                    <div
                      className="pro-table-cell is-name"
                      style={{ paddingInlineStart: "12px" }}
                    >
                      <button
                        type="button"
                        className="pro-table-twist"
                        tabIndex={-1}
                        aria-label={
                          isExpanded ? t("common.collapse") : t("common.expand")
                        }
                        onClick={(event) => {
                          event.stopPropagation();
                          setOpen(line.entry.ext, !isExpanded);
                        }}
                        onDoubleClick={(event) => event.stopPropagation()}
                      >
                        <DisclosureChevron
                          open={isExpanded}
                          placement="leading"
                          size={12}
                        />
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
                          style={{
                            inlineSize: `${Math.max(2, share * 100)}%`,
                          }}
                        />
                      </span>
                      <strong>{formatBytes(line.entry.bytes, locale)}</strong>
                    </div>
                    <div className="pro-table-cell is-share">
                      {formatPercent(share, locale)}
                    </div>
                    <div className="pro-table-cell is-items">
                      {formatCount(line.entry.stat.files, locale)}
                    </div>
                    <div className="pro-table-cell is-mtime">—</div>
                  </div>
                );
              }

              const { row, parentBytes } = line;
              const bytes = rowBytes(row, metric);
              const share = percentOf(bytes, parentBytes);
              const isSelected = selected.has(row.id);
              return (
                <div
                  key={line.key}
                  role="row"
                  aria-level={2}
                  aria-selected={isSelected}
                  aria-keyshortcuts={kit.readOnly ? undefined : "Delete"}
                  data-index={vRow.index}
                  data-name={row.name}
                  ref={virtualizer.measureElement}
                  className={cn(
                    "pro-table-row",
                    isSelected && "is-selected",
                    hoveredId === row.id && "is-hovered",
                    kit.queuedIds.has(row.id) && "is-queued",
                    kit.carriedIds.has(row.id) && "is-carried",
                  )}
                  style={position}
                  onMouseEnter={() => onHoverId(row.id)}
                  onMouseLeave={() => onHoverId(null)}
                  onPointerDown={(event) => {
                    if (kit.readOnly) return;
                    kit.grab(
                      event,
                      actedRows.some((acted) => acted.id === row.id)
                        ? actedRows
                        : [row],
                    );
                  }}
                  onClick={(event) => select(row.id, selectModeFor(event))}
                  onDoubleClick={() => kit.actions.activate(row)}
                  onContextMenu={() => {
                    if (!isSelected) select(row.id, "replace");
                    kit.menuFor(row, isSelected ? actedRows : [row]);
                  }}
                  onDragStart={(event) => event.preventDefault()}
                  {...itemProps}
                >
                  <div
                    className="pro-table-cell is-name"
                    style={{ paddingInlineStart: "30px" }}
                  >
                    <span
                      className="pro-table-twist-spacer"
                      aria-hidden="true"
                    />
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
                        style={{
                          inlineSize: `${Math.max(2, share * 100)}%`,
                        }}
                      />
                    </span>
                    <strong>{formatBytes(bytes, locale)}</strong>
                  </div>
                  <div className="pro-table-cell is-share">
                    {formatPercent(share, locale)}
                  </div>
                  <div className="pro-table-cell is-items">—</div>
                  <div className="pro-table-cell is-mtime">
                    {row.mtime > 0
                      ? formatRelative(
                          new Date(row.mtime * 1000).toISOString(),
                          locale,
                        )
                      : "—"}
                  </div>
                  <RowFeedback
                    feedback={kit.feedback.get(row.id) ?? null}
                    onDismiss={() => kit.clearRowFeedback(row.id)}
                  />
                </div>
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
  hoveredId,
  onHoverId,
  onSelectionIdsChange,
  kit,
}: ListProps) {
  const { t } = useTranslation();
  const platform = useAppStore((state) => state.platform);
  const scrollerRef = useRef<HTMLDivElement>(null);
  const resetKey = `${scanId}:${focusId ?? "root"}`;
  const [openExt, setOpenExt] = useState<string | null>(null);
  const [selectionColumn, setSelectionColumn] = useState(0);
  const [focusedId, setFocusedId] = useState<number | undefined>(undefined);
  const pendingFocusColumn = useRef<number | null>(null);
  const { sort } = kit;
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
  const { setActed } = kit;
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

  const choose = (columnIndex: number, item: ColumnItem, mode: SelectMode) => {
    const sameColumn = columnIndex === selectionColumn;
    setSelectionColumn(columnIndex);
    const effective = sameColumn ? mode : "replace";
    select(item.id, effective);
    if (item.kind === "extension" && item.ext !== null) {
      if (effective === "replace") setOpenExt(item.ext);
      else setOpenExt(null);
    }
  };

  const activate = (item: ColumnItem) => {
    if (!item.row) {
      if (item.ext !== null) setOpenExt(item.ext);
      return;
    }
    kit.actions.activate(item.row);
  };

  const chooseContext = (item: ColumnItem) => {
    if (item.kind !== "file" || !item.row) return;
    const inSelection = selectionColumn === 1 && selected.has(item.id);
    if (!inSelection) {
      choose(1, item, "replace");
    }
    kit.menuFor(item.row, inSelection ? actedRows : [item.row]);
  };

  const handleKey = (
    event: ReactKeyboardEvent<HTMLUListElement>,
    columnIndex: number,
    item: ColumnItem | undefined,
  ) => {
    const mod = matchesModifier(event, platform);
    if (event.key === "Escape" && selection.ids.length > 0) {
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
    if (!item.row || kit.readOnly) return;
    if (event.key === " " && !mod && !event.altKey && canQuickLook()) {
      event.preventDefault();
      void kit.actions.preview(actedRows.length > 0 ? actedRows : [item.row]);
      return;
    }
    if (event.key === "Delete" && actedRows.length > 0) {
      event.preventDefault();
      kit.queue(actedRows);
    }
  };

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
        title={t("extensions.title")}
        count={extensionItems.length}
        items={extensionItems}
        activeId={openEntry ? openEntry.id : null}
        selected={selectionColumn === 0 ? selected : undefined}
        hoveredId={hoveredId}
        locale={locale}
        kit={kit}
        actedRows={actedRows}
        onHoverId={onHoverId}
        onFocusItem={setFocusedId}
        onChoose={(item, mode) => choose(0, item, mode)}
        onActivate={activate}
        onContextRow={chooseContext}
        onKey={(event, item) => handleKey(event, 0, item)}
      />
      {openEntry ? (
        <ExtensionColumn
          title={extensionLabel(openEntry.ext, t("extensions.noExtension"))}
          count={fileItems.length}
          items={fileItems}
          activeId={null}
          selected={selectionColumn > 0 ? selected : undefined}
          hoveredId={hoveredId}
          locale={locale}
          kit={kit}
          actedRows={actedRows}
          onHoverId={onHoverId}
          onFocusItem={setFocusedId}
          onChoose={(item, mode) => choose(1, item, mode)}
          onActivate={activate}
          onContextRow={chooseContext}
          onKey={(event, item) => handleKey(event, 1, item)}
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

interface ExtensionColumnProps {
  title: string;
  count: number;
  items: ColumnItem[];
  activeId: number | null;
  selected: ReadonlySet<number> | undefined;
  hoveredId: number | null;
  locale: string;
  kit: ListKit;
  actedRows: NodeRow[];
  onHoverId: (id: number | null) => void;
  onFocusItem: (id: number | undefined) => void;
  onChoose: (item: ColumnItem, mode: SelectMode) => void;
  onActivate: (item: ColumnItem) => void;
  onContextRow: (item: ColumnItem) => void;
  onKey: (
    event: ReactKeyboardEvent<HTMLUListElement>,
    item: ColumnItem | undefined,
  ) => void;
}

function ExtensionColumn({
  title,
  count,
  items,
  activeId,
  selected,
  hoveredId,
  locale,
  kit,
  actedRows,
  onHoverId,
  onFocusItem,
  onChoose,
  onActivate,
  onContextRow,
  onKey,
}: ExtensionColumnProps) {
  const { t } = useTranslation();
  const { containerRef, onKeyDown, getItemProps } =
    useListNavigation<HTMLUListElement>({
      itemSelector: COLUMN_ITEM_SELECTOR,
      roving: true,
    });

  return (
    <section className="miller-column" aria-label={title}>
      <header className="miller-column-head">
        <span className="miller-column-title" dir="auto">
          {title}
        </span>
        <span className="miller-column-count">{count}</span>
      </header>
      <ul
        className="miller-column-list"
        ref={containerRef}
        onKeyDown={(event) => {
          onKeyDown(event);
          if (event.defaultPrevented) return;
          const index =
            event.target instanceof HTMLElement
              ? Number(event.target.dataset.index)
              : Number.NaN;
          onKey(event, Number.isInteger(index) ? items[index] : undefined);
        }}
      >
        {items.length === 0 ? (
          <li className="miller-column-empty">{t("chart.empty")}</li>
        ) : (
          items.map((item, index) => {
            const itemProps = getItemProps(index);
            const isSelected = selected?.has(item.id) ?? false;
            const isFile = item.kind === "file";
            const row = item.row;
            return (
              <li key={item.key}>
                <button
                  type="button"
                  className={cn(
                    "miller-item",
                    (activeId === item.id || isSelected) && "is-active",
                    row && hoveredId === row.id && "is-hovered",
                    row && kit.queuedIds.has(row.id) && "is-queued",
                    row && kit.carriedIds.has(row.id) && "is-carried",
                  )}
                  data-index={index}
                  data-name={item.name}
                  aria-pressed={isSelected}
                  aria-keyshortcuts={
                    isFile && !kit.readOnly ? "Delete" : undefined
                  }
                  onMouseEnter={() => {
                    if (row) onHoverId(row.id);
                  }}
                  onMouseLeave={() => {
                    if (row) onHoverId(null);
                  }}
                  onPointerDown={(event) => {
                    if (!row || kit.readOnly) return;
                    kit.grab(
                      event,
                      actedRows.some((acted) => acted.id === row.id)
                        ? actedRows
                        : [row],
                    );
                  }}
                  onClick={(event) => {
                    event.currentTarget.focus({ preventScroll: true });
                    onChoose(item, selectModeFor(event));
                  }}
                  onDoubleClick={() => onActivate(item)}
                  onContextMenu={() => {
                    if (isFile) onContextRow(item);
                  }}
                  onDragStart={(event) => event.preventDefault()}
                  {...itemProps}
                  onFocus={() => {
                    itemProps.onFocus?.();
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
                    <CaretRightIcon
                      size={12}
                      className="miller-item-chevron rtl-flip"
                    />
                  ) : null}
                </button>
                {row ? (
                  <RowFeedback
                    feedback={kit.feedback.get(row.id) ?? null}
                    onDismiss={() => kit.clearRowFeedback(row.id)}
                  />
                ) : null}
              </li>
            );
          })
        )}
      </ul>
    </section>
  );
}
