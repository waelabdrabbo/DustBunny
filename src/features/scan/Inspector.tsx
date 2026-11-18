import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
  type MouseEvent as ReactMouseEvent,
  type PointerEvent as ReactPointerEvent,
} from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  ArrowUpDown,
  ArrowUpRight,
  ChevronRight,
  CircleAlert,
  Eye,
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
import { copyPath, copyPaths } from "@/lib/clipboard";
import { registerCommand } from "@/lib/commands";
import { confirmDestructive } from "@/lib/confirm";
import { matchesModifier } from "@/lib/platform";
import { canQuickLook, previewPaths } from "@/lib/quickLook";
import {
  EMPTY_SELECTION,
  effectiveIds,
  pruneSelection,
  selectRow,
  type SelectMode,
  type SelectionState,
} from "@/lib/selection";
import { useRevealLabel } from "@/lib/useNativeLabels";
import { useReducedMotion } from "@/lib/useReducedMotion";
import { useScanActions } from "@/lib/scan-actions";
import { useAppStore } from "@/lib/store";
import { useStartScan } from "./useStartScan";
import Button from "@/components/Button";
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

/** How far the pointer travels before a press becomes a carried row. */
const CARRY_INTENT = 8;

type Carry = { rows: NodeRow[] };

type Queue = {
  /** The scan and folder the rows belong to. */
  scope: string;
  rows: NodeRow[];
};

const EMPTY_QUEUE: NodeRow[] = [];

type Press = {
  /** The rows that travel together: the selection, or the pressed row alone. */
  rows: NodeRow[];
  pointerId: number;
  x: number;
  y: number;
  active: boolean;
};

type ItemProps = { tabIndex?: number; onFocus?: () => void };

interface ChildRowProps {
  row: NodeRow;
  /** The row's size in the chart's metric. */
  bytes: number;
  itemProps: ItemProps;
  fraction: number;
  locale: string;
  menuItems: ContextMenuEntry[];
  selected: boolean;
  onSelect: (mode: SelectMode) => void;
  onActivate: () => void;
  /** Queuing into the trash tray; absent on a read-only scan. */
  stage?: {
    /** This row is already queued. */
    queued: boolean;
    /** This row is the one under the pointer. */
    carried: boolean;
    onGrab: (event: ReactPointerEvent<HTMLButtonElement>) => void;
  };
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
  const [sort, setSort] = useState<SortOption>(() => {
    const stored = localStorage.getItem("dustbunny.childSort");
    return stored === "name" || stored === "mtime" || stored === "size"
      ? stored
      : "size";
  });
  const sortParam: SortKey =
    sort === "size" ? (metric === "logical" ? "size" : "allocated") : sort;
  const [limit, setLimit] = useState(120);
  useEffect(() => {
    localStorage.setItem("dustbunny.childSort", sort);
  }, [sort]);
  const scope = `${scanId}:${focus.id}`;
  const [queue, setQueue] = useState<Queue>({ scope: "", rows: EMPTY_QUEUE });
  /** Queuing is per folder, so another folder never inherits these rows. */
  const queued = queue.scope === scope ? queue.rows : EMPTY_QUEUE;
  const [carry, setCarry] = useState<Carry | null>(null);
  const [overTray, setOverTray] = useState(false);
  const press = useRef<Press | null>(null);
  const overTrayRef = useRef(false);
  const suppressClick = useRef(0);
  const ghostRef = useRef<HTMLDivElement>(null);
  const trayRef = useRef<HTMLDivElement>(null);
  const point = useRef({ x: 0, y: 0 });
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
  const platform = useAppStore((state) => state.platform);
  const { containerRef, onKeyDown, getItemProps, activeIndex } =
    useListNavigation<HTMLDivElement>({
      itemSelector: ".child-main",
      roving: true,
    });
  const queuedIds = useMemo(
    () => new Set(queued.map((row) => row.id)),
    [queued],
  );
  const carriedIds = useMemo(
    () => new Set((carry?.rows ?? EMPTY_QUEUE).map((row) => row.id)),
    [carry],
  );
  const queuedBytes = queued.reduce(
    (sum, row) => sum + rowBytes(row, metric),
    0,
  );

  const rows = children.data?.rows;
  const order = useMemo(() => (rows ?? []).map((row) => row.id), [rows]);
  const rowsById = useMemo(
    () => new Map((rows ?? []).map((row) => [row.id, row])),
    [rows],
  );
  const [selection, setSelection] = useState<SelectionState>(EMPTY_SELECTION);
  const focusedId = order[Math.min(activeIndex, order.length - 1)];
  const actedIds = effectiveIds(selection, order, focusedId);

  useEffect(() => {
    setSelection(EMPTY_SELECTION);
  }, [scope]);

  useEffect(() => {
    setSelection((current) => pruneSelection(current, order));
  }, [order]);

  const activateRow = useCallback(
    (row: NodeRow) => {
      if (row.is_dir) onFocus(row.id);
      else if (!readOnly) onReveal(row.path);
    },
    [onFocus, onReveal, readOnly],
  );

  const selectRowWith = useCallback(
    (row: NodeRow, mode: SelectMode) => {
      setSelection((current) => selectRow(current, order, row.id, mode));
    },
    [order],
  );

  const copyRows = useCallback(
    async (ids: number[]) => {
      const picked = ids
        .map((id) => rowsById.get(id))
        .filter((row): row is NodeRow => Boolean(row));
      if (picked.length === 0) return;
      const written = await copyPaths(picked.map((row) => row.path));
      if (!written) return;
      toast({
        title:
          picked.length === 1
            ? t("common.pathCopied")
            : t("common.pathsCopied", { count: picked.length }),
        message: picked.length === 1 ? picked[0]!.name : undefined,
        tone: "success",
      });
    },
    [rowsById, t, toast],
  );

  const previewRow = useCallback(
    (row: NodeRow, group?: number[]) => {
      const ids = group?.includes(row.id) ? group : [row.id];
      const items = ids
        .map((id) => rowsById.get(id))
        .filter((item): item is NodeRow => item !== undefined);
      if (items.length === 0) return;
      const index = Math.max(
        items.findIndex((item) => item.id === row.id),
        0,
      );
      void previewPaths(
        items.map((item) => item.path),
        index,
      ).catch((error) =>
        toast({
          title: t("errors.generic"),
          message: errorMessage(error),
          tone: "danger",
        }),
      );
    },
    [rowsById, t, toast],
  );

  const queueRows = useCallback(
    (ids: number[]) => {
      setQueue((current) => {
        const existing = current.scope === scope ? current.rows : EMPTY_QUEUE;
        const additions = ids
          .map((id) => rowsById.get(id))
          .filter((row): row is NodeRow => Boolean(row))
          .filter((row) => !existing.some((item) => item.id === row.id));
        if (additions.length === 0) return current;
        return { scope, rows: [...existing, ...additions] };
      });
    },
    [rowsById, scope],
  );

  const setRowActions = useScanActions((state) => state.setRows);
  const actedRef = useRef<number[]>([]);

  useEffect(() => {
    actedRef.current = actedIds;
  }, [actedIds]);

  useEffect(() => {
    setRowActions(order.length > 0, readOnly);
    return () => setRowActions(false, readOnly);
  }, [order.length, readOnly, setRowActions]);

  const handleListKeyDown = useCallback(
    (event: ReactKeyboardEvent<HTMLDivElement>) => {
      onKeyDown(event);
      if (event.defaultPrevented) return;
      const target = event.target;
      const onRow =
        target instanceof Element && Boolean(target.closest(".child-main"));
      const mod = matchesModifier(event, platform);
      const row =
        focusedId === undefined ? null : (rowsById.get(focusedId) ?? null);

      if (event.key === "Escape" && selection.ids.length > 0) {
        event.preventDefault();
        setSelection(EMPTY_SELECTION);
        return;
      }
      if (!onRow) return;

      if (event.key === "Enter" && !mod && !event.altKey) {
        if (!row) return;
        event.preventDefault();
        activateRow(row);
        return;
      }
      if (event.key === " " && !mod && !event.altKey) {
        if (!row || readOnly || !canQuickLook()) return;
        event.preventDefault();
        previewRow(row);
        return;
      }
      if (event.key === "Delete" && !readOnly && actedIds.length > 0) {
        event.preventDefault();
        queueRows(actedIds);
      }
    },
    [
      activateRow,
      actedIds,
      focusedId,
      onKeyDown,
      platform,
      previewRow,
      queueRows,
      readOnly,
      rowsById,
      selection.ids.length,
    ],
  );

  useLayoutEffect(() => {
    const ghost = ghostRef.current;
    if (!ghost) return;
    ghost.style.left = `${point.current.x}px`;
    ghost.style.top = `${point.current.y}px`;
  });

  // Browser delivery of `pointerover` can trail the pointer by a frame, so the
  // release also asks the tray's box where it landed.
  const releaseLandsOnTray = useCallback((x: number, y: number) => {
    if (overTrayRef.current) return true;
    const box = trayRef.current?.getBoundingClientRect();
    if (!box) return false;
    return x >= box.left && x <= box.right && y >= box.top && y <= box.bottom;
  }, []);

  const grabRow = useCallback(
    (event: ReactPointerEvent<HTMLButtonElement>, row: NodeRow) => {
      if (event.button !== 0 || event.pointerType === "touch") return;
      const group = actedIds.includes(row.id)
        ? actedIds
            .map((id) => rowsById.get(id))
            .filter((item): item is NodeRow => Boolean(item))
        : [row];
      press.current = {
        rows: group,
        pointerId: event.pointerId,
        x: event.clientX,
        y: event.clientY,
        active: false,
      };
    },
    [actedIds, rowsById],
  );

  useEffect(() => {
    const drop = () => {
      press.current = null;
      overTrayRef.current = false;
      setCarry(null);
      setOverTray(false);
    };
    const move = (event: PointerEvent) => {
      const current = press.current;
      if (!current || current.pointerId !== event.pointerId) return;
      if (!current.active) {
        if (
          Math.hypot(event.clientX - current.x, event.clientY - current.y) <
          CARRY_INTENT
        ) {
          return;
        }
        current.active = true;
        setCarry({ rows: current.rows });
      }
      event.preventDefault();
      point.current = { x: event.clientX, y: event.clientY };
      const ghost = ghostRef.current;
      if (!ghost) return;
      ghost.style.left = `${event.clientX}px`;
      ghost.style.top = `${event.clientY}px`;
    };
    const release = (event: PointerEvent) => {
      const current = press.current;
      if (!current || current.pointerId !== event.pointerId) return;
      const carried = current.active;
      const droppedOnTray =
        carried && releaseLandsOnTray(event.clientX, event.clientY);
      drop();
      if (!carried) return;
      suppressClick.current = performance.now() + 300;
      if (droppedOnTray) queueRows(current.rows.map((row) => row.id));
    };
    const cancel = (event: KeyboardEvent | PointerEvent) => {
      if (event instanceof KeyboardEvent && event.key !== "Escape") return;
      drop();
    };
    const swallowClick = (event: MouseEvent) => {
      if (performance.now() >= suppressClick.current) return;
      const target = event.target;
      if (!(target instanceof Element) || !target.closest(".child-main"))
        return;
      event.preventDefault();
      event.stopPropagation();
    };
    // Tracked on the window: the row stops receiving the pointer as soon as a
    // carry leaves it, and the release has to end the gesture either way.
    window.addEventListener("pointermove", move, { passive: false });
    window.addEventListener("pointerup", release);
    window.addEventListener("pointercancel", cancel);
    window.addEventListener("keydown", cancel);
    window.addEventListener("blur", drop);
    window.addEventListener("click", swallowClick, true);
    return () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", release);
      window.removeEventListener("pointercancel", cancel);
      window.removeEventListener("keydown", cancel);
      window.removeEventListener("blur", drop);
      window.removeEventListener("click", swallowClick, true);
    };
  }, [queueRows, releaseLandsOnTray]);

  const trash = useMutation({
    mutationFn: async (rows: NodeRow[]) => {
      const plan = await api.cleanupPreview(
        scanId,
        rows.map((row) => ({
          node_id: row.id,
          category: "large_files" as const,
          safety: "review" as const,
        })),
      );
      if (plan.items.length === 0) throw new Error(t("inspector.broken"));
      return api.cleanupExecute(plan.token, "trash", true);
    },
    onSuccess: (result, rows) => {
      const first = rows[0];
      if (result.failed > 0) {
        toast({
          title: t("errors.generic"),
          message: result.errors[0]?.message ?? first?.path ?? "",
          tone: "danger",
        });
      } else {
        toast({
          title: t("inspector.trashed"),
          message:
            rows.length === 1
              ? (first?.name ?? "")
              : t("inspector.trashedMany", { count: rows.length }),
          tone: "success",
        });
      }
      setQueue((current) => ({
        scope,
        rows: current.rows.filter(
          (item) => !rows.some((row) => row.id === item.id),
        ),
      }));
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
    async (rows: NodeRow[]) => {
      if (trash.isPending || rows.length === 0) return;
      const returnFocus =
        document.activeElement instanceof HTMLElement
          ? document.activeElement
          : null;
      const only = rows.length === 1 ? rows[0] : null;
      const confirmed = await confirmDestructive({
        title: t("inspector.trashTitle"),
        message: only
          ? t(
              only.is_dir ? "inspector.trashFolderBody" : "inspector.trashBody",
              {
                name: only.name,
                size: formatBytes(rowBytes(only, metric), locale),
              },
            )
          : t("inspector.trashManyBody", {
              count: rows.length,
              size: formatBytes(
                rows.reduce((sum, row) => sum + rowBytes(row, metric), 0),
                locale,
              ),
            }),
        okLabel: t("inspector.trash"),
        cancelLabel: t("common.cancel"),
        returnFocus,
      });
      if (confirmed) trash.mutate(rows);
    },
    [locale, metric, t, trash],
  );

  useEffect(() => {
    const disposers = [
      registerCommand("quick-look", () => {
        const first = actedRef.current[0];
        const row = first === undefined ? undefined : rowsById.get(first);
        if (row && !readOnly && canQuickLook())
          previewRow(row, actedRef.current);
      }),
      registerCommand("reveal", () => {
        const first = actedRef.current[0];
        const row = first === undefined ? undefined : rowsById.get(first);
        if (row && !readOnly) onReveal(row.path);
      }),
      registerCommand("copy-path", () => {
        void copyRows(actedRef.current);
      }),
      registerCommand("move-to-trash", () => {
        if (readOnly) return;
        const picked = actedRef.current
          .map((id) => rowsById.get(id))
          .filter((row): row is NodeRow => Boolean(row));
        if (picked.length > 0) void requestTrash(picked);
      }),
    ];
    return () => disposers.forEach((dispose) => dispose());
  }, [copyRows, onReveal, previewRow, readOnly, requestTrash, rowsById]);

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
    <aside
      className={cn("inspector", carry && "is-carrying")}
      aria-label={t("inspector.children")}
    >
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
        onKeyDown={handleListKeyDown}
      >
        {children.isLoading ? (
          <LoadingState size={16} label={t("inspector.loading")} />
        ) : null}
        {children.isError ? (
          <p className="form-error">{errorMessage(children.error)}</p>
        ) : null}
        {(rows ?? []).map((row, index) => {
          const fraction = percentOf(rowBytes(row, metric), total);
          const selected = selection.ids.includes(row.id);
          const menuItems: ContextMenuEntry[] = [];
          if (!readOnly) {
            menuItems.push(
              {
                label: t("common.open"),
                onSelect: () => activateRow(row),
              },
              {
                label: revealLabel,
                onSelect: () => onReveal(row.path),
              },
            );
            if (canQuickLook()) {
              menuItems.push({
                label: t("common.quickLook"),
                icon: <Eye size={14} />,
                onSelect: () => previewRow(row),
              });
            }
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
                onSelect: () => void requestTrash([row]),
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
              selected={selected}
              onSelect={(mode) => selectRowWith(row, mode)}
              onActivate={() => activateRow(row)}
              stage={
                readOnly
                  ? undefined
                  : {
                      queued: queuedIds.has(row.id),
                      carried: carriedIds.has(row.id),
                      onGrab: (event) => grabRow(event, row),
                    }
              }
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

      {readOnly ? null : (
        <div
          ref={trayRef}
          className={cn(
            "inspector-tray",
            queued.length > 0 && "is-filled",
            carry && "is-ready",
            carry && overTray && "is-over",
          )}
          aria-live="polite"
          onPointerOver={() => {
            overTrayRef.current = true;
            setOverTray(true);
          }}
          onPointerOut={(event) => {
            if (event.currentTarget.contains(event.relatedTarget as Node)) {
              return;
            }
            overTrayRef.current = false;
            setOverTray(false);
          }}
        >
          {queued.length === 0 ? (
            <p className="inspector-tray-hint">
              <Trash2 size={15} aria-hidden="true" />
              <span>{t("inspector.dropHint")}</span>
            </p>
          ) : (
            <>
              <div className="inspector-tray-figure">
                <strong>
                  {queued.length === 1
                    ? t("inspector.queuedOne")
                    : t("inspector.queuedMany", { count: queued.length })}
                </strong>
                <span>{formatBytes(queuedBytes, locale)}</span>
              </div>
              <div className="inspector-tray-actions">
                <TextButton
                  type="button"
                  onClick={() => setQueue({ scope, rows: EMPTY_QUEUE })}
                  disabled={trash.isPending}
                >
                  {t("common.clear")}
                </TextButton>
                <Button
                  size="sm"
                  variant="danger"
                  icon={<Trash2 size={14} />}
                  loading={trash.isPending}
                  onClick={() => void requestTrash(queued)}
                >
                  {t("inspector.trash")}
                </Button>
              </div>
            </>
          )}
        </div>
      )}
      {carry ? (
        <div className="carry-ghost" ref={ghostRef} aria-hidden="true">
          {carry.rows[0]?.is_dir ? <Folder size={14} /> : <File size={14} />}
          <span dir="auto">
            {carry.rows.length === 1
              ? carry.rows[0]?.name
              : t("inspector.queuedMany", { count: carry.rows.length })}
          </span>
        </div>
      ) : null}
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
  selected,
  onSelect,
  onActivate,
  stage,
}: ChildRowProps) {
  const { t } = useTranslation();
  const Icon = row.is_dir ? Folder : row.kind === "symlink" ? Link2 : File;
  const choose = (event: ReactMouseEvent<HTMLElement>) =>
    onSelect(
      event.shiftKey
        ? "extend"
        : event.metaKey || event.ctrlKey
          ? "toggle"
          : "replace",
    );
  return (
    <div
      className={cn(
        "child-row",
        selected && "is-selected",
        stage?.queued && "is-queued",
        stage?.carried && "is-carried",
      )}
      role="listitem"
      data-name={row.name}
      data-selected={selected ? "true" : "false"}
    >
      <ContextMenu items={menuItems}>
        <button
          type="button"
          className={cn("child-main", row.is_dir && "is-folder")}
          data-name={row.name}
          aria-pressed={selected}
          onClick={choose}
          onDoubleClick={onActivate}
          onContextMenu={() => {
            if (!selected) onSelect("replace");
          }}
          onPointerDown={stage?.onGrab}
          onDragStart={(event) => event.preventDefault()}
          aria-keyshortcuts={stage ? "Delete" : undefined}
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
