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
import {
  FileIcon,
  FolderIcon,
  LinkIcon,
  WarningCircleIcon,
} from "@phosphor-icons/react";
import { DisclosureChevron } from "@/components/Disclosure";
import { useListNavigation } from "@/hooks/useListNavigation";
import type { FeedbackItem } from "@/lib/feedback";
import { HIDDEN_NODE_ID } from "@/lib/hidden";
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
import { effectiveIds } from "@/lib/selection";
import { useAppStore } from "@/lib/store";
import type { ChartMetric, LayoutNode, NodeRow } from "@/lib/types";
import {
  childItems,
  itemNode,
  selectModeFor,
  sortRows,
  useFolderPages,
  useRowSelection,
  type ListItem,
  type ListSortField,
} from "./listItems";
import type { ListKit } from "./ScanListView";
import { layoutRow, rowBytes } from "./useRowActions";

type RowItem = ListItem & { kind: "row" };
type HiddenItem = ListItem & { kind: "hidden" };

interface FlatItem {
  item: ListItem;
  depth: number;
}

export interface ScanTableViewProps {
  scanId: string;
  root: LayoutNode;
  metric: ChartMetric;
  locale: string;
  filterActive: boolean;
  hoveredId?: number | null;
  onHoverId?: (id: number | null) => void;
  onSelectionIdsChange: (ids: number[]) => void;
  onFocus: (id: number) => void;
  kit: ListKit;
  /** Flat filter matches, listed with their location instead of the tree. */
  matches?: NodeRow[] | null;
}

const ROW_SELECTOR = ".pro-table-row";
const ROW_HEIGHT = 36;

function measureRow(element: Element, entry: ResizeObserverEntry | undefined) {
  const box = entry?.borderBoxSize?.[0];
  const size = box ? box.blockSize : element.getBoundingClientRect().height;
  return size ? Math.round(size) : ROW_HEIGHT;
}

interface HiddenTableRowProps {
  item: HiddenItem;
  index: number;
  depth: number;
  start: number;
  tabIndex: number;
  rootTotal: number;
  locale: string;
  hasExpandable: boolean;
  label: string;
  onActivate: (item: ListItem) => void;
  onFocusIndex: (index: number) => void;
}

const HiddenTableRow = memo(function HiddenTableRow({
  item,
  index,
  depth,
  start,
  tabIndex,
  rootTotal,
  locale,
  hasExpandable,
  label,
  onActivate,
  onFocusIndex,
}: HiddenTableRowProps) {
  const indent =
    depth > 0 ? { paddingInlineStart: `${depth * 18}px` } : undefined;
  return (
    <div
      role="row"
      aria-level={depth + 1}
      data-index={index}
      data-name={label}
      tabIndex={tabIndex}
      className="pro-table-row is-summary is-hidden-space"
      style={{ transform: `translateY(${start}px)` }}
      onClick={() => onActivate(item)}
      onFocus={() => onFocusIndex(index)}
    >
      <div className="pro-table-cell is-name" style={indent}>
        {hasExpandable ? (
          <span className="pro-table-twist-spacer" aria-hidden="true" />
        ) : null}
        <WarningCircleIcon size={14} className="pro-table-icon" />
        <span className="pro-table-name">{label}</span>
      </div>
      <div className="pro-table-cell is-size">
        <strong>{formatBytes(item.bytes, locale)}</strong>
      </div>
      <div className="pro-table-cell is-share">
        {formatPercent(percentOf(item.bytes, rootTotal), locale)}
      </div>
      <div className="pro-table-cell is-items" />
      <div className="pro-table-cell is-mtime" />
    </div>
  );
});

interface TableRowProps {
  item: RowItem;
  index: number;
  depth: number;
  start: number;
  tabIndex: number;
  metric: ChartMetric;
  rootTotal: number;
  locale: string;
  showLocation: boolean;
  hasExpandable: boolean;
  isExpanded: boolean;
  isSelected: boolean;
  isHovered: boolean;
  isQueued: boolean;
  isCarried: boolean;
  readOnly: boolean;
  feedback: FeedbackItem | null;
  measureRef?: (node: Element | null) => void;
  collapseLabel: string;
  expandLabel: string;
  onHoverId?: (id: number | null) => void;
  onToggleOpen: (item: RowItem, open: boolean) => void;
  onRowPointerDown: (
    event: ReactPointerEvent<HTMLDivElement>,
    row: NodeRow,
    actionable: boolean,
  ) => void;
  onRowClick: (
    event: ReactMouseEvent<HTMLDivElement>,
    row: NodeRow,
    actionable: boolean,
  ) => void;
  onActivate: (item: ListItem) => void;
  onRowContextMenu: (
    row: NodeRow,
    actionable: boolean,
    isSelected: boolean,
  ) => void;
  onFocusIndex: (index: number) => void;
  onClearFeedback: (id: number) => void;
}

const TableRow = memo(function TableRow({
  item,
  index,
  depth,
  start,
  tabIndex,
  metric,
  rootTotal,
  locale,
  showLocation,
  hasExpandable,
  isExpanded,
  isSelected,
  isHovered,
  isQueued,
  isCarried,
  readOnly,
  feedback,
  measureRef,
  collapseLabel,
  expandLabel,
  onHoverId,
  onToggleOpen,
  onRowPointerDown,
  onRowClick,
  onActivate,
  onRowContextMenu,
  onFocusIndex,
  onClearFeedback,
}: TableRowProps) {
  const { row, expandable, actionable } = item;
  const bytes = rowBytes(row, metric);
  const share = percentOf(bytes, rootTotal);
  const indent =
    depth > 0 ? { paddingInlineStart: `${depth * 18}px` } : undefined;
  const Icon = row.is_dir
    ? FolderIcon
    : row.kind === "symlink"
      ? LinkIcon
      : FileIcon;

  return (
    <div
      role="row"
      aria-level={depth + 1}
      aria-expanded={expandable ? isExpanded : undefined}
      aria-selected={isSelected}
      aria-keyshortcuts={actionable && !readOnly ? "Delete" : undefined}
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
      onPointerDown={(event) => onRowPointerDown(event, row, actionable)}
      onClick={(event) => onRowClick(event, row, actionable)}
      onDoubleClick={() => onActivate(item)}
      onContextMenu={() => onRowContextMenu(row, actionable, isSelected)}
      onDragStart={(event) => event.preventDefault()}
      onFocus={() => onFocusIndex(index)}
    >
      <div className="pro-table-cell is-name" style={indent}>
        {expandable ? (
          <button
            type="button"
            className="pro-table-twist"
            tabIndex={-1}
            aria-label={isExpanded ? collapseLabel : expandLabel}
            onClick={(event) => {
              event.stopPropagation();
              onToggleOpen(item, !isExpanded);
            }}
            onDoubleClick={(event) => event.stopPropagation()}
          >
            <DisclosureChevron
              open={isExpanded}
              placement="leading"
              size={12}
            />
          </button>
        ) : hasExpandable ? (
          <span className="pro-table-twist-spacer" aria-hidden="true" />
        ) : null}
        <Icon size={14} className="pro-table-icon" />
        <span className="pro-table-name" dir="auto">
          {row.name}
        </span>
      </div>
      {showLocation ? (
        <div className="pro-table-cell is-location">
          <span className="pro-table-name" dir="auto">
            {parentPath(row.path)}
          </span>
        </div>
      ) : null}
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
      <div className="pro-table-cell is-items">
        {row.is_dir ? formatCount(row.file_count, locale) : "—"}
      </div>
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

export default function ScanTableView({
  scanId,
  root,
  metric,
  locale,
  filterActive,
  hoveredId = null,
  onHoverId,
  onSelectionIdsChange,
  onFocus,
  kit,
  matches = null,
}: ScanTableViewProps) {
  const { t } = useTranslation();
  const platform = useAppStore((state) => state.platform);
  const resetKey = `${scanId}:${root.id}:${filterActive}`;
  const [expanded, setExpanded] = useState<Set<number>>(() => new Set());
  const { sort, toggleSort } = kit;
  const { pages, load } = useFolderPages(
    scanId,
    metric,
    resetKey,
    kit.complete ? root.id : null,
  );

  useEffect(() => {
    setExpanded(new Set());
  }, [resetKey]);

  const rootTotal = Math.max(1, rowBytes(layoutRow(root), metric));

  const flat = useMemo<FlatItem[]>(() => {
    if (matches) {
      return sortRows(matches, sort, metric).map((row) => ({
        depth: 0,
        item: {
          kind: "row",
          key: `match:${row.id}`,
          row,
          node: null,
          parentId: root.id,
          actionable: true,
          expandable: false,
        },
      }));
    }
    const out: FlatItem[] = [];
    const walk = (parent: LayoutNode, depth: number) => {
      const items = childItems(parent, pages.get(parent.id), metric, sort, {
        top: depth === 0,
        filterActive,
      });
      for (const item of items) {
        out.push({ item, depth });
        if (
          item.kind === "row" &&
          item.expandable &&
          expanded.has(item.row.id)
        ) {
          walk(itemNode(item), depth + 1);
        }
      }
    };
    walk(root, 0);
    return out;
  }, [matches, root, pages, metric, sort, filterActive, expanded]);

  const hasExpandable = useMemo(
    () => flat.some(({ item }) => item.kind === "row" && item.expandable),
    [flat],
  );

  const rowsById = useMemo(() => {
    const map = new Map<number, RowItem>();
    for (const { item } of flat) {
      if (item.kind === "row") map.set(item.row.id, item);
    }
    return map;
  }, [flat]);
  const order = useMemo(
    () =>
      flat.flatMap(({ item }) =>
        item.kind === "row" && item.actionable ? [item.row.id] : [],
      ),
    [flat],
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
      count: flat.length,
      onActivate: (index) => virtualizer.scrollToIndex(index),
    });

  // eslint-disable-next-line react-hooks/incompatible-library
  const virtualizer = useVirtualizer({
    count: flat.length,
    getScrollElement: () => containerRef.current,
    estimateSize: () => ROW_HEIGHT,
    overscan: 6,
    getItemKey: (index) => flat[index]?.item.key ?? index,
    measureElement: measureRow,
  });

  const focused = flat[Math.min(activeIndex, flat.length - 1)]?.item;
  const focusedRowId =
    focused?.kind === "row" && focused.actionable ? focused.row.id : undefined;
  const actedRows = useMemo(
    () =>
      effectiveIds(selection, order, focusedRowId)
        .map((id) => rowsById.get(id)?.row)
        .filter((row): row is NodeRow => Boolean(row)),
    [focusedRowId, order, rowsById, selection],
  );
  const actedRowsRef = useRef(actedRows);
  useEffect(() => {
    actedRowsRef.current = actedRows;
  }, [actedRows]);
  const { setActed, actions, readOnly, grab, menuFor, clearRowFeedback } = kit;
  useEffect(() => {
    setActed(() => actedRows);
  }, [actedRows, setActed]);

  const setOpen = useCallback(
    (item: RowItem, open: boolean) => {
      if (open) load(item.row.id);
      setExpanded((prev) => {
        if (prev.has(item.row.id) === open) return prev;
        const next = new Set(prev);
        if (open) next.add(item.row.id);
        else next.delete(item.row.id);
        return next;
      });
    },
    [load],
  );

  const activate = useCallback(
    (item: ListItem) => {
      if (item.kind === "hidden") onFocus(HIDDEN_NODE_ID);
      else if (item.actionable) actions.activate(item.row);
      else onFocus(item.row.id);
    },
    [actions, onFocus],
  );

  const onRowPointerDown = useCallback(
    (
      event: ReactPointerEvent<HTMLDivElement>,
      row: NodeRow,
      actionable: boolean,
    ) => {
      if (!actionable || readOnly) return;
      const current = actedRowsRef.current;
      grab(
        event,
        current.some((acted) => acted.id === row.id) ? current : [row],
      );
    },
    [grab, readOnly],
  );

  const onRowClick = useCallback(
    (
      event: ReactMouseEvent<HTMLDivElement>,
      row: NodeRow,
      actionable: boolean,
    ) => {
      if (actionable) select(row.id, selectModeFor(event));
    },
    [select],
  );

  const onRowContextMenu = useCallback(
    (row: NodeRow, actionable: boolean, isSelected: boolean) => {
      if (!actionable) return;
      if (!isSelected) select(row.id, "replace");
      menuFor(row, isSelected ? actedRowsRef.current : [row]);
    },
    [menuFor, select],
  );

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
    if (focused.kind !== "row") return;
    if (event.key === "ArrowRight" || event.key === "ArrowLeft") {
      const opening =
        (event.key === "ArrowRight") !==
        (document.documentElement.dir === "rtl");
      if (!focused.expandable) return;
      event.preventDefault();
      setOpen(focused, opening);
      return;
    }
    if (!focused.actionable || kit.readOnly) return;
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

  const sortIndicator = (field: ListSortField) =>
    sort.field === field ? (sort.desc ? " ↓" : " ↑") : "";
  const ariaSort = (field: ListSortField) =>
    sort.field === field ? (sort.desc ? "descending" : "ascending") : "none";
  const hiddenLabel = t("coverage.hiddenTitle");
  const collapseLabel = t("common.collapse");
  const expandLabel = t("common.expand");
  const showLocation = Boolean(matches);

  return (
    <div
      className={cn("pro-table-view", matches && "has-location")}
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
            {t("inspector.name")}
            {sortIndicator("name")}
          </button>
        </span>
        {matches ? (
          <span className="pro-table-col is-location" role="columnheader">
            {t("chart.location")}
          </span>
        ) : null}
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
            const entry = flat[vRow.index];
            if (!entry) return null;
            const { item, depth } = entry;
            const tabIndex = vRow.index === activeIndex ? 0 : -1;

            if (item.kind !== "row") {
              return (
                <HiddenTableRow
                  key={item.key}
                  item={item}
                  index={vRow.index}
                  depth={depth}
                  start={vRow.start}
                  tabIndex={tabIndex}
                  rootTotal={rootTotal}
                  locale={locale}
                  hasExpandable={hasExpandable}
                  label={hiddenLabel}
                  onActivate={activate}
                  onFocusIndex={setActiveIndex}
                />
              );
            }

            const { row, expandable } = item;
            const rowFeedback = kit.feedback.get(row.id) ?? null;

            return (
              <TableRow
                key={item.key}
                item={item}
                index={vRow.index}
                depth={depth}
                start={vRow.start}
                tabIndex={tabIndex}
                metric={metric}
                rootTotal={rootTotal}
                locale={locale}
                showLocation={showLocation}
                hasExpandable={hasExpandable}
                isExpanded={expandable && expanded.has(row.id)}
                isSelected={selected.has(row.id)}
                isHovered={hoveredId === row.id}
                isQueued={kit.queuedIds.has(row.id)}
                isCarried={kit.carriedIds.has(row.id)}
                readOnly={readOnly}
                feedback={rowFeedback}
                measureRef={
                  rowFeedback ? virtualizer.measureElement : undefined
                }
                collapseLabel={collapseLabel}
                expandLabel={expandLabel}
                onHoverId={onHoverId}
                onToggleOpen={setOpen}
                onRowPointerDown={onRowPointerDown}
                onRowClick={onRowClick}
                onActivate={activate}
                onRowContextMenu={onRowContextMenu}
                onFocusIndex={setActiveIndex}
                onClearFeedback={clearRowFeedback}
              />
            );
          })}
        </div>
      </div>
    </div>
  );
}

function parentPath(path: string): string {
  const cut = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  return cut > 0 ? path.slice(0, cut) : path;
}
