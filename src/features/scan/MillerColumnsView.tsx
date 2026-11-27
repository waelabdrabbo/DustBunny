import { useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { CaretRightIcon, FileIcon, FolderIcon } from "@phosphor-icons/react";
import { api } from "@/lib/api";
import { cn, formatBytes, percentOf } from "@/lib/format";
import type { ChartMetric, LayoutNode, NodeRow } from "@/lib/types";

interface ColumnItem {
  id: number;
  name: string;
  isDir: boolean;
  bytes: number;
  children?: LayoutNode[];
}

export interface MillerColumnsViewProps {
  scanId: string;
  root: LayoutNode;
  metric: ChartMetric;
  locale: string;
  filterActive: boolean;
  selectedIds: Set<number>;
  onHoverId: (id: number | null) => void;
  onSelect: (id: number | null) => void;
  onFocus: (id: number) => void;
}

function toColumnItems(nodes: LayoutNode[], metric: ChartMetric): ColumnItem[] {
  return nodes
    .filter((n) => !n.is_other && n.id >= 0)
    .map((n) => ({
      id: n.id,
      name: n.name,
      isDir: n.is_dir,
      bytes: metric === "logical" ? n.size : n.allocated,
      children: n.children,
    }))
    .sort((a, b) => b.bytes - a.bytes);
}

function rowsToColumnItems(rows: NodeRow[], metric: ChartMetric): ColumnItem[] {
  return rows.map((r) => ({
    id: r.id,
    name: r.name,
    isDir: r.is_dir,
    bytes: metric === "logical" ? r.size : r.allocated,
  }));
}

export default function MillerColumnsView({
  scanId,
  root,
  metric,
  locale,
  filterActive,
  selectedIds,
  onHoverId,
  onSelect,
  onFocus,
}: MillerColumnsViewProps) {
  const { t } = useTranslation();
  const scrollerRef = useRef<HTMLDivElement>(null);
  const [trail, setTrail] = useState<ColumnItem[]>([]);
  const [remoteColumns, setRemoteColumns] = useState<
    Record<number, ColumnItem[]>
  >({});

  useEffect(() => {
    setTrail([]);
    setRemoteColumns({});
  }, [root.id, scanId, filterActive]);

  useEffect(() => {
    const el = scrollerRef.current;
    if (el) {
      el.scrollTo({ left: el.scrollWidth, behavior: "smooth" });
    }
  }, [trail.length]);

  const columns = useMemo(() => {
    const cols: {
      key: string;
      title: string;
      parentBytes: number;
      items: ColumnItem[];
    }[] = [
      {
        key: `root-${root.id}`,
        title: root.name,
        parentBytes: Math.max(
          1,
          metric === "logical" ? root.size : root.allocated,
        ),
        items: toColumnItems(root.children, metric),
      },
    ];
    for (const node of trail) {
      if (!node.isDir) break;
      const items =
        node.children && node.children.length > 0
          ? toColumnItems(node.children, metric)
          : (remoteColumns[node.id] ?? []);
      cols.push({
        key: `col-${node.id}`,
        title: node.name,
        parentBytes: Math.max(1, node.bytes),
        items,
      });
    }
    return cols;
  }, [root, trail, remoteColumns, metric]);

  const handleItemClick = (colIndex: number, item: ColumnItem) => {
    onSelect(item.id);
    const nextTrail = [...trail.slice(0, colIndex), item];
    setTrail(nextTrail);

    if (
      item.isDir &&
      !filterActive &&
      (!item.children || item.children.length === 0) &&
      !remoteColumns[item.id]
    ) {
      const sortKey = metric === "logical" ? "size" : "allocated";
      void api
        .scanChildren(scanId, item.id, sortKey, 0, 120)
        .then((page) => {
          setRemoteColumns((prev) => ({
            ...prev,
            [item.id]: rowsToColumnItems(page.rows, metric),
          }));
        })
        .catch(() => {});
    }
  };

  return (
    <div
      className="miller-columns-view"
      ref={scrollerRef}
      role="region"
      aria-label={t("chart.columnsView")}
    >
      {columns.map((column, colIndex) => {
        const activeId = trail[colIndex]?.id ?? null;
        return (
          <section
            className="miller-column"
            key={column.key}
            aria-label={column.title}
          >
            <header className="miller-column-head">
              <span className="miller-column-title" dir="auto">
                {column.title}
              </span>
              <span className="miller-column-count">{column.items.length}</span>
            </header>
            <ul className="miller-column-list">
              {column.items.length === 0 ? (
                <li className="miller-column-empty">{t("chart.empty")}</li>
              ) : (
                column.items.map((item) => {
                  const share = percentOf(item.bytes, column.parentBytes);
                  const isActive =
                    activeId === item.id || selectedIds.has(item.id);
                  return (
                    <li key={item.id}>
                      <button
                        type="button"
                        className={cn("miller-item", isActive && "is-active")}
                        onMouseEnter={() => onHoverId(item.id)}
                        onMouseLeave={() => onHoverId(null)}
                        onClick={() => handleItemClick(colIndex, item)}
                        onDoubleClick={() => {
                          if (item.isDir) onFocus(item.id);
                        }}
                      >
                        <span
                          className="miller-item-bar"
                          style={{ inlineSize: `${Math.max(2, share * 100)}%` }}
                          aria-hidden="true"
                        />
                        {item.isDir ? (
                          <FolderIcon size={14} className="miller-item-icon" />
                        ) : (
                          <FileIcon size={14} className="miller-item-icon" />
                        )}
                        <span className="miller-item-name" dir="auto">
                          {item.name}
                        </span>
                        <span className="miller-item-size">
                          {formatBytes(item.bytes, locale)}
                        </span>
                        {item.isDir ? (
                          <CaretRightIcon
                            size={12}
                            className="miller-item-chevron rtl-flip"
                          />
                        ) : null}
                      </button>
                    </li>
                  );
                })
              )}
            </ul>
          </section>
        );
      })}
    </div>
  );
}
