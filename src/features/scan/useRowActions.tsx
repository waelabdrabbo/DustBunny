import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { EyeIcon, MagnifyingGlassIcon, TrashIcon } from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { api } from "@/lib/api";
import { copyPaths } from "@/lib/clipboard";
import { registerCommand } from "@/lib/commands";
import { errorMessage } from "@/lib/errors";
import { formatBytes } from "@/lib/format";
import { canQuickLook, previewPaths } from "@/lib/quickLook";
import { useScanActions } from "@/lib/scan-actions";
import { useAppStore } from "@/lib/store";
import {
  useFeedbackState,
  useSurfaceFeedback,
  type FeedbackNotice,
} from "@/lib/feedback";
import type {
  ChartMetric,
  CleanupPlan,
  DeleteMode,
  LayoutNode,
  NodeRow,
} from "@/lib/types";
import { useRevealLabel } from "@/lib/useNativeLabels";
import { useCleanupProgress } from "@/lib/useCleanupProgress";
import CleanupResultDialog, {
  type CleanupResultSummary,
} from "@/components/CleanupResultDialog";
import Button from "@/components/Button";
import type { ContextMenuEntry } from "@/components/ContextMenu";
import DeleteReviewDialog, {
  type DeleteReviewItem,
} from "@/components/DeleteReviewDialog";
import ReclaimDialog, { type ReclaimDialogMode } from "./ReclaimDialog";
import { useTrashQueue } from "./trashQueue";
import { useStartScan } from "./useStartScan";

export const rowBytes = (row: NodeRow, metric: ChartMetric) =>
  metric === "logical" ? row.size : row.allocated;

export function isCloudSyncPath(path: string): boolean {
  const lower = path.toLowerCase();
  return (
    lower.includes("/library/mobile documents/") ||
    lower.includes("\\onedrive") ||
    lower.includes("/onedrive")
  );
}

/** A chart node as a list row; its path is looked up when an action needs it. */
export function layoutRow(node: LayoutNode): NodeRow {
  return {
    id: node.id,
    name: node.name,
    path: "",
    kind: node.kind,
    size: node.size,
    allocated: node.allocated,
    mtime: node.mtime,
    file_count: node.file_count,
    flags: node.flags,
    is_dir: node.is_dir,
  };
}

export const nodeQueryKey = (scanId: string, id: number) =>
  ["node", scanId, id] as const;

interface Options {
  scanId: string;
  metric: ChartMetric;
  locale: string;
  readOnly: boolean;
  onFocus: (id: number) => void;
  /** Where a row action's outcome belongs; falls back to the surface slot. */
  onFeedback?: (rows: readonly NodeRow[], notice: FeedbackNotice) => void;
}

export type RowActions = ReturnType<typeof useRowActions>;

/**
 * Everything a scan list can do to its rows: open, reveal, preview, copy,
 * move, compress, evict, and trash. The inspector, the table, and the columns
 * share it so each one offers the same menu and the same confirmations.
 */
export function useRowActions({
  scanId,
  metric,
  locale,
  readOnly,
  onFocus,
  onFeedback,
}: Options) {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const surfaceNotify = useSurfaceFeedback().notify;
  const deleteMode = useAppStore((state) => state.deleteMode);
  const revealLabel = useRevealLabel();
  const { scan } = useStartScan();
  const removeQueued = useTrashQueue((state) => state.remove);
  const [reclaim, setReclaim] = useState<{
    open: boolean;
    mode: ReclaimDialogMode;
    rows: NodeRow[];
  }>({ open: false, mode: "offload", rows: [] });
  const [deleteReview, setDeleteReview] = useState<{
    open: boolean;
    rows: NodeRow[];
    initialMode?: DeleteMode;
    plan: CleanupPlan | null;
    planRows: NodeRow[];
    error: string | null;
    executeError: string | null;
  }>({
    open: false,
    rows: [],
    plan: null,
    planRows: [],
    error: null,
    executeError: null,
  });
  const [resultSummary, setResultSummary] =
    useState<CleanupResultSummary | null>(null);
  const [resultOpen, setResultOpen] = useState(false);
  const [reclaimResult, setReclaimResult] = useState<{
    summary: CleanupResultSummary;
    warnings: string[];
    destination: string | null;
  } | null>(null);
  const [reclaimResultOpen, setReclaimResultOpen] = useState(false);
  const reclaimFeedback = useFeedbackState();

  const withPaths = useCallback(
    <T,>(
      rows: readonly NodeRow[],
      use: (resolved: NodeRow[]) => T | Promise<T>,
    ): Promise<T> => {
      // Rows that already carry a path act in the same task, so a native
      // panel opened from a key press is not deferred behind a lookup.
      if (rows.every((row) => row.path)) {
        return new Promise<T>((resolve) => resolve(use([...rows])));
      }
      return Promise.all(
        rows.map(async (row) => {
          if (row.path) return row;
          const node = await queryClient.fetchQuery({
            queryKey: nodeQueryKey(scanId, row.id),
            queryFn: () => api.scanNode(scanId, row.id),
            staleTime: 30_000,
          });
          return { ...row, path: node.path };
        }),
      ).then(use);
    },
    [queryClient, scanId],
  );

  const report = useCallback(
    (rows: readonly NodeRow[], notice: FeedbackNotice) => {
      if (onFeedback) onFeedback(rows, notice);
      else surfaceNotify(notice);
    },
    [onFeedback, surfaceNotify],
  );

  const fail = useCallback(
    (
      error: unknown,
      title = t("errors.generic"),
      rows: readonly NodeRow[] = [],
    ) => report(rows, { tone: "error", title, message: errorMessage(error) }),
    [report, t],
  );

  const reveal = useCallback(
    async (row: NodeRow) => {
      if (readOnly) return;
      try {
        await withPaths([row], async ([resolved]) => {
          if (resolved) await api.revealPath(resolved.path);
        });
      } catch (error) {
        fail(error, t("errors.pathMissing"), [row]);
      }
    },
    [fail, readOnly, t, withPaths],
  );

  const openFile = useCallback(
    async (row: NodeRow) => {
      if (readOnly) return;
      try {
        await withPaths([row], async ([resolved]) => {
          if (resolved) await api.openPath(resolved.path);
        });
      } catch (error) {
        fail(error, t("errors.pathMissing"), [row]);
      }
    },
    [fail, readOnly, t, withPaths],
  );

  const activate = useCallback(
    (row: NodeRow) => {
      if (row.is_dir) onFocus(row.id);
      else void reveal(row);
    },
    [onFocus, reveal],
  );

  const copy = useCallback(
    async (rows: readonly NodeRow[]) => {
      if (rows.length === 0) return;
      try {
        const resolved = await withPaths(rows, (found) => found);
        const written = await copyPaths(resolved.map((row) => row.path));
        if (!written) return;
        report(resolved, {
          tone: "success",
          title:
            resolved.length === 1
              ? t("common.pathCopied")
              : t("common.pathsCopied", { count: resolved.length }),
          message: resolved.length === 1 ? resolved[0]!.name : undefined,
        });
      } catch (error) {
        fail(error, t("errors.generic"), rows);
      }
    },
    [fail, report, t, withPaths],
  );

  const preview = useCallback(
    async (rows: readonly NodeRow[], index = 0) => {
      if (readOnly || rows.length === 0 || !canQuickLook()) return;
      try {
        await withPaths(rows, (resolved) =>
          previewPaths(
            resolved.map((row) => row.path),
            Math.max(0, Math.min(index, resolved.length - 1)),
          ),
        );
      } catch (error) {
        fail(error, t("errors.generic"), rows);
      }
    },
    [fail, readOnly, t, withPaths],
  );

  const openReclaim = useCallback(
    async (mode: ReclaimDialogMode, rows: readonly NodeRow[]) => {
      if (readOnly || rows.length === 0) return;
      try {
        await withPaths(rows, (resolved) =>
          setReclaim({ open: true, mode, rows: resolved }),
        );
      } catch (error) {
        fail(error, t("errors.generic"), rows);
      }
    },
    [fail, readOnly, t, withPaths],
  );

  const invalidateTree = useCallback(() => {
    void queryClient.invalidateQueries({ queryKey: ["children", scanId] });
    void queryClient.invalidateQueries({ queryKey: ["layout", scanId] });
    void queryClient.invalidateQueries({ queryKey: ["extensions", scanId] });
    void queryClient.invalidateQueries({
      queryKey: ["extensionFiles", scanId],
    });
  }, [queryClient, scanId]);

  const evictCloud = useCallback(
    async (row: NodeRow) => {
      try {
        const result = await api.reclaimEvictCloud(scanId, [row.id]);
        report([row], {
          tone: result.warnings.length > 0 ? "warning" : "success",
          title: t("reclaim.evictDoneTitle"),
          message:
            result.warnings.length > 0
              ? result.warnings[0]!
              : t("reclaim.reclaimedSummary", {
                  size: formatBytes(result.bytes_reclaimed, locale),
                }),
        });
        await queryClient.invalidateQueries({ queryKey: ["children", scanId] });
        await queryClient.invalidateQueries({ queryKey: ["layout", scanId] });
      } catch (error) {
        fail(error, t("reclaim.evictFailed"), [row]);
      }
    },
    [fail, locale, queryClient, report, scanId, t],
  );

  const previewSeq = useRef(0);
  const previewDelete = useMutation({
    mutationFn: async (rows: NodeRow[]) => {
      const plan = await api.cleanupPreview(
        scanId,
        rows.map((row) => ({
          node_id: row.id,
          category: "manual" as const,
          safety: "review" as const,
        })),
      );
      if (plan.items.length === 0) throw new Error(t("inspector.broken"));
      return plan;
    },
    onMutate: () => ({ seq: ++previewSeq.current }),
    onSuccess: (plan, rows, context) => {
      if (context?.seq !== previewSeq.current) return;
      setDeleteReview((prev) => ({
        ...prev,
        plan,
        planRows: rows,
        error: null,
      }));
    },
    onError: (error, _rows, context) => {
      if (context?.seq !== previewSeq.current) return;
      setDeleteReview((prev) => ({ ...prev, error: errorMessage(error) }));
    },
  });

  const trash = useMutation({
    mutationFn: async ({
      token,
      mode,
    }: {
      token: string;
      rows: NodeRow[];
      mode: DeleteMode;
      beforeBytes: number;
    }) => api.cleanupExecute(token, mode, true),
    onSuccess: (result, { rows, mode, beforeBytes }) => {
      setDeleteReview((prev) => ({
        ...prev,
        open: false,
        plan: null,
        planRows: [],
        executeError: null,
      }));
      setResultSummary({
        removed: result.removed,
        failed: result.failed,
        bytes: result.bytes,
        beforeBytes,
        mode,
        errors: result.errors,
      });
      setResultOpen(true);
      // Only rows the execute actually removed leave the tray; a failed path
      // is still on disk and stays queued for another try.
      const failedPaths = new Set(result.errors.map((error) => error.path));
      removeQueued(
        scanId,
        rows.filter((row) => !failedPaths.has(row.path)).map((row) => row.id),
      );
      invalidateTree();
      void queryClient.invalidateQueries({ queryKey: ["scan", scanId] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupScan", scanId] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupActivity"] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupJournal"] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupReceipts"] });
      void queryClient.invalidateQueries({ queryKey: ["trashOverview"] });
      void queryClient.invalidateQueries({ queryKey: ["coverage", scanId] });
      void queryClient.invalidateQueries({ queryKey: ["history"] });
    },
    onError: (error) =>
      setDeleteReview((prev) => ({
        ...prev,
        executeError: errorMessage(error),
      })),
  });

  const cleanupProgress = useCleanupProgress(
    trash.isPending ? trash.variables?.token : undefined,
  );

  const previewMutate = previewDelete.mutate;
  const trashPending = trash.isPending;

  const requestTrash = useCallback(
    async (rows: readonly NodeRow[], modeOverride?: DeleteMode) => {
      if (readOnly || trashPending || rows.length === 0) return;
      const list = [...rows];
      setDeleteReview({
        open: true,
        rows: list,
        initialMode: modeOverride ?? deleteMode,
        plan: null,
        planRows: [],
        error: null,
        executeError: null,
      });
      previewMutate(list);
    },
    [deleteMode, previewMutate, readOnly, trashPending],
  );

  const menuFor = useCallback(
    (row: NodeRow, group?: readonly NodeRow[]): ContextMenuEntry[] => {
      const targets = group && group.length > 0 ? [...group] : [row];
      const single = targets.length === 1;
      const items: ContextMenuEntry[] = [];
      if (!readOnly) {
        if (single) {
          items.push(
            {
              label: t("common.open"),
              onSelect: () => {
                if (row.is_dir) onFocus(row.id);
                else void openFile(row);
              },
            },
            { label: revealLabel, onSelect: () => void reveal(row) },
          );
        }
        if (canQuickLook()) {
          items.push({
            label: t("common.quickLook"),
            icon: <EyeIcon size={14} />,
            onSelect: () => void preview(targets),
          });
        }
      }
      items.push({
        label: t("shortcuts.copyPath"),
        onSelect: () => void copy(targets),
      });
      if (single && row.is_dir) {
        items.push({
          label: t("search.inFolder"),
          icon: <MagnifyingGlassIcon size={14} />,
          onSelect: () =>
            void withPaths([row], ([resolved]) => {
              if (resolved) {
                useAppStore.getState().openSearchInFolder(resolved.path);
              }
            }).catch((error) => fail(error, t("errors.generic"), [row])),
        });
        if (!readOnly) {
          items.push({
            label: t("home.scanFolder"),
            onSelect: () =>
              void withPaths([row], ([resolved]) => {
                if (resolved) scan([resolved.path]);
              }).catch((error) => fail(error, t("errors.generic"), [row])),
          });
        }
      }
      if (!readOnly) {
        items.push(
          { separator: true },
          {
            label: t("reclaim.moveToFolderMenu"),
            onSelect: () => void openReclaim("offload", targets),
          },
          {
            label: t("reclaim.compressMenu"),
            onSelect: () => void openReclaim("archive", targets),
          },
          ...(single && isCloudSyncPath(row.path)
            ? [
                {
                  label: t("reclaim.evictCloudMenu"),
                  onSelect: () => void evictCloud(row),
                },
              ]
            : []),
          { separator: true },
          {
            label: t("inspector.trash"),
            icon: <TrashIcon size={14} />,
            danger: true,
            onSelect: () => void requestTrash(targets),
          },
        );
      }
      return items;
    },
    [
      copy,
      evictCloud,
      fail,
      onFocus,
      openFile,
      openReclaim,
      preview,
      readOnly,
      requestTrash,
      reveal,
      revealLabel,
      scan,
      t,
      withPaths,
    ],
  );

  const deleteReviewItems = useMemo<DeleteReviewItem[]>(() => {
    if (deleteReview.plan) {
      return deleteReview.plan.items.map((item) => ({
        key: `${item.node_id}-${item.path_b64}`,
        path: item.path,
        safety: item.safety,
        size: formatBytes(item.allocated, locale),
      }));
    }
    return deleteReview.rows.map((row) => ({
      key: String(row.id),
      path: row.path || row.name,
      display: row.path ? undefined : row.name,
      safety: "review",
      size: formatBytes(rowBytes(row, metric), locale),
    }));
  }, [deleteReview.plan, deleteReview.rows, locale, metric]);

  const deleteReviewTotalBytes =
    deleteReview.plan?.total_allocated ??
    deleteReview.rows.reduce((sum, row) => sum + rowBytes(row, metric), 0);

  const reclaimDialog = (
    <>
      <ReclaimDialog
        open={reclaim.open}
        onOpenChange={(open) => setReclaim((prev) => ({ ...prev, open }))}
        mode={reclaim.mode}
        scanId={scanId}
        rows={reclaim.rows}
        readOnly={readOnly}
        onCompleted={(result) => {
          if (result.trashed_originals) {
            removeQueued(
              scanId,
              reclaim.rows.map((row) => row.id),
            );
          }
          invalidateTree();
          setReclaimResult({
            summary: {
              title: t(
                reclaim.mode === "offload"
                  ? "reclaim.offloadDoneTitle"
                  : "reclaim.archiveDoneTitle",
              ),
              description: result.trashed_originals
                ? t("reclaim.reclaimedSummary", {
                    size: formatBytes(result.bytes_reclaimed, locale),
                  })
                : t("reclaim.savedAt", {
                    path: result.destination_path ?? "",
                  }),
              tone: result.warnings.length > 0 ? "warning" : "success",
              removed: reclaim.rows.length,
              failed: 0,
              bytes: 0,
              hideZeroBytes: true,
              mode: "permanent",
              showTrash: result.trashed_originals,
            },
            warnings: result.warnings,
            destination: result.destination_path,
          });
          setReclaimResultOpen(true);
        }}
      />
      <DeleteReviewDialog
        open={deleteReview.open}
        onOpenChange={(open) =>
          setDeleteReview((prev) => ({
            ...prev,
            open,
            ...(open ? {} : { executeError: null }),
          }))
        }
        items={deleteReviewItems}
        totalBytes={deleteReviewTotalBytes}
        warnings={deleteReview.plan?.warnings ?? []}
        loading={previewDelete.isPending}
        error={deleteReview.error ?? deleteReview.executeError}
        onRetry={
          deleteReview.error
            ? () => previewMutate(deleteReview.rows)
            : undefined
        }
        executing={trash.isPending}
        progress={cleanupProgress}
        initialMode={deleteReview.initialMode}
        onExecute={(mode) => {
          if (!deleteReview.plan) return;
          setDeleteReview((prev) => ({ ...prev, executeError: null }));
          trash.mutate({
            token: deleteReview.plan.token,
            rows: deleteReview.planRows,
            mode,
            beforeBytes: deleteReviewTotalBytes,
          });
        }}
      />
      <CleanupResultDialog
        open={resultOpen}
        onOpenChange={setResultOpen}
        summary={resultSummary}
      />
      <CleanupResultDialog
        open={reclaimResultOpen}
        onOpenChange={setReclaimResultOpen}
        summary={reclaimResult?.summary ?? null}
        activity={null}
        feedback={reclaimFeedback}
        details={
          reclaimResult && reclaimResult.warnings.length > 0 ? (
            <div className="cleanup-result-errors">
              {reclaimResult.warnings.slice(0, 8).map((warning, index) => (
                <div key={`${warning}-${index}`}>
                  <small>{warning}</small>
                </div>
              ))}
            </div>
          ) : null
        }
        actions={
          reclaimResult?.destination ? (
            <Button
              type="button"
              onClick={() => {
                const destination = reclaimResult.destination;
                if (!destination) return;
                void api.revealPath(destination).catch((error: unknown) =>
                  reclaimFeedback.notify({
                    tone: "error",
                    title: t("errors.pathMissing"),
                    message: errorMessage(error),
                  }),
                );
              }}
            >
              {revealLabel}
            </Button>
          ) : null
        }
      />
    </>
  );

  return {
    readOnly,
    activate,
    reveal,
    copy,
    preview,
    openReclaim,
    evictCloud,
    requestTrash,
    trashPending,
    menuFor,
    reclaimDialog,
  };
}

/**
 * Publishes a list's row commands to the menu bar and shortcuts while it is
 * mounted. `acted` returns the rows a command applies to at the moment it runs.
 */
export function useRowCommands(
  actions: RowActions,
  hasRows: boolean,
  acted: () => NodeRow[],
) {
  const actedRef = useRef(acted);
  useEffect(() => {
    actedRef.current = acted;
  }, [acted]);
  const setRowActions = useScanActions((state) => state.setRows);
  const { readOnly, preview, reveal, copy, requestTrash } = actions;

  useEffect(() => {
    setRowActions(hasRows, readOnly);
    return () => setRowActions(false, readOnly);
  }, [hasRows, readOnly, setRowActions]);

  const handlers = useMemo(
    () => ({
      quickLook: () => {
        const rows = actedRef.current();
        if (rows.length > 0) void preview(rows, 0);
      },
      reveal: () => {
        const first = actedRef.current()[0];
        if (first) void reveal(first);
      },
      copy: () => void copy(actedRef.current()),
      trash: () => {
        const rows = actedRef.current();
        if (rows.length > 0) void requestTrash(rows);
      },
    }),
    [copy, preview, requestTrash, reveal],
  );

  useEffect(() => {
    const disposers = [
      registerCommand("quick-look", handlers.quickLook),
      registerCommand("reveal", handlers.reveal),
      registerCommand("copy-path", handlers.copy),
      registerCommand("move-to-trash", handlers.trash),
    ];
    return () => disposers.forEach((dispose) => dispose());
  }, [handlers]);
}
