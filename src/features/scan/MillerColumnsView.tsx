import {
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
} from "react";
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
const ITEM_SELECTOR = ".miller-item";

export interface MillerColumnsViewProps {
  scanId: string;
  root: LayoutNode;
  metric: ChartMetric;
  locale: string;
  filterActive: boolean;
  hoveredId: number | null;
  onHoverId: (id: number | null) => void;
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
  hoveredId,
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
  const { sort } = kit;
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
  const { setActed } = kit;
  useEffect(() => {
    setActed(() => actedRows);
  }, [actedRows, setActed]);

  const open = (columnIndex: number, item: RowItem) => {
    setTrail((current) => [...current.slice(0, columnIndex), item]);
    if (item.expandable) load(item.row.id);
  };

  const choose = (columnIndex: number, item: RowItem, mode: SelectMode) => {
    const sameColumn = columnIndex === selectionColumn;
    setSelectionColumn(columnIndex);
    const effective = sameColumn ? mode : "replace";
    if (item.actionable) select(item.row.id, effective);
    if (effective === "replace") open(columnIndex, item);
    else setTrail((current) => current.slice(0, columnIndex));
  };

  const activate = (item: ListItem) => {
    if (item.kind === "hidden") onFocus(HIDDEN_NODE_ID);
    else if (item.actionable) kit.actions.activate(item.row);
    else onFocus(item.row.id);
  };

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
          column={column}
          activeId={trail[columnIndex]?.row.id ?? null}
          selected={columnIndex === selectionColumn ? selected : undefined}
          hoveredId={hoveredId}
          locale={locale}
          metric={metric}
          kit={kit}
          actedRows={actedRows}
          onHoverId={onHoverId}
          onFocusItem={setFocusedId}
          onChoose={(item, mode) => choose(columnIndex, item, mode)}
          onActivate={activate}
          onContextRow={(item) => {
            const inSelection =
              columnIndex === selectionColumn && selected.has(item.row.id);
            if (!inSelection) {
              choose(columnIndex, item, "replace");
            }
            kit.menuFor(item.row, inSelection ? actedRows : [item.row]);
          }}
          onKey={(event, item) => {
            const mod = matchesModifier(event, useAppStore.getState().platform);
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
            if (!item.actionable || kit.readOnly) return;
            if (event.key === " " && !mod && !event.altKey && canQuickLook()) {
              event.preventDefault();
              void kit.actions.preview(
                actedRows.length > 0 ? actedRows : [item.row],
              );
              return;
            }
            if (event.key === "Delete" && actedRows.length > 0) {
              event.preventDefault();
              kit.queue(actedRows);
            }
          }}
        />
      ))}
    </div>
  );
}

interface MillerColumnProps {
  column: Column;
  activeId: number | null;
  selected: ReadonlySet<number> | undefined;
  hoveredId: number | null;
  locale: string;
  metric: ChartMetric;
  kit: ListKit;
  actedRows: NodeRow[];
  onHoverId: (id: number | null) => void;
  onFocusItem: (id: number | undefined) => void;
  onChoose: (item: RowItem, mode: SelectMode) => void;
  onActivate: (item: ListItem) => void;
  onContextRow: (item: RowItem) => void;
  onKey: (
    event: ReactKeyboardEvent<HTMLUListElement>,
    item: ListItem | undefined,
  ) => void;
}

function MillerColumn({
  column,
  activeId,
  selected,
  hoveredId,
  locale,
  metric,
  kit,
  actedRows,
  onHoverId,
  onFocusItem,
  onChoose,
  onActivate,
  onContextRow,
  onKey,
}: MillerColumnProps) {
  const { t } = useTranslation();
  const { containerRef, onKeyDown, getItemProps } =
    useListNavigation<HTMLUListElement>({
      itemSelector: ITEM_SELECTOR,
      roving: true,
    });
  const rowCount = column.items.filter((item) => item.kind === "row").length;

  return (
    <section className="miller-column" aria-label={column.title}>
      <header className="miller-column-head">
        <span className="miller-column-title" dir="auto">
          {column.title}
        </span>
        <span className="miller-column-count">{rowCount}</span>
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
          onKey(
            event,
            Number.isInteger(index) ? column.items[index] : undefined,
          );
        }}
      >
        {column.items.length === 0 ? (
          <li className="miller-column-empty">{t("chart.empty")}</li>
        ) : (
          column.items.map((item, index) => {
            const itemProps = getItemProps(index);
            if (item.kind !== "row") {
              const label = t("coverage.hiddenTitle");
              return (
                <li key={item.key}>
                  <button
                    type="button"
                    className="miller-item is-summary is-hidden-space"
                    data-index={index}
                    data-name={label}
                    onClick={() => onActivate(item)}
                    {...itemProps}
                  >
                    <WarningCircleIcon size={14} className="miller-item-icon" />
                    <span className="miller-item-name">{label}</span>
                    <span className="miller-item-size">
                      {formatBytes(item.bytes, locale)}
                    </span>
                  </button>
                </li>
              );
            }
            const { row, actionable } = item;
            const bytes = rowBytes(row, metric);
            const share = percentOf(bytes, column.parentBytes);
            const isSelected = selected?.has(row.id) ?? false;
            const Icon = row.is_dir
              ? FolderIcon
              : row.kind === "symlink"
                ? LinkIcon
                : FileIcon;
            return (
              <li key={item.key}>
                <button
                  type="button"
                  className={cn(
                    "miller-item",
                    (activeId === row.id || isSelected) && "is-active",
                    hoveredId === row.id && "is-hovered",
                    kit.queuedIds.has(row.id) && "is-queued",
                    kit.carriedIds.has(row.id) && "is-carried",
                  )}
                  data-index={index}
                  data-name={row.name}
                  aria-pressed={isSelected}
                  aria-keyshortcuts={
                    actionable && !kit.readOnly ? "Delete" : undefined
                  }
                  onMouseEnter={() => onHoverId(row.id)}
                  onMouseLeave={() => onHoverId(null)}
                  onPointerDown={(event) => {
                    if (!actionable || kit.readOnly) return;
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
                    if (actionable) onContextRow(item);
                  }}
                  onDragStart={(event) => event.preventDefault()}
                  {...itemProps}
                  onFocus={() => {
                    itemProps.onFocus?.();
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
                  <span className="miller-item-size">
                    {formatBytes(bytes, locale)}
                  </span>
                  {item.expandable ? (
                    <CaretRightIcon
                      size={12}
                      className="miller-item-chevron rtl-flip"
                    />
                  ) : null}
                </button>
                <RowFeedback
                  feedback={kit.feedback.get(row.id) ?? null}
                  onDismiss={() => kit.clearRowFeedback(row.id)}
                />
              </li>
            );
          })
        )}
      </ul>
    </section>
  );
}
