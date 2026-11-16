import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type CSSProperties,
  type PointerEvent as ReactPointerEvent,
} from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  ArrowUpDown,
  ArrowUpRight,
  ChevronRight,
  CircleAlert,
  File,
  Folder,
  Link2,
  Search,
  Trash2,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { api } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { cn, formatBytes, formatPercent, percentOf } from "@/lib/format";
import type { ChartMetric, LayoutNode, NodeRow, SortKey } from "@/lib/types";
import { useListNavigation } from "@/hooks/useListNavigation";
import { copyPath } from "@/lib/clipboard";
import { confirmDestructive } from "@/lib/confirm";
import { useRevealLabel } from "@/lib/useNativeLabels";
import { useReducedMotion } from "@/lib/useReducedMotion";
import { useAppStore } from "@/lib/store";
import { useStartScan } from "./useStartScan";
import ContextMenu, { type ContextMenuEntry } from "@/components/ContextMenu";
import Select from "@/components/Select";
import Tooltip from "@/components/Tooltip";
import TextButton from "@/components/TextButton";

import LoadingState from "@/components/LoadingState";
interface Props {
  scanId: string;
  focus: LayoutNode;
  /** The chart's size metric: the list reads and orders by the same bytes. */
  metric: ChartMetric;
  locale: string;
  onFocus: (id: number) => void;
  onReveal: (path: string) => void;
  /** Remote scans cannot open, reveal, or delete a remote path. */
  readOnly?: boolean;
  /** Space in use that no child accounts for; only a volume root has it. */
  hiddenSpace?: { bytes: number; onOpen: () => void } | null;
  revealGroup?: {
    from: number;
    token: number;
  } | null;
}

type SortOption = "size" | "name" | "mtime";

const rowBytes = (row: NodeRow, metric: ChartMetric) =>
  metric === "logical" ? row.size : row.allocated;

const SWIPE_LIMIT = 72;
const SWIPE_COMMIT = 48;
const SWIPE_INTENT = 8;

type ItemProps = { tabIndex?: number; onFocus?: () => void };

interface ChildRowProps {
  row: NodeRow;
  /** The row's size in the chart's metric. */
  bytes: number;
  itemProps: ItemProps;
  fraction: number;
  locale: string;
  menuItems: ContextMenuEntry[];
  onOpen: () => void;
  onTrash?: () => void;
}

export default function Inspector({
  scanId,
  focus,
  metric,
  locale,
  onFocus,
  onReveal,
  readOnly = false,
  hiddenSpace,
  revealGroup,
}: Props) {
  const { t } = useTranslation();
  const reducedMotion = useReducedMotion();
  const [sort, setSort] = useState<SortOption>("size");
  const sortParam: SortKey =
    sort === "size" ? (metric === "logical" ? "size" : "allocated") : sort;
  const [limit, setLimit] = useState(120);
  const queryClient = useQueryClient();
  const toast = useAppStore((state) => state.toast);
  const { scan } = useStartScan();
  const children = useQuery({
    queryKey: ["children", scanId, focus.id, sortParam, limit],
    queryFn: () => api.scanChildren(scanId, focus.id, sortParam, 0, limit),
    staleTime: 3_000,
  });
  const total = (metric === "logical" ? focus.size : focus.allocated) || 1;
  const revealLabel = useRevealLabel();
  const revealedToken = useRef(0);
  const { containerRef, onKeyDown, getItemProps } =
    useListNavigation<HTMLDivElement>({
      itemSelector: ".child-main",
      roving: true,
    });

  const trash = useMutation({
    mutationFn: async (row: NodeRow) => {
      const plan = await api.cleanupPreview(scanId, [
        {
          node_id: row.id,
          category: "large_files",
          safety: "review",
        },
      ]);
      if (plan.items.length === 0) throw new Error(t("inspector.broken"));
      return api.cleanupExecute(plan.token, "trash", true);
    },
    onSuccess: (result, row) => {
      if (result.failed > 0) {
        toast({
          title: t("errors.generic"),
          message: result.errors[0]?.message ?? row.path,
          tone: "danger",
        });
      } else {
        toast({
          title: t("inspector.trashed"),
          message: row.name,
          tone: "success",
        });
      }
      void queryClient.invalidateQueries({ queryKey: ["children", scanId] });
      void queryClient.invalidateQueries({ queryKey: ["layout", scanId] });
      void queryClient.invalidateQueries({ queryKey: ["scan", scanId] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupScan", scanId] });
      void queryClient.invalidateQueries({ queryKey: ["coverage", scanId] });
      void queryClient.invalidateQueries({ queryKey: ["history"] });
    },
    onError: (error) => {
      toast({
        title: t("errors.generic"),
        message: errorMessage(error),
        tone: "danger",
      });
    },
  });

  const requestTrash = useCallback(
    async (row: NodeRow) => {
      if (trash.isPending) return;
      const returnFocus =
        document.activeElement instanceof HTMLElement
          ? document.activeElement
          : null;
      const confirmed = await confirmDestructive({
        title: t("inspector.trashTitle"),
        message: t(
          row.is_dir ? "inspector.trashFolderBody" : "inspector.trashBody",
          {
            name: row.name,
            size: formatBytes(rowBytes(row, metric), locale),
          },
        ),
        okLabel: t("inspector.trash"),
        cancelLabel: t("common.cancel"),
        returnFocus,
      });
      if (confirmed) trash.mutate(row);
    },
    [locale, metric, t, trash],
  );

  useEffect(() => {
    if (!revealGroup || revealGroup.token === revealedToken.current) return;
    // The chart's group is the tail in its metric's order; putting the list in
    // that order first is what makes row `from` the first grouped entry.
    if (sort !== "size") {
      setSort("size");
      return;
    }
    const rows =
      containerRef.current?.querySelectorAll<HTMLElement>(".child-row");
    const target = rows?.[revealGroup.from];
    // The list may still be fetching when the group is opened; leave the token
    // unspent so filling the rows retries the reveal.
    if (!target) return;
    revealedToken.current = revealGroup.token;
    target.scrollIntoView({
      block: "center",
      behavior: reducedMotion ? "auto" : "smooth",
    });
  }, [
    children.data?.rows.length,
    containerRef,
    reducedMotion,
    revealGroup,
    sort,
  ]);

  return (
    <aside className="inspector" aria-label={t("inspector.children")}>
      <div className="inspector-toolbar">
        <h3>{t("inspector.children")}</h3>
        <div className="inspector-sort">
          <ArrowUpDown
            size={13}
            className="inspector-sort-icon"
            aria-hidden="true"
          />
          <Select
            id="child-sort"
            className="compact"
            value={sort}
            onValueChange={(value) => setSort(value as SortOption)}
            aria-label={t("inspector.sort")}
            options={[
              { value: "size", label: t("inspector.size") },
              { value: "name", label: t("inspector.sortName") },
              { value: "mtime", label: t("inspector.sortMtime") },
            ]}
          />
        </div>
      </div>

      <div
        className="child-list"
        role="list"
        ref={containerRef}
        onKeyDown={onKeyDown}
      >
        {children.isLoading ? (
          <LoadingState size={16} label={t("inspector.loading")} />
        ) : null}
        {children.isError ? (
          <p className="form-error">{errorMessage(children.error)}</p>
        ) : null}
        {(children.data?.rows ?? []).map((row, index) => {
          const fraction = percentOf(rowBytes(row, metric), total);
          const openRow = () => {
            if (row.is_dir) onFocus(row.id);
            else if (!readOnly) onReveal(row.path);
          };
          const menuItems: ContextMenuEntry[] = [];
          if (!readOnly) {
            menuItems.push(
              {
                label: t("common.open"),
                onSelect: openRow,
              },
              {
                label: revealLabel,
                onSelect: () => onReveal(row.path),
              },
            );
          }
          menuItems.push({
            label: t("shortcuts.copyPath"),
            onSelect: () => void copyPath(row.path),
          });
          if (row.is_dir) {
            menuItems.push({
              label: t("search.inFolder"),
              icon: <Search size={14} />,
              onSelect: () => {
                const store = useAppStore.getState();
                store.openSearchInFolder(row.path);
              },
            });
            if (!readOnly) {
              menuItems.push({
                label: t("home.scanFolder"),
                onSelect: () => scan([row.path]),
              });
            }
          }
          if (!readOnly) {
            menuItems.push(
              { separator: true },
              {
                label: t("inspector.trash"),
                icon: <Trash2 size={14} />,
                danger: true,
                onSelect: () => void requestTrash(row),
              },
            );
          }
          return (
            <ChildRow
              key={row.id}
              row={row}
              bytes={rowBytes(row, metric)}
              itemProps={getItemProps(index)}
              fraction={fraction}
              locale={locale}
              menuItems={menuItems}
              onOpen={openRow}
              onTrash={readOnly ? undefined : () => void requestTrash(row)}
            />
          );
        })}
        {children.data &&
        children.data.rows.length === 0 &&
        !children.isLoading ? (
          <div className="empty-inline">{t("inspector.noChildren")}</div>
        ) : null}
        {children.data?.has_more ? (
          <TextButton
            type="button"
            className="show-more"
            onClick={() => setLimit((value) => value + 200)}
          >
            {t("inspector.showMore")}
          </TextButton>
        ) : null}
        {hiddenSpace ? (
          <div className="child-row is-hidden-space" role="listitem">
            <Tooltip hint={t("coverage.hiddenHint")}>
              <button
                type="button"
                className="child-main"
                onClick={hiddenSpace.onOpen}
              >
                <span className="child-icon">
                  <CircleAlert size={15} />
                </span>
                <span className="child-copy">
                  <span className="child-name">
                    {t("coverage.hiddenTitle")}
                  </span>
                </span>
                <span className="child-figures">
                  <strong>{formatBytes(hiddenSpace.bytes, locale)}</strong>
                </span>
                <ChevronRight size={14} className="rtl-flip child-chevron" />
              </button>
            </Tooltip>
          </div>
        ) : null}
      </div>
    </aside>
  );
}

function ChildRow({
  row,
  bytes,
  itemProps,
  fraction,
  locale,
  menuItems,
  onOpen,
  onTrash,
}: ChildRowProps) {
  const { t } = useTranslation();
  const Icon = row.is_dir ? Folder : row.kind === "symlink" ? Link2 : File;
  const [offset, setOffset] = useState(0);
  const [swiping, setSwiping] = useState(false);
  const offsetRef = useRef(0);
  const suppressClickUntil = useRef(0);
  const gesture = useRef({
    active: false,
    locked: false,
    pointerId: -1,
    startX: 0,
    startY: 0,
  });

  const direction = document.documentElement.dir === "rtl" ? "rtl" : "ltr";
  const signedOffset = offset * (direction === "rtl" ? 1 : -1);

  const reset = () => {
    offsetRef.current = 0;
    setOffset(0);
    setSwiping(false);
  };

  const onPointerDown = (event: ReactPointerEvent<HTMLButtonElement>) => {
    if (!onTrash || event.button !== 0) return;
    gesture.current = {
      active: true,
      locked: false,
      pointerId: event.pointerId,
      startX: event.clientX,
      startY: event.clientY,
    };
  };

  const onPointerMove = (event: ReactPointerEvent<HTMLButtonElement>) => {
    if (!onTrash) return;
    const current = gesture.current;
    if (!current.active || current.pointerId !== event.pointerId) return;
    const dx = event.clientX - current.startX;
    const dy = event.clientY - current.startY;
    if (!current.locked) {
      if (Math.abs(dx) < SWIPE_INTENT && Math.abs(dy) < SWIPE_INTENT) return;
      if (Math.abs(dy) >= Math.abs(dx)) {
        current.active = false;
        return;
      }
      current.locked = true;
      setSwiping(true);
      event.currentTarget.setPointerCapture?.(event.pointerId);
    }
    const trailing = direction === "rtl" ? dx : -dx;
    const next = Math.max(0, Math.min(SWIPE_LIMIT, trailing));
    offsetRef.current = next;
    setOffset(next);
    if (next > 0) event.preventDefault();
  };

  const finishGesture = (
    event: ReactPointerEvent<HTMLButtonElement>,
    cancelled: boolean,
  ) => {
    const current = gesture.current;
    if (!current.active) return;
    current.active = false;
    if (!current.locked) return;
    const target = event.currentTarget;
    if (target.hasPointerCapture?.(event.pointerId)) {
      target.releasePointerCapture(event.pointerId);
    }
    suppressClickUntil.current = performance.now() + 350;
    const commit = !cancelled && offsetRef.current >= SWIPE_COMMIT;
    reset();
    if (commit) onTrash?.();
  };

  const onClick = () => {
    if (performance.now() < suppressClickUntil.current) return;
    onOpen();
  };

  return (
    <div
      className={cn("child-row", swiping && "is-swiping")}
      role="listitem"
      data-armed={offset >= SWIPE_COMMIT}
      style={{ "--swipe": `${signedOffset}px` } as CSSProperties}
    >
      {onTrash ? (
        <span className="child-trash" aria-hidden="true">
          <Trash2 size={16} />
        </span>
      ) : null}
      <ContextMenu items={menuItems}>
        <button
          type="button"
          className={cn("child-main", row.is_dir && "is-folder")}
          onClick={onClick}
          onPointerDown={onPointerDown}
          onPointerMove={onPointerMove}
          onPointerUp={(event) => finishGesture(event, false)}
          onPointerCancel={(event) => finishGesture(event, true)}
          onLostPointerCapture={() => {
            if (!gesture.current.active) return;
            gesture.current.active = false;
            reset();
          }}
          onDragStart={(event) => event.preventDefault()}
          onKeyDown={(event) => {
            if (event.key !== "Delete" || !onTrash) return;
            event.preventDefault();
            event.stopPropagation();
            onTrash();
          }}
          aria-keyshortcuts="Delete"
          {...itemProps}
        >
          <span className="child-icon">
            <Icon size={15} />
          </span>
          <span className="child-copy">
            <span className="child-name" dir="auto">
              {row.name}
            </span>
          </span>
          <span className="child-figures">
            <strong>{formatBytes(bytes, locale)}</strong>
            <small>{formatPercent(fraction, locale)}</small>
          </span>
          {row.is_dir ? (
            <ChevronRight size={14} className="rtl-flip child-chevron" />
          ) : (
            <ArrowUpRight size={13} className="child-chevron" />
          )}
          <Tooltip
            hint={t("inspector.shareOfFolder", {
              percent: formatPercent(fraction, locale),
            })}
          >
            <span
              className="child-bar"
              style={{ inlineSize: `${Math.max(1.5, fraction * 100)}%` }}
            />
          </Tooltip>
        </button>
      </ContextMenu>
    </div>
  );
}
