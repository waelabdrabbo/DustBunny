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
import { useTranslation } from "react-i18next";
import {
  CaretRightIcon,
  FileIcon,
  FolderIcon,
  LinkIcon,
  WarningCircleIcon,
} from "@phosphor-icons/react";
import { useListNavigation } from "@/hooks/useListNavigation";
import RowFeedback from "@/components/RowFeedback";
import type { FeedbackItem } from "@/lib/feedback";
import { HIDDEN_NODE_ID } from "@/lib/hidden";
import { cn, formatBytes, percentOf } from "@/lib/format";
import { matchesModifier } from "@/lib/platform";
import { canQuickLook } from "@/lib/quickLook";
import { effectiveIds, type SelectMode } from "@/lib/selection";
import { useAppStore } from "@/lib/store";
import type { ChartMetric, LayoutNode, NodeRow } from "@/lib/types";
import {
  childItems,
  itemNode,
  selectModeFor,
  useFolderPages,
  useRowSelection,
  type ListItem,
} from "./listItems";
import type { ListKit } from "./ScanListView";
import { layoutRow, rowBytes } from "./useRowActions";

type RowItem = ListItem & { kind: "row" };
type HiddenItem = ListItem & { kind: "hidden" };
const ITEM_SELECTOR = ".miller-item";
const ROW_HEIGHT = 28;
const ROW_GAP = 2;

function measureRow(element: Element, entry: ResizeObserverEntry | undefined) {
  const box = entry?.borderBoxSize?.[0];
  const size = box ? box.blockSize : element.getBoundingClientRect().height;
  return size ? Math.round(size) : ROW_HEIGHT;
}

export interface MillerColumnsViewProps {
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
}

interface Column {
  key: string;
  title: string;
  parentBytes: number;
  items: ListItem[];
}

function columnElement(
  scroller: HTMLElement | null,
  index: number,
): HTMLElement | undefined {
  const columns = scroller?.querySelectorAll<HTMLElement>(".miller-column");
  return columns?.[index];
}

export default function MillerColumnsView({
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
}: MillerColumnsViewProps) {
  const { t } = useTranslation();
  const scrollerRef = useRef<HTMLDivElement>(null);
  const resetKey = `${scanId}:${root.id}:${filterActive}`;
  const [trail, setTrail] = useState<RowItem[]>([]);
  const [selectionColumn, setSelectionColumn] = useState(0);
  const [focusedId, setFocusedId] = useState<number | undefined>(undefined);
  const pendingFocusColumn = useRef<number | null>(null);
  const { sort, setActed, actions, readOnly, grab, menuFor, queue } = kit;
  const { pages, load } = useFolderPages(
    scanId,
    metric,
    resetKey,
    kit.complete ? root.id : null,
  );

  useEffect(() => {
    setTrail([]);
    setSelectionColumn(0);
  }, [resetKey]);

  useEffect(() => {
    const el = scrollerRef.current;
    if (el?.scrollTo) {
      el.scrollTo({ left: el.scrollWidth, behavior: "smooth" });
    }
  }, [trail.length]);

  const columns = useMemo<Column[]>(() => {
    const cols: Column[] = [
      {
        key: `root-${root.id}`,
        title: root.name,
        parentBytes: Math.max(1, rowBytes(layoutRow(root), metric)),
        items: childItems(root, pages.get(root.id), metric, sort, {
          top: true,
          filterActive,
        }),
      },
    ];
    for (const item of trail) {
      if (!item.expandable) break;
      const node = itemNode(item);
      cols.push({
        key: `col-${node.id}`,
        title: node.name,
        parentBytes: Math.max(1, rowBytes(item.row, metric)),
        items: childItems(node, pages.get(node.id), metric, sort, {
          top: false,
          filterActive,
        }),
      });
    }
    return cols;
  }, [root, trail, pages, metric, sort, filterActive]);

  useEffect(() => {
    const column = pendingFocusColumn.current;
    if (column === null) return;
    const target = columnElement(
      scrollerRef.current,
      column,
    )?.querySelector<HTMLElement>(ITEM_SELECTOR);
    if (target) {
      pendingFocusColumn.current = null;
      target.focus();
    }
  });

  const selectionItems = columns[selectionColumn]?.items;
  const order = useMemo(
    () =>
      (selectionItems ?? []).flatMap((item) =>
        item.kind === "row" && item.actionable ? [item.row.id] : [],
      ),
    [selectionItems],
  );
  const rowsById = useMemo(() => {
    const map = new Map<number, RowItem>();
    for (const column of columns) {
      for (const item of column.items) {
        if (item.kind === "row") map.set(item.row.id, item);
      }
    }
    return map;
  }, [columns]);
  const { selection, selected, select, clear } = useRowSelection(
    order,
    ITEM_SELECTOR,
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
        .map((id) => rowsById.get(id)?.row)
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

  const open = useCallback(
    (columnIndex: number, item: RowItem) => {
      setTrail((current) => [...current.slice(0, columnIndex), item]);
      if (item.expandable) load(item.row.id);
    },
    [load],
  );

  const choose = useCallback(
    (columnIndex: number, item: RowItem, mode: SelectMode) => {
      const sameColumn = columnIndex === selectionColumnRef.current;
      setSelectionColumn(columnIndex);
      const effective = sameColumn ? mode : "replace";
      if (item.actionable) select(item.row.id, effective);
      if (effective === "replace") open(columnIndex, item);
      else setTrail((current) => current.slice(0, columnIndex));
    },
    [open, select],
  );

  const activate = useCallback(
    (item: ListItem) => {
      if (item.kind === "hidden") onFocus(HIDDEN_NODE_ID);
      else if (item.actionable) actions.activate(item.row);
      else onFocus(item.row.id);
    },
    [actions, onFocus],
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

  const onContextRow = useCallback(
    (columnIndex: number, item: RowItem) => {
      const inSelection =
        columnIndex === selectionColumnRef.current &&
        selectedRef.current.has(item.row.id);
      if (!inSelection) {
        choose(columnIndex, item, "replace");
      }
      menuFor(item.row, inSelection ? actedRowsRef.current : [item.row]);
    },
    [choose, menuFor],
  );

  const onColumnKey = useCallback(
    (
      columnIndex: number,
      event: ReactKeyboardEvent<HTMLDivElement>,
      item: ListItem | undefined,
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
        setSelectionColumn(columnIndex - 1);
        const parent = columnElement(
          scrollerRef.current,
          columnIndex - 1,
        )?.querySelector<HTMLElement>(`${ITEM_SELECTOR}.is-active`);
        parent?.focus();
        return;
      }
      if (item.kind !== "row") return;
      if (event.key === forward && item.expandable) {
        event.preventDefault();
        choose(columnIndex, item, "replace");
        pendingFocusColumn.current = columnIndex + 1;
        return;
      }
      if (!item.actionable || readOnly) return;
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

  return (
    <div
      className="miller-columns-view"
      ref={scrollerRef}
      role="region"
      aria-label={t("chart.columnsView")}
    >
      {columns.map((column, columnIndex) => (
        <MillerColumn
          key={column.key}
          columnIndex={columnIndex}
          column={column}
          activeId={trail[columnIndex]?.row.id ?? null}
          selected={columnIndex === selectionColumn ? selected : undefined}
          hoveredId={hoveredId}
          locale={locale}
          metric={metric}
          kit={kit}
          onHoverId={onHoverId}
          onFocusItem={setFocusedId}
          onGrabRow={onGrabRow}
          onChoose={choose}
          onActivate={activate}
          onContextRow={onContextRow}
          onKey={onColumnKey}
        />
      ))}
    </div>
  );
}

interface MillerHiddenRowProps {
  item: HiddenItem;
  index: number;
  start: number;
  tabIndex: number;
  locale: string;
  label: string;
  onActivate: (item: ListItem) => void;
  onFocusIndex: (index: number) => void;
  onFocusItem: (id: number | undefined) => void;
}

const MillerHiddenRow = memo(function MillerHiddenRow({
  item,
  index,
  start,
  tabIndex,
  locale,
  label,
  onActivate,
  onFocusIndex,
  onFocusItem,
}: MillerHiddenRowProps) {
  return (
    <div
      role="listitem"
      className="miller-item-slot"
      style={{ transform: `translateY(${start}px)` }}
    >
      <button
        type="button"
        className="miller-item is-summary is-hidden-space"
        data-index={index}
        data-name={label}
        tabIndex={tabIndex}
        onClick={() => onActivate(item)}
        onFocus={() => {
          onFocusIndex(index);
          onFocusItem(undefined);
        }}
      >
        <WarningCircleIcon size={14} className="miller-item-icon" />
        <span className="miller-item-name">{label}</span>
        <span className="miller-item-size">
          {formatBytes(item.bytes, locale)}
        </span>
      </button>
    </div>
  );
});

interface MillerRowProps {
  columnIndex: number;
  item: RowItem;
  index: number;
  start: number;
  tabIndex: number;
  parentBytes: number;
  metric: ChartMetric;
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
  onChoose: (columnIndex: number, item: RowItem, mode: SelectMode) => void;
  onActivate: (item: ListItem) => void;
  onContextRow: (columnIndex: number, item: RowItem) => void;
  onClearFeedback: (id: number) => void;
}

const MillerRow = memo(function MillerRow({
  columnIndex,
  item,
  index,
  start,
  tabIndex,
  parentBytes,
  metric,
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
}: MillerRowProps) {
  const { row, actionable } = item;
  const bytes = rowBytes(row, metric);
  const share = percentOf(bytes, parentBytes);
  const Icon = row.is_dir
    ? FolderIcon
    : row.kind === "symlink"
      ? LinkIcon
      : FileIcon;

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
        data-name={row.name}
        tabIndex={tabIndex}
        aria-pressed={isSelected}
        aria-keyshortcuts={actionable && !readOnly ? "Delete" : undefined}
        onMouseEnter={onHoverId ? () => onHoverId(row.id) : undefined}
        onMouseLeave={onHoverId ? () => onHoverId(null) : undefined}
        onPointerDown={(event) => {
          if (actionable) onGrabRow(event, row);
        }}
        onClick={handleClick}
        onDoubleClick={() => onActivate(item)}
        onContextMenu={() => {
          if (actionable) onContextRow(columnIndex, item);
        }}
        onDragStart={(event) => event.preventDefault()}
        onFocus={() => {
          onFocusIndex(index);
          onFocusItem(actionable ? row.id : undefined);
        }}
      >
        <span
          className="miller-item-bar"
          style={{ inlineSize: `${Math.max(2, share * 100)}%` }}
          aria-hidden="true"
        />
        <Icon size={14} className="miller-item-icon" />
        <span className="miller-item-name" dir="auto">
          {row.name}
        </span>
        <span className="miller-item-size">{formatBytes(bytes, locale)}</span>
        {item.expandable ? (
          <CaretRightIcon size={12} className="miller-item-chevron rtl-flip" />
        ) : null}
      </button>
      {feedback ? (
        <RowFeedback
          feedback={feedback}
          onDismiss={() => onClearFeedback(row.id)}
        />
      ) : null}
    </div>
  );
});

interface MillerColumnProps {
  columnIndex: number;
  column: Column;
  activeId: number | null;
  selected: ReadonlySet<number> | undefined;
  hoveredId: number | null;
  locale: string;
  metric: ChartMetric;
  kit: ListKit;
  onHoverId?: (id: number | null) => void;
  onFocusItem: (id: number | undefined) => void;
  onGrabRow: (
    event: ReactPointerEvent<HTMLButtonElement>,
    row: NodeRow,
  ) => void;
  onChoose: (columnIndex: number, item: RowItem, mode: SelectMode) => void;
  onActivate: (item: ListItem) => void;
  onContextRow: (columnIndex: number, item: RowItem) => void;
  onKey: (
    columnIndex: number,
    event: ReactKeyboardEvent<HTMLDivElement>,
    item: ListItem | undefined,
  ) => void;
}

const MillerColumn = memo(function MillerColumn({
  columnIndex,
  column,
  activeId,
  selected,
  hoveredId,
  locale,
  metric,
  kit,
  onHoverId,
  onFocusItem,
  onGrabRow,
  onChoose,
  onActivate,
  onContextRow,
  onKey,
}: MillerColumnProps) {
  const { t } = useTranslation();
  const { containerRef, onKeyDown, activeIndex, setActiveIndex } =
    useListNavigation<HTMLDivElement>({
      itemSelector: ITEM_SELECTOR,
      roving: true,
      count: column.items.length,
      onActivate: (index) => virtualizer.scrollToIndex(index),
    });

  // eslint-disable-next-line react-hooks/incompatible-library
  const virtualizer = useVirtualizer({
    count: column.items.length,
    getScrollElement: () => containerRef.current,
    estimateSize: () => ROW_HEIGHT,
    gap: ROW_GAP,
    paddingStart: 4,
    paddingEnd: 4,
    overscan: 6,
    getItemKey: (index) => column.items[index]?.key ?? index,
    measureElement: measureRow,
  });

  const rowCount = useMemo(
    () => column.items.filter((item) => item.kind === "row").length,
    [column.items],
  );
  const hiddenLabel = t("coverage.hiddenTitle");

  return (
    <section className="miller-column" aria-label={column.title}>
      <header className="miller-column-head">
        <span className="miller-column-title" dir="auto">
          {column.title}
        </span>
        <span className="miller-column-count">{rowCount}</span>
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
            Number.isInteger(index) ? column.items[index] : undefined,
          );
        }}
      >
        {column.items.length === 0 ? (
          <div className="miller-column-empty">{t("chart.empty")}</div>
        ) : (
          <div
            className="miller-column-body"
            style={{ blockSize: `${virtualizer.getTotalSize()}px` }}
          >
            {virtualizer.getVirtualItems().map((vRow) => {
              const item = column.items[vRow.index];
              if (!item) return null;
              const tabIndex = vRow.index === activeIndex ? 0 : -1;
              if (item.kind !== "row") {
                return (
                  <MillerHiddenRow
                    key={item.key}
                    item={item}
                    index={vRow.index}
                    start={vRow.start}
                    tabIndex={tabIndex}
                    locale={locale}
                    label={hiddenLabel}
                    onActivate={onActivate}
                    onFocusIndex={setActiveIndex}
                    onFocusItem={onFocusItem}
                  />
                );
              }
              const { row } = item;
              const rowFeedback = kit.feedback.get(row.id) ?? null;
              return (
                <MillerRow
                  key={item.key}
                  columnIndex={columnIndex}
                  item={item}
                  index={vRow.index}
                  start={vRow.start}
                  tabIndex={tabIndex}
                  parentBytes={column.parentBytes}
                  metric={metric}
                  locale={locale}
                  isActive={activeId === row.id}
                  isSelected={selected?.has(row.id) ?? false}
                  isHovered={hoveredId === row.id}
                  isQueued={kit.queuedIds.has(row.id)}
                  isCarried={kit.carriedIds.has(row.id)}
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
