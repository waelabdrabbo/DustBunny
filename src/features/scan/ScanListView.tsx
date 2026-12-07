import {
  useCallback,
  useMemo,
  useRef,
  useState,
  type MouseEvent as ReactMouseEvent,
  type PointerEvent as ReactPointerEvent,
} from "react";
import { useQuery } from "@tanstack/react-query";
import { SortAscendingIcon } from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { api } from "@/lib/api";
import type { ChartMetric, LayoutNode, NodeRow } from "@/lib/types";
import { useFeedback, type FeedbackNotice } from "@/lib/feedback";
import { useRowFeedback } from "@/lib/useRowFeedback";
import ContextMenu from "@/components/ContextMenu";
import Select from "@/components/Select";
import ExtensionListView from "./ExtensionListView";
import type { ListSort, ListSortField } from "./listItems";
import MillerColumnsView from "./MillerColumnsView";
import ScanTableView from "./ScanTableView";
import TrashTray from "./TrashTray";
import { useQueuedRows, useTrashQueue } from "./trashQueue";
import {
  nodeQueryKey,
  useRowActions,
  useRowCommands,
  type RowActions,
} from "./useRowActions";
import { useRowCarry } from "./useRowCarry";
import SectionFeedback from "@/components/SectionFeedback";

/** What a full-width scan list gets from its host to act on its rows. */
export interface ListKit {
  actions: RowActions;
  readOnly: boolean;
  queuedIds: ReadonlySet<number>;
  carriedIds: ReadonlySet<number>;
  /** Stages rows in the cleanup tray. */
  queue: (rows: NodeRow[]) => void;
  /** Starts a possible carry of `rows` towards the tray. */
  grab: (event: ReactPointerEvent<HTMLElement>, rows: NodeRow[]) => void;
  /** Names the row (and optional multi-selection group) a right-click opens the menu for. */
  menuFor: (row: NodeRow, group?: readonly NodeRow[]) => void;
  /** The rows the menu-bar commands act on right now. */
  setActed: (acted: () => NodeRow[]) => void;
  sort: ListSort;
  /** Sorts by `field`, or flips the direction when it already sorts by it. */
  toggleSort: (field: ListSortField) => void;
  /** Rows come from full folder listings rather than the chart's slice. */
  complete: boolean;
  /** The inline report of each row that has one. */
  feedback: ReadonlyMap<number, import("@/lib/feedback").FeedbackItem>;
  clearRowFeedback: (id: number) => void;
}

interface Props {
  view: "table" | "columns";
  pane: "items" | "types";
  scanId: string;
  root: LayoutNode;
  focusId: number | null;
  metric: ChartMetric;
  locale: string;
  readOnly: boolean;
  filterActive: boolean;
  hoveredId?: number | null;
  onHoverId?: (id: number | null) => void;
  onSelectionIdsChange: (ids: number[]) => void;
  onFocus: (id: number) => void;
  sort: ListSort;
  onToggleSort: (field: ListSortField) => void;
  complete: boolean;
  /** The filter's matches across the folder; the list shows them flat. */
  matches: NodeRow[] | null;
  trayContainer: HTMLElement | null;
}

/** The order the table and the columns list their rows in. */
export function ListSortSelect({
  sort,
  onChange,
}: {
  sort: ListSort;
  onChange: (field: ListSortField) => void;
}) {
  const { t } = useTranslation();
  return (
    <Select
      icon={SortAscendingIcon}
      className="compact list-sort"
      value={sort.field}
      onValueChange={(value) => onChange(value as ListSortField)}
      aria-label={t("inspector.sort")}
      options={[
        { value: "size", label: t("inspector.size") },
        { value: "name", label: t("inspector.sortName") },
        { value: "items", label: t("history.files") },
        { value: "mtime", label: t("inspector.sortMtime") },
      ]}
    />
  );
}

const NO_ROWS = (): NodeRow[] => [];

/**
 * The table and the columns, with everything the inspector offers for a row:
 * the context menu, the menu-bar commands, Quick Look, and the cleanup tray.
 */
export default function ScanListView({
  view,
  pane,
  scanId,
  root,
  focusId,
  metric,
  locale,
  readOnly,
  filterActive,
  hoveredId,
  onHoverId,
  onSelectionIdsChange,
  onFocus,
  sort,
  onToggleSort,
  complete,
  matches,
  trayContainer,
}: Props) {
  const feedback = useFeedback();
  const rowFeedback = useRowFeedback<number>();
  const onRowFeedback = useCallback(
    (rows: readonly NodeRow[], notice: FeedbackNotice) => {
      if (rows.length === 1) rowFeedback.report(rows[0]!.id, notice);
      else feedback.notifySection("scan-list", notice);
    },
    [feedback, rowFeedback],
  );
  const actions = useRowActions({
    scanId,
    metric,
    locale,
    readOnly,
    onFocus,
    onFeedback: onRowFeedback,
  });
  const queued = useQueuedRows(scanId);
  const addQueued = useTrashQueue((state) => state.add);
  const queue = useCallback(
    (rows: NodeRow[]) => {
      if (!readOnly) addQueued(scanId, rows);
    },
    [addQueued, readOnly, scanId],
  );
  const carry = useRowCarry(".pro-table-row, .miller-item", queue);
  const queuedIds = useMemo(
    () => new Set(queued.map((row) => row.id)),
    [queued],
  );

  const actedRef = useRef<() => NodeRow[]>(NO_ROWS);
  const acted = useCallback(() => actedRef.current(), []);
  useRowCommands(actions, root.children.length > 0, acted);
  const setActed = useCallback((next: () => NodeRow[]) => {
    actedRef.current = next;
  }, []);

  const [menuTarget, setMenuTarget] = useState<{
    row: NodeRow;
    group?: readonly NodeRow[];
  } | null>(null);
  const menuRow = menuTarget?.row ?? null;
  const pendingMenu = useRef(false);
  const menuPath = useQuery({
    queryKey: nodeQueryKey(scanId, menuRow?.id ?? -1),
    queryFn: () => api.scanNode(scanId, menuRow!.id),
    enabled: Boolean(menuRow && !menuRow.path),
    staleTime: 30_000,
  });
  const menuItems = useMemo(
    () =>
      menuRow
        ? actions.menuFor(
            menuRow.path
              ? menuRow
              : { ...menuRow, path: menuPath.data?.path ?? "" },
            menuTarget?.group,
          )
        : [],
    [actions, menuPath.data?.path, menuRow, menuTarget?.group],
  );
  const menuFor = useCallback((row: NodeRow, group?: readonly NodeRow[]) => {
    pendingMenu.current = true;
    setMenuTarget({ row, group });
  }, []);
  const onHostContextMenu = (event: ReactMouseEvent<HTMLDivElement>) => {
    if (!pendingMenu.current) event.preventDefault();
    pendingMenu.current = false;
  };

  const kit = useMemo<ListKit>(
    () => ({
      actions,
      readOnly,
      queuedIds,
      carriedIds: carry.carriedIds,
      queue,
      grab: carry.grab,
      menuFor,
      setActed,
      sort,
      toggleSort: onToggleSort,
      complete,
      feedback: rowFeedback.items,
      clearRowFeedback: rowFeedback.clear,
    }),
    [
      actions,
      carry.carriedIds,
      carry.grab,
      complete,
      menuFor,
      onToggleSort,
      queue,
      queuedIds,
      readOnly,
      rowFeedback.clear,
      rowFeedback.items,
      setActed,
      sort,
    ],
  );

  return (
    <>
      <SectionFeedback anchor="scan-list" />
      <ContextMenu items={menuItems}>
        <div
          className="scan-list-host"
          data-carrying={carry.carrying ? "true" : undefined}
          onContextMenu={onHostContextMenu}
        >
          {pane === "types" && !matches ? (
            <ExtensionListView
              view={view}
              scanId={scanId}
              focusId={focusId}
              metric={metric}
              locale={locale}
              hoveredId={hoveredId}
              onHoverId={onHoverId}
              onSelectionIdsChange={onSelectionIdsChange}
              kit={kit}
            />
          ) : view === "table" || matches ? (
            <ScanTableView
              matches={matches}
              scanId={scanId}
              root={root}
              metric={metric}
              locale={locale}
              filterActive={filterActive}
              hoveredId={hoveredId}
              onHoverId={onHoverId}
              onSelectionIdsChange={onSelectionIdsChange}
              onFocus={onFocus}
              kit={kit}
            />
          ) : (
            <MillerColumnsView
              scanId={scanId}
              root={root}
              metric={metric}
              locale={locale}
              filterActive={filterActive}
              hoveredId={hoveredId}
              onHoverId={onHoverId}
              onSelectionIdsChange={onSelectionIdsChange}
              onFocus={onFocus}
              kit={kit}
            />
          )}
        </div>
      </ContextMenu>
      {readOnly ? null : (
        <TrashTray
          scanId={scanId}
          metric={metric}
          locale={locale}
          actions={actions}
          trayRef={carry.trayRef}
          ready={carry.carrying}
          over={carry.carrying && carry.overTray}
          container={trayContainer}
          {...carry.trayHandlers}
        />
      )}
      {carry.ghost}
      {actions.reclaimDialog}
    </>
  );
}
