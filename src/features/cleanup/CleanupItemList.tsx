import { memo, useEffect, useLayoutEffect, useRef } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { CopyIcon, FileXIcon, FolderIcon } from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { cn, formatBytes, formatDate } from "@/lib/format";
import { useListNavigation } from "@/hooks/useListNavigation";
import BrandIllustration from "@/components/BrandIllustration";
import Checkbox from "@/components/Checkbox";
import type { ContextMenuEntry } from "@/components/ContextMenu";
import ContextMenu from "@/components/ContextMenu";
import Tooltip from "@/components/Tooltip";
import EmptyState from "@/components/EmptyState";
import type { CleanupItem } from "@/lib/types";
import { DisclosureChevron } from "@/components/Disclosure";
import SizeFigure from "@/components/SizeFigure";
import RowMark from "@/components/RowMark";
import Tag from "@/components/Tag";

export type CleanupListRow =
  | { kind: "item"; item: CleanupItem; nested?: boolean }
  | {
      kind: "group";
      key: number;
      name: string;
      copies: number;
      allocated: number;
      selected: number;
      expanded: boolean;
    };

interface Props {
  rows: CleanupListRow[];
  selected: Set<number>;
  locale: string;
  truncated: boolean;
  resetKey?: string | null;
  emptyLabel?: string;
  emptyAction?: { label: string; onClick: () => void };
  onToggle: (nodeId: number) => void;
  onToggleGroup: (key: number) => void;
  menuItems: (item: CleanupItem, checked: boolean) => ContextMenuEntry[];
}

interface RowProps {
  item: CleanupItem;
  index: number;
  checked: boolean;
  nested: boolean;
  locale: string;
  onToggle: (nodeId: number) => void;
  menuItems: (item: CleanupItem, checked: boolean) => ContextMenuEntry[];
}

const ROW_HEIGHT = 52;

export default function CleanupItemList({
  rows,
  selected,
  locale,
  truncated,
  resetKey,
  emptyLabel,
  emptyAction,
  onToggle,
  onToggleGroup,
  menuItems,
}: Props) {
  const { t } = useTranslation();
  const scrollToIndex = useRef<(index: number) => void>(() => {});

  const { containerRef, onKeyDown } = useListNavigation<HTMLDivElement>({
    itemSelector: ".cleanup-row-button",
    count: rows.length,
    onActivate: (index) => scrollToIndex.current(index),
  });

  // TanStack Virtual owns its subscriptions; the compiler cannot memoize its
  // return value, and this component does not rely on that.
  // eslint-disable-next-line react-hooks/incompatible-library
  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => containerRef.current,
    estimateSize: () => ROW_HEIGHT,
    gap: 2,
    paddingEnd: 8,
    overscan: 10,
    getItemKey: (index) => {
      const row = rows[index];
      if (!row) return index;
      return row.kind === "group" ? `group-${row.key}` : row.item.node_id;
    },
  });

  useEffect(() => {
    scrollToIndex.current = (index) =>
      virtualizer.scrollToIndex(index, { align: "auto" });
  }, [virtualizer]);

  const prevResetKey = useRef(resetKey);
  useLayoutEffect(() => {
    if (prevResetKey.current === resetKey) return;
    prevResetKey.current = resetKey;
    const container = containerRef.current;
    if (container) container.scrollTop = 0;
    virtualizer.scrollToOffset(0);
  }, [resetKey, containerRef, virtualizer]);

  const virtualRows = virtualizer.getVirtualItems();

  return (
    <div
      className="cleanup-items"
      role="list"
      ref={containerRef}
      onKeyDown={onKeyDown}
    >
      <div
        className="cleanup-items-inner"
        style={{ height: `${virtualizer.getTotalSize()}px` }}
      >
        {virtualRows.map((row) => {
          const entry = rows[row.index];
          if (!entry) return null;
          return (
            <div
              key={row.key}
              className="cleanup-item-slot"
              role="listitem"
              aria-posinset={row.index + 1}
              aria-setsize={rows.length}
              style={{ transform: `translateY(${row.start}px)` }}
            >
              {entry.kind === "group" ? (
                <GroupRow
                  row={entry}
                  index={row.index}
                  locale={locale}
                  onToggleGroup={onToggleGroup}
                />
              ) : (
                <CleanupRow
                  item={entry.item}
                  index={row.index}
                  checked={selected.has(entry.item.node_id)}
                  nested={Boolean(entry.nested)}
                  locale={locale}
                  onToggle={onToggle}
                  menuItems={menuItems}
                />
              )}
            </div>
          );
        })}
      </div>
      {rows.length === 0 ? (
        <EmptyState
          className="cleanup-empty-state"
          illustration={<BrandIllustration kind="search-empty" />}
          title={emptyLabel ?? t("cleanup.noItems")}
          action={emptyAction}
        />
      ) : null}
      {truncated ? (
        <div className="empty-inline">{t("cleanup.truncated")}</div>
      ) : null}
    </div>
  );
}

const GroupRow = memo(function GroupRow({
  row,
  index,
  locale,
  onToggleGroup,
}: {
  row: Extract<CleanupListRow, { kind: "group" }>;
  index: number;
  locale: string;
  onToggleGroup: (key: number) => void;
}) {
  const { t } = useTranslation();
  return (
    <button
      type="button"
      className="cleanup-item-main cleanup-group-main cleanup-row-button"
      data-index={index}
      aria-expanded={row.expanded}
      onClick={() => onToggleGroup(row.key)}
    >
      <RowMark className="cleanup-item-icon">
        <CopyIcon size={15} />
      </RowMark>
      <span className="cleanup-item-copy">
        <span className="cleanup-item-title">
          <span className="cleanup-item-name" dir="auto">
            {row.name}
          </span>
          <Tag tone="quiet" className="cleanup-item-tag">
            {t("cleanup.groupCopies", { count: row.copies })}
          </Tag>
        </span>
        <span className="cleanup-group-note">
          {t("cleanup.selectedCount", { count: row.selected })}
        </span>
      </span>
      <SizeFigure
        className="cleanup-item-figures"
        value={formatBytes(row.allocated, locale)}
      />
      <DisclosureChevron open={row.expanded} />
    </button>
  );
});

const CleanupRow = memo(function CleanupRow({
  item,
  index,
  checked,
  nested,
  locale,
  onToggle,
  menuItems,
}: RowProps) {
  const { t } = useTranslation();
  const Icon = item.is_dir ? FolderIcon : FileXIcon;
  const date =
    item.mtime > 0 ? new Date(item.mtime * 1000).toISOString() : null;
  const duplicateHint = item.duplicate
    ? item.duplicate.kept
      ? t("cleanup.duplicateKeptSelf")
      : t("cleanup.duplicateKept", { name: item.duplicate.kept_name })
    : undefined;
  return (
    <ContextMenu items={menuItems(item, checked)}>
      <div
        className={cn(
          "cleanup-item",
          checked && "is-selected",
          nested && "is-nested",
        )}
      >
        <label className="cleanup-check">
          <Checkbox
            checked={checked}
            onChange={() => onToggle(item.node_id)}
            aria-label={`${t("cleanup.select")} ${item.name}${
              item.duplicate
                ? ` (${t(
                    item.duplicate.kept
                      ? "cleanup.duplicateKeptBadge"
                      : "cleanup.duplicateExtraBadge",
                  )})`
                : ""
            }`}
          />
        </label>
        <button
          type="button"
          className="cleanup-item-main cleanup-row-button"
          data-index={index}
          onClick={() => onToggle(item.node_id)}
        >
          <RowMark className={cn("cleanup-item-icon", item.is_dir && "folder")}>
            <Icon size={15} />
          </RowMark>
          <span className="cleanup-item-copy">
            <span className="cleanup-item-title">
              <span className="cleanup-item-name" dir="auto">
                {item.name}
              </span>
              {item.duplicate ? (
                <Tooltip hint={duplicateHint}>
                  <Tag
                    tone={item.duplicate.kept ? "live" : "quiet"}
                    className={cn(
                      "cleanup-item-tag",
                      item.duplicate.kept && "kept",
                    )}
                  >
                    {t(
                      item.duplicate.kept
                        ? "cleanup.duplicateKeptBadge"
                        : "cleanup.duplicateExtraBadge",
                    )}
                  </Tag>
                </Tooltip>
              ) : null}
            </span>
            <span className="cleanup-item-path" dir="ltr">
              {item.path}
            </span>
          </span>
          {item.safety === "risky" ? (
            <Tag tone="danger" className={cn("safety-pill", item.safety)}>
              {t(`cleanup.${item.safety}`)}
            </Tag>
          ) : null}
          <SizeFigure
            className="cleanup-item-figures"
            value={formatBytes(item.allocated, locale)}
            caption={
              date
                ? formatDate(date, locale, {
                    year: "numeric",
                    month: "short",
                    day: "numeric",
                  })
                : "—"
            }
          />
        </button>
      </div>
    </ContextMenu>
  );
});
