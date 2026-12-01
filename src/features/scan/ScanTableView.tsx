import {
  useCallback,
  useEffect,
  useMemo,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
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
import { HIDDEN_NODE_ID } from "@/lib/hidden";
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
  hoveredId: number | null;
  onHoverId: (id: number | null) => void;
  onSelectionIdsChange: (ids: number[]) => void;
  onFocus: (id: number) => void;
  kit: ListKit;
  /** Flat filter matches, listed with their location instead of the tree. */
  matches?: NodeRow[] | null;
}

const ROW_SELECTOR = ".pro-table-row";

export default function ScanTableView({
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
    const map = new Map<number, ListItem & { kind: "row" }>();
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

  const { containerRef, onKeyDown, getItemProps, activeIndex } =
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
    estimateSize: () => 36,
    overscan: 12,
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
  const { setActed } = kit;
  useEffect(() => {
    setActed(() => actedRows);
  }, [actedRows, setActed]);

  const setOpen = useCallback(
    (item: ListItem & { kind: "row" }, open: boolean) => {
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

  const activate = (item: ListItem) => {
    if (item.kind === "hidden") onFocus(HIDDEN_NODE_ID);
    else if (item.actionable) kit.actions.activate(item.row);
    else onFocus(item.row.id);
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
            const { item, depth } = flat[vRow.index]!;
            const itemProps = getItemProps(vRow.index);
            const indent =
              depth > 0 ? { paddingInlineStart: `${depth * 18}px` } : undefined;
            const position = { transform: `translateY(${vRow.start}px)` };

            if (item.kind !== "row") {
              const label = t("coverage.hiddenTitle");
              return (
                <div
                  key={item.key}
                  role="row"
                  aria-level={depth + 1}
                  data-index={vRow.index}
                  data-name={label}
                  ref={virtualizer.measureElement}
                  className="pro-table-row is-summary is-hidden-space"
                  style={position}
                  onClick={() => activate(item)}
                  {...itemProps}
                >
                  <div className="pro-table-cell is-name" style={indent}>
                    {hasExpandable ? (
                      <span
                        className="pro-table-twist-spacer"
                        aria-hidden="true"
                      />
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
            }

            const { row, expandable, actionable } = item;
            const bytes = rowBytes(row, metric);
            const share = percentOf(bytes, rootTotal);
            const isExpanded = expandable && expanded.has(row.id);
            const isSelected = selected.has(row.id);
            const Icon = row.is_dir
              ? FolderIcon
              : row.kind === "symlink"
                ? LinkIcon
                : FileIcon;

            return (
              <div
                key={item.key}
                role="row"
                aria-level={depth + 1}
                aria-expanded={expandable ? isExpanded : undefined}
                aria-selected={isSelected}
                aria-keyshortcuts={
                  actionable && !kit.readOnly ? "Delete" : undefined
                }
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
                  if (!actionable || kit.readOnly) return;
                  kit.grab(
                    event,
                    actedRows.some((acted) => acted.id === row.id)
                      ? actedRows
                      : [row],
                  );
                }}
                onClick={(event) => {
                  if (actionable) select(row.id, selectModeFor(event));
                }}
                onDoubleClick={() => activate(item)}
                onContextMenu={() => {
                  if (!actionable) return;
                  if (!isSelected) select(row.id, "replace");
                  kit.menuFor(row, isSelected ? actedRows : [row]);
                }}
                onDragStart={(event) => event.preventDefault()}
                {...itemProps}
              >
                <div className="pro-table-cell is-name" style={indent}>
                  {expandable ? (
                    <button
                      type="button"
                      className="pro-table-twist"
                      tabIndex={-1}
                      aria-label={
                        isExpanded ? t("common.collapse") : t("common.expand")
                      }
                      onClick={(event) => {
                        event.stopPropagation();
                        setOpen(item, !isExpanded);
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
                    <span
                      className="pro-table-twist-spacer"
                      aria-hidden="true"
                    />
                  ) : null}
                  <Icon size={14} className="pro-table-icon" />
                  <span className="pro-table-name" dir="auto">
                    {row.name}
                  </span>
                </div>
                {matches ? (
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
    </div>
  );
}

function parentPath(path: string): string {
  const cut = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  return cut > 0 ? path.slice(0, cut) : path;
}
