import { useMemo, useRef, useState } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { useTranslation } from "react-i18next";
import {
  CaretDownIcon,
  CaretRightIcon,
  FileIcon,
  FolderIcon,
} from "@phosphor-icons/react";
import {
  cn,
  formatBytes,
  formatCount,
  formatPercent,
  formatRelative,
  percentOf,
} from "@/lib/format";
import type { ChartMetric, LayoutNode } from "@/lib/types";

type TableSortField = "size" | "name" | "items" | "mtime";

interface FlatRow {
  node: LayoutNode;
  depth: number;
  parentValue: number;
  hasChildren: boolean;
}

export interface ScanTableViewProps {
  root: LayoutNode;
  metric: ChartMetric;
  locale: string;
  selectedIds: Set<number>;
  hoveredId: number | null;
  onHoverId: (id: number | null) => void;
  onSelect: (id: number | null) => void;
  onFocus: (id: number) => void;
}

function nodeBytes(node: LayoutNode, metric: ChartMetric): number {
  return metric === "logical" ? node.size : node.allocated;
}

function sortNodes(
  nodes: LayoutNode[],
  field: TableSortField,
  desc: boolean,
  metric: ChartMetric,
): LayoutNode[] {
  const sorted = [...nodes];
  const dir = desc ? -1 : 1;
  sorted.sort((a, b) => {
    switch (field) {
      case "name":
        return dir * a.name.localeCompare(b.name);
      case "items":
        return dir * (a.file_count - b.file_count);
      case "mtime":
        return dir * (a.mtime - b.mtime);
      case "size":
      default:
        return dir * (nodeBytes(a, metric) - nodeBytes(b, metric));
    }
  });
  return sorted;
}

export default function ScanTableView({
  root,
  metric,
  locale,
  selectedIds,
  hoveredId,
  onHoverId,
  onSelect,
  onFocus,
}: ScanTableViewProps) {
  const { t } = useTranslation();
  const scrollRef = useRef<HTMLDivElement>(null);
  const [expanded, setExpanded] = useState<Set<number>>(() => new Set());
  const [sortField, setSortField] = useState<TableSortField>("size");
  const [sortDesc, setSortDesc] = useState(true);

  const rootTotal = Math.max(1, nodeBytes(root, metric));

  const rows = useMemo<FlatRow[]>(() => {
    const out: FlatRow[] = [];
    const walk = (parent: LayoutNode, depth: number) => {
      const parentVal = Math.max(1, nodeBytes(parent, metric));
      const children = sortNodes(
        parent.children.filter((c) => !c.is_other && c.id >= 0),
        sortField,
        sortDesc,
        metric,
      );
      for (const child of children) {
        const hasChildren = child.is_dir && child.children.length > 0;
        out.push({ node: child, depth, parentValue: parentVal, hasChildren });
        if (hasChildren && expanded.has(child.id)) {
          walk(child, depth + 1);
        }
      }
    };
    walk(root, 0);
    return out;
  }, [root, metric, sortField, sortDesc, expanded]);

  // eslint-disable-next-line react-hooks/incompatible-library
  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => 36,
    overscan: 12,
  });

  const toggleSort = (field: TableSortField) => {
    if (sortField === field) {
      setSortDesc((prev) => !prev);
    } else {
      setSortField(field);
      setSortDesc(field !== "name");
    }
  };

  const toggleExpand = (id: number) => {
    setExpanded((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const sortIndicator = (field: TableSortField) =>
    sortField === field ? (sortDesc ? " ↓" : " ↑") : "";

  return (
    <div
      className="pro-table-view"
      role="treegrid"
      aria-label={t("chart.tableView")}
    >
      <div className="pro-table-head" role="row">
        <button
          type="button"
          className="pro-table-col is-name"
          onClick={() => toggleSort("name")}
        >
          {t("inspector.name")}
          {sortIndicator("name")}
        </button>
        <button
          type="button"
          className="pro-table-col is-size"
          onClick={() => toggleSort("size")}
        >
          {metric === "logical" ? t("chart.logical") : t("chart.allocated")}
          {sortIndicator("size")}
        </button>
        <span className="pro-table-col is-share">{t("inspector.share")}</span>
        <button
          type="button"
          className="pro-table-col is-items"
          onClick={() => toggleSort("items")}
        >
          {t("history.files")}
          {sortIndicator("items")}
        </button>
        <button
          type="button"
          className="pro-table-col is-mtime"
          onClick={() => toggleSort("mtime")}
        >
          {t("inspector.modified")}
          {sortIndicator("mtime")}
        </button>
      </div>
      <div className="pro-table-scroll" ref={scrollRef}>
        <div
          className="pro-table-body"
          style={{ blockSize: `${virtualizer.getTotalSize()}px` }}
        >
          {virtualizer.getVirtualItems().map((vRow) => {
            const item = rows[vRow.index]!;
            const { node, depth, hasChildren } = item;
            const bytes = nodeBytes(node, metric);
            const share = percentOf(bytes, rootTotal);
            const isExpanded = expanded.has(node.id);
            const isSelected = selectedIds.has(node.id);
            const isHovered = hoveredId === node.id;

            return (
              <div
                key={node.id}
                role="row"
                aria-level={depth + 1}
                aria-expanded={hasChildren ? isExpanded : undefined}
                aria-selected={isSelected}
                className={cn(
                  "pro-table-row",
                  isSelected && "is-selected",
                  isHovered && "is-hovered",
                )}
                style={{
                  transform: `translateY(${vRow.start}px)`,
                }}
                onMouseEnter={() => onHoverId(node.id)}
                onMouseLeave={() => onHoverId(null)}
                onClick={() => onSelect(node.id)}
                onDoubleClick={() => {
                  if (node.is_dir) onFocus(node.id);
                }}
              >
                <div
                  className="pro-table-cell is-name"
                  style={{ paddingInlineStart: `${12 + depth * 18}px` }}
                >
                  {hasChildren ? (
                    <button
                      type="button"
                      className="pro-table-twist"
                      aria-label={
                        isExpanded ? t("common.collapse") : t("common.expand")
                      }
                      onClick={(e) => {
                        e.stopPropagation();
                        toggleExpand(node.id);
                      }}
                    >
                      {isExpanded ? (
                        <CaretDownIcon size={12} />
                      ) : (
                        <CaretRightIcon size={12} className="rtl-flip" />
                      )}
                    </button>
                  ) : (
                    <span
                      className="pro-table-twist-spacer"
                      aria-hidden="true"
                    />
                  )}
                  {node.is_dir ? (
                    <FolderIcon size={14} className="pro-table-icon" />
                  ) : (
                    <FileIcon size={14} className="pro-table-icon" />
                  )}
                  <span className="pro-table-name" dir="auto">
                    {node.name}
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
                <div className="pro-table-cell is-items">
                  {node.is_dir ? formatCount(node.file_count, locale) : "—"}
                </div>
                <div className="pro-table-cell is-mtime">
                  {node.mtime > 0
                    ? formatRelative(
                        new Date(node.mtime * 1000).toISOString(),
                        locale,
                      )
                    : "—"}
                </div>
              </div>
            );
          })}
        </div>
      </div>
    </div>
  );
}
