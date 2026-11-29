import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { EyeIcon, MagnifyingGlassIcon, TrashIcon } from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { api } from "@/lib/api";
import { copyPaths } from "@/lib/clipboard";
import { registerCommand } from "@/lib/commands";
import { confirmDestructive } from "@/lib/confirm";
import { errorMessage } from "@/lib/errors";
import { formatBytes } from "@/lib/format";
import { canQuickLook, previewPaths } from "@/lib/quickLook";
import { useScanActions } from "@/lib/scan-actions";
import { useAppStore } from "@/lib/store";
import type { ChartMetric, DeleteMode, LayoutNode, NodeRow } from "@/lib/types";
import { useRevealLabel } from "@/lib/useNativeLabels";
import type { ContextMenuEntry } from "@/components/ContextMenu";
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
  onReveal: (path: string) => void;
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
  onReveal,
}: Options) {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const toast = useAppStore((state) => state.toast);
  const deleteMode = useAppStore((state) => state.deleteMode);
  const revealLabel = useRevealLabel();
  const { scan } = useStartScan();
  const removeQueued = useTrashQueue((state) => state.remove);
  const clearQueue = useTrashQueue((state) => state.clear);
  const [reclaim, setReclaim] = useState<{
    open: boolean;
    mode: ReclaimDialogMode;
    rows: NodeRow[];
  }>({ open: false, mode: "offload", rows: [] });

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

  const fail = useCallback(
    (error: unknown, title = t("errors.generic")) =>
      toast({ title, message: errorMessage(error), tone: "danger" }),
    [t, toast],
  );

  const reveal = useCallback(
    async (row: NodeRow) => {
      if (readOnly) return;
      try {
        await withPaths([row], ([resolved]) => {
          if (resolved) onReveal(resolved.path);
        });
      } catch (error) {
        fail(error, t("errors.pathMissing"));
      }
    },
    [fail, onReveal, readOnly, t, withPaths],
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
        toast({
          title:
            resolved.length === 1
              ? t("common.pathCopied")
              : t("common.pathsCopied", { count: resolved.length }),
          message: resolved.length === 1 ? resolved[0]!.name : undefined,
          tone: "success",
        });
      } catch (error) {
        fail(error);
      }
    },
    [fail, t, toast, withPaths],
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
        fail(error);
      }
    },
    [fail, readOnly, withPaths],
  );

  const openReclaim = useCallback(
    async (mode: ReclaimDialogMode, rows: readonly NodeRow[]) => {
      if (readOnly || rows.length === 0) return;
      try {
        await withPaths(rows, (resolved) =>
          setReclaim({ open: true, mode, rows: resolved }),
        );
      } catch (error) {
        fail(error);
      }
    },
    [fail, readOnly, withPaths],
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
        toast({
          title: t("reclaim.evictDoneTitle"),
          message:
            result.warnings.length > 0
              ? result.warnings[0]!
              : t("reclaim.reclaimedSummary", {
                  size: formatBytes(result.bytes_reclaimed, locale),
                }),
          tone: result.warnings.length > 0 ? "neutral" : "success",
        });
        await queryClient.invalidateQueries({ queryKey: ["children", scanId] });
        await queryClient.invalidateQueries({ queryKey: ["layout", scanId] });
      } catch (error) {
        fail(error, t("reclaim.evictFailed"));
      }
    },
    [fail, locale, queryClient, scanId, t, toast],
  );

  const trash = useMutation({
    mutationFn: async ({
      rows,
      mode,
    }: {
      rows: NodeRow[];
      mode: DeleteMode;
    }) => {
      const plan = await api.cleanupPreview(
        scanId,
        rows.map((row) => ({
          node_id: row.id,
          category: "manual" as const,
          safety: "review" as const,
        })),
      );
      if (plan.items.length === 0) throw new Error(t("inspector.broken"));
      return api.cleanupExecute(plan.token, mode, true);
    },
    onSuccess: (result, { rows, mode }) => {
      const first = rows[0];
      const permanent = mode === "permanent";
      if (result.failed > 0) {
        toast({
          title: t("errors.generic"),
          message: result.errors[0]?.message ?? first?.path ?? "",
          tone: "danger",
        });
      } else {
        toast({
          title: t(permanent ? "inspector.deleted" : "inspector.trashed"),
          message:
            rows.length === 1
              ? (first?.name ?? "")
              : t(
                  permanent ? "inspector.deletedMany" : "inspector.trashedMany",
                  { count: rows.length },
                ),
          tone: "success",
        });
      }
      removeQueued(
        scanId,
        rows.map((row) => row.id),
      );
      invalidateTree();
      void queryClient.invalidateQueries({ queryKey: ["scan", scanId] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupScan", scanId] });
      void queryClient.invalidateQueries({ queryKey: ["coverage", scanId] });
      void queryClient.invalidateQueries({ queryKey: ["history"] });
    },
    onError: (error) => fail(error),
  });

  const trashMutate = trash.mutate;
  const trashPending = trash.isPending;

  const requestTrash = useCallback(
    async (rows: readonly NodeRow[], modeOverride?: DeleteMode) => {
      if (readOnly || trashPending || rows.length === 0) return;
      const mode = modeOverride ?? deleteMode;
      const permanent = mode === "permanent";
      const returnFocus =
        document.activeElement instanceof HTMLElement
          ? document.activeElement
          : null;
      const only = rows.length === 1 ? rows[0] : null;
      const confirmed = await confirmDestructive({
        title: t(permanent ? "inspector.deleteTitle" : "inspector.trashTitle"),
        message: only
          ? t(
              permanent
                ? only.is_dir
                  ? "inspector.deleteFolderBody"
                  : "inspector.deleteBody"
                : only.is_dir
                  ? "inspector.trashFolderBody"
                  : "inspector.trashBody",
              {
                name: only.name,
                size: formatBytes(rowBytes(only, metric), locale),
              },
            )
          : t(
              permanent
                ? "inspector.deleteManyBody"
                : "inspector.trashManyBody",
              {
                count: rows.length,
                size: formatBytes(
                  rows.reduce((sum, row) => sum + rowBytes(row, metric), 0),
                  locale,
                ),
              },
            ),
        okLabel: t(permanent ? "inspector.delete" : "inspector.trash"),
        cancelLabel: t("common.cancel"),
        tone: permanent ? "danger" : undefined,
        returnFocus,
      });
      if (confirmed) trashMutate({ rows: [...rows], mode });
    },
    [deleteMode, locale, metric, readOnly, t, trashMutate, trashPending],
  );

  const menuFor = useCallback(
    (row: NodeRow): ContextMenuEntry[] => {
      const items: ContextMenuEntry[] = [];
      if (!readOnly) {
        items.push(
          { label: t("common.open"), onSelect: () => activate(row) },
          { label: revealLabel, onSelect: () => void reveal(row) },
        );
        if (canQuickLook()) {
          items.push({
            label: t("common.quickLook"),
            icon: <EyeIcon size={14} />,
            onSelect: () => void preview([row]),
          });
        }
      }
      items.push({
        label: t("shortcuts.copyPath"),
        onSelect: () => void copy([row]),
      });
      if (row.is_dir) {
        items.push({
          label: t("search.inFolder"),
          icon: <MagnifyingGlassIcon size={14} />,
          onSelect: () =>
            void withPaths([row], ([resolved]) => {
              if (resolved) {
                useAppStore.getState().openSearchInFolder(resolved.path);
              }
            }).catch(fail),
        });
        if (!readOnly) {
          items.push({
            label: t("home.scanFolder"),
            onSelect: () =>
              void withPaths([row], ([resolved]) => {
                if (resolved) scan([resolved.path]);
              }).catch(fail),
          });
        }
      }
      if (!readOnly) {
        items.push(
          { separator: true },
          {
            label: t("reclaim.moveToFolderMenu"),
            onSelect: () => void openReclaim("offload", [row]),
          },
          {
            label: t("reclaim.compressMenu"),
            onSelect: () => void openReclaim("archive", [row]),
          },
          ...(isCloudSyncPath(row.path)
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
            onSelect: () => void requestTrash([row]),
          },
        );
      }
      return items;
    },
    [
      activate,
      copy,
      evictCloud,
      fail,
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

  const reclaimDialog = (
    <ReclaimDialog
      open={reclaim.open}
      onOpenChange={(open) => setReclaim((prev) => ({ ...prev, open }))}
      mode={reclaim.mode}
      scanId={scanId}
      rows={reclaim.rows}
      readOnly={readOnly}
      onCompleted={(result) => {
        if (result.trashed_originals) clearQueue(scanId);
        invalidateTree();
      }}
    />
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
