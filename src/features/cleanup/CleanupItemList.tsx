import { memo, useEffect, useRef } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { FileWarning, Folder } from "lucide-react";
import { useTranslation } from "react-i18next";
import { cn, formatBytes, formatDate } from "@/lib/format";
import { useListNavigation } from "@/hooks/useListNavigation";
import type { ContextMenuEntry } from "@/components/ContextMenu";
import ContextMenu from "@/components/ContextMenu";
import type { CleanupItem, SafetyLevel } from "@/lib/types";

interface Props {
  items: CleanupItem[];
  selected: Set<number>;
  locale: string;
  truncated: boolean;
  onToggle: (nodeId: number) => void;
  menuItems: (item: CleanupItem, checked: boolean) => ContextMenuEntry[];
}

interface RowProps {
  item: CleanupItem;
  index: number;
  checked: boolean;
  locale: string;
  onToggle: (nodeId: number) => void;
  menuItems: (item: CleanupItem, checked: boolean) => ContextMenuEntry[];
}

const ROW_HEIGHT = 45;

export default function CleanupItemList({
  items,
  selected,
  locale,
  truncated,
  onToggle,
  menuItems,
}: Props) {
  const { t } = useTranslation();
  const scrollToIndex = useRef<(index: number) => void>(() => {});

  const { containerRef, onKeyDown } = useListNavigation<HTMLDivElement>({
    itemSelector: ".cleanup-item-main",
    count: items.length,
    onActivate: (index) => scrollToIndex.current(index),
  });

  // TanStack Virtual owns its subscriptions; the compiler cannot memoize its
  // return value, and this component does not rely on that.
  // eslint-disable-next-line react-hooks/incompatible-library
  const virtualizer = useVirtualizer({
    count: items.length,
    getScrollElement: () => containerRef.current,
    estimateSize: () => ROW_HEIGHT,
    overscan: 10,
    getItemKey: (index) => items[index]?.node_id ?? index,
  });

  useEffect(() => {
    scrollToIndex.current = (index) =>
      virtualizer.scrollToIndex(index, { align: "auto" });
  }, [virtualizer]);

  const rows = virtualizer.getVirtualItems();

  return (
    <div className="cleanup-items" role="list" ref={containerRef} onKeyDown={onKeyDown}>
      <div
        className="cleanup-items-inner"
        style={{ height: `${virtualizer.getTotalSize()}px` }}
      >
        {rows.map((row) => {
          const item = items[row.index];
          if (!item) return null;
          return (
            <div
              key={row.key}
              className="cleanup-item-slot"
              role="listitem"
              aria-posinset={row.index + 1}
              aria-setsize={items.length}
              style={{ transform: `translateY(${row.start}px)` }}
            >
              <CleanupRow
                item={item}
                index={row.index}
                checked={selected.has(item.node_id)}
                locale={locale}
                onToggle={onToggle}
                menuItems={menuItems}
              />
            </div>
          );
        })}
      </div>
      {items.length === 0 ? <div className="empty-inline">{t("cleanup.noItems")}</div> : null}
      {truncated ? <div className="empty-inline">{t("chart.truncated")}</div> : null}
    </div>
  );
}

const CleanupRow = memo(function CleanupRow({
  item,
  index,
  checked,
  locale,
  onToggle,
  menuItems,
}: RowProps) {
  const { t } = useTranslation();
  const Icon = item.is_dir ? Folder : FileWarning;
  const date = item.mtime > 0 ? new Date(item.mtime * 1000).toISOString() : null;
  return (
    <ContextMenu items={menuItems(item, checked)}>
      <div className={cn("cleanup-item", checked && "is-selected")}>
        <label className="cleanup-check">
          <input
            type="checkbox"
            checked={checked}
            onChange={() => onToggle(item.node_id)}
            aria-label={`${t("cleanup.select")} ${item.name}`}
          />
        </label>
        <button
          type="button"
          className="cleanup-item-main"
          data-index={index}
          onClick={() => onToggle(item.node_id)}
        >
          <span className={cn("cleanup-item-icon", item.is_dir && "folder")}>
            <Icon size={15} />
          </span>
          <span className="cleanup-item-copy">
            <span className="cleanup-item-name" dir="auto">
              {item.name}
            </span>
            <span className="cleanup-item-path" dir="ltr" title={item.path}>
              {item.path}
            </span>
          </span>
          <span className={cn("safety-pill", item.safety)}>{t(`cleanup.${safetyKey(item.safety)}`)}</span>
          <span className="cleanup-item-figures">
            <strong>{formatBytes(item.allocated, locale)}</strong>
            <small>
              {date ? formatDate(date, locale, { year: "numeric", month: "short", day: "numeric" }) : "—"}
            </small>
          </span>
        </button>
      </div>
    </ContextMenu>
  );
});

function safetyKey(safety: SafetyLevel): string {
  return safety === "safe" ? "safe" : safety === "risky" ? "risky" : "reviewTier";
}
