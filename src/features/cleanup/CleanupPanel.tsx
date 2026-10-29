import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  AlertTriangle,
  Check,
  ChevronRight,
  FileWarning,
  Folder,
  HardDrive,
  Loader2,
  ShieldCheck,
  Sparkles,
  Trash2,
  X,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { api } from "@/lib/api";
import { cn, formatBytes } from "@/lib/format";
import { copyPath, openNativeContextMenu, type ContextMenuItem } from "@/lib/native-context-menu";
import { useRevealLabel } from "@/lib/useNativeLabels";
import { isEditableTarget, isModalOpen, matchesModifier } from "@/lib/platform";
import { useAppStore } from "@/lib/store";
import CleanupItemList from "./CleanupItemList";
import type {
  CategorySummary,
  CleanupCategory,
  CleanupItem,
  CleanupPlan,
  CleanupResult,
} from "@/lib/types";

interface Props {
  scanId: string;
  embedded?: boolean;
}

const categoryOrder: CleanupCategory[] = [
  "developer_artifacts",
  "caches",
  "temp",
  "logs",
  "old_downloads",
  "large_files",
  "trash",
];

const categoryKey: Record<CleanupCategory, string> = {
  developer_artifacts: "catDeveloperArtifacts",
  caches: "catCaches",
  temp: "catTemp",
  logs: "catLogs",
  old_downloads: "catOldDownloads",
  large_files: "catLargeFiles",
  trash: "catTrash",
};

const categoryIcon: Record<CleanupCategory, typeof Folder> = {
  developer_artifacts: FileWarning,
  caches: HardDrive,
  temp: Sparkles,
  logs: FileWarning,
  old_downloads: ChevronRight,
  large_files: HardDrive,
  trash: Trash2,
};

const NO_ITEMS: CleanupItem[] = [];

export default function CleanupPanel({ scanId, embedded = false }: Props) {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const revealLabel = useRevealLabel();
  const platform = useAppStore((state) => state.platform);
  const queryClient = useQueryClient();
  const [category, setCategory] = useState<CleanupCategory | null>(null);
  const [selected, setSelected] = useState<Set<number>>(new Set());
  const [reviewOpen, setReviewOpen] = useState(false);
  const [plan, setPlan] = useState<CleanupPlan | null>(null);
  const [mode, setMode] = useState<"trash" | "permanent">("trash");
  const [confirmText, setConfirmText] = useState("");
  const [result, setResult] = useState<CleanupResult | null>(null);
  const [error, setError] = useState<string | null>(null);

  const cleanup = useQuery({
    queryKey: ["cleanupScan", scanId],
    queryFn: () => api.cleanupScan(scanId),
    enabled: Boolean(scanId),
    staleTime: 60_000,
  });
  const items = cleanup.data?.items ?? NO_ITEMS;
  const initializedScan = useRef<string | null>(null);

  useEffect(() => {
    const data = cleanup.data;
    if (!data || initializedScan.current === data.scan_id) return;
    initializedScan.current = data.scan_id;
    setSelected(
      new Set(
        data.items
          .filter((item) => item.safety === "safe")
          .map((item) => item.node_id),
      ),
    );
    setCategory(
      categoryOrder.find((value) => data.categories.some((cat) => cat.category === value)) ?? null,
    );
  }, [cleanup.data]);

  const summaries = useMemo(() => {
    const map = new Map<CleanupCategory, CategorySummary>();
    for (const summary of cleanup.data?.categories ?? []) map.set(summary.category, summary);
    return map;
  }, [cleanup.data]);

  const visible = useMemo(
    () => (category ? items.filter((item) => item.category === category) : items),
    [items, category],
  );
  const selectedItems = useMemo(
    () => items.filter((item) => selected.has(item.node_id)),
    [items, selected],
  );
  const selectedBytes = useMemo(
    () => selectedItems.reduce((sum, item) => sum + item.allocated, 0),
    [selectedItems],
  );
  const visibleBytes = useMemo(
    () => visible.reduce((sum, item) => sum + item.allocated, 0),
    [visible],
  );
  const totalBytes = useMemo(
    () => items.reduce((sum, item) => sum + item.allocated, 0),
    [items],
  );

  const toggle = useCallback((id: number) => {
    setSelected((current) => {
      const next = new Set(current);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  }, []);

  const fail = useCallback((err: unknown) => {
    const message = typeof err === "string" ? err : err instanceof Error ? err.message : String(err);
    setError(message);
  }, []);

  const reveal = useCallback(
    (path: string) => {
      void api.revealPath(path).catch(fail);
    },
    [fail],
  );

  const openContextMenu = useCallback(
    (event: React.MouseEvent, item: CleanupItem, checked: boolean) => {
      event.preventDefault();
      event.stopPropagation();
      const menuItems: ContextMenuItem[] = [
        { id: "reveal", label: revealLabel, action: () => reveal(item.path) },
        { id: "copy-path", label: t("shortcuts.copyPath"), action: () => void copyPath(item.path) },
        { separator: true },
        {
          id: "toggle",
          label: checked ? t("cleanup.deselect") : t("cleanup.select"),
          action: () => toggle(item.node_id),
        },
      ];
      void openNativeContextMenu({
        target: "cleanup-item",
        x: event.clientX,
        y: event.clientY,
        items: menuItems,
      }).catch((cause) => console.warn("context menu unavailable", cause));
    },
    [reveal, revealLabel, t, toggle],
  );

  const preview = useMutation({
    mutationFn: () =>
      api.cleanupPreview(
        scanId,
        selectedItems.map((item) => ({
          node_id: item.node_id,
          category: item.category,
          safety: item.safety,
        })),
      ),
    onSuccess: (next) => {
      setPlan(next);
      setError(null);
      setConfirmText("");
      setResult(null);
      setReviewOpen(true);
    },
    onError: fail,
  });

  useEffect(() => {
    const handler = (event: KeyboardEvent) => {
      if (event.defaultPrevented || isModalOpen()) return;
      if (!matchesModifier(event, platform) || event.key !== "Enter") return;
      if (isEditableTarget(event.target)) return;
      if (selectedItems.length === 0 || preview.isPending) return;
      event.preventDefault();
      preview.mutate();
    };
    window.addEventListener("keydown", handler);
    return () => window.removeEventListener("keydown", handler);
  }, [platform, preview, selectedItems.length]);

  const execute = useMutation({
    mutationFn: () =>
      api.cleanupExecute(plan!.token, mode, mode === "trash" || confirmText === "DELETE"),
    onSuccess: (next) => {
      setResult(next);
      setPlan(null);
      setReviewOpen(false);
      setSelected(new Set());
      setConfirmText("");
      void queryClient.invalidateQueries({ queryKey: ["scan", scanId] });
      void queryClient.invalidateQueries({ queryKey: ["layout", scanId] });
      void queryClient.invalidateQueries({ queryKey: ["children", scanId] });
      void queryClient.invalidateQueries({ queryKey: ["coverage", scanId] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupScan", scanId] });
      void queryClient.invalidateQueries({ queryKey: ["history"] });
    },
    onError: fail,
  });

  if (cleanup.isLoading) {
    return (
      <div className="cleanup-loading">
        <Loader2 size={18} className="spin" />
        {t("common.loading")}
      </div>
    );
  }

  if (cleanup.isError) {
    return (
      <div className="cleanup-empty">
        <AlertTriangle size={22} />
        <h2>{t("errors.generic")}</h2>
        <p>{String(cleanup.error)}</p>
        <button type="button" className="button subtle small" onClick={() => cleanup.refetch()}>
          {t("common.retry")}
        </button>
      </div>
    );
  }

  if (items.length === 0) {
    return (
      <div className="cleanup-empty">
        <ShieldCheck size={26} />
        <h2>{t("cleanup.emptyTitle")}</h2>
        <p>{t("cleanup.emptyBody")}</p>
      </div>
    );
  }

  return (
    <div className={cn("cleanup-workspace", embedded && "is-embedded")}>
      {error ? (
        <div className="cleanup-error">
          <AlertTriangle size={15} />
          <span>{error}</span>
          <button type="button" className="icon-button tiny" onClick={() => setError(null)} aria-label={t("common.close")}>
            <X size={13} />
          </button>
        </div>
      ) : null}

      <div className="cleanup-layout">
        <aside className="cleanup-rail" aria-label={t("cleanup.categories")}>
          <div className="cleanup-rail-head">
            <span className="micro-label">{t("cleanup.suggestions")}</span>
            <strong>{formatBytes(totalBytes, locale)}</strong>
            <small>{items.length} items</small>
          </div>
          {categoryOrder
            .filter((value) => summaries.has(value))
            .map((value) => {
              const summary = summaries.get(value)!;
              const Icon = categoryIcon[value];
              return (
                <button
                  type="button"
                  key={value}
                  className={cn("cleanup-cat", category === value && "is-active")}
                  onClick={() => setCategory(value)}
                >
                  <span className="cleanup-cat-icon">
                    <Icon size={15} />
                  </span>
                  <span className="cleanup-cat-copy">
                    <strong>{t(`cleanup.${categoryKey[value]}`)}</strong>
                    <small>{summary.count} · {formatBytes(summary.bytes, locale)}</small>
                  </span>
                </button>
              );
            })}
        </aside>

        <section className="cleanup-ledger">
          <div className="cleanup-ledger-head">
            <div>
              <h2>{category ? t(`cleanup.${categoryKey[category]}`) : t("cleanup.items")}</h2>
              <p>
                {visible.length} items · {formatBytes(visibleBytes, locale)}
              </p>
            </div>
            <div className="cleanup-ledger-actions">
              <button
                type="button"
                className="text-button"
                onClick={() =>
                  setSelected((current) => {
                    const next = new Set(current);
                    for (const item of visible) {
                      if (item.safety === "safe") next.add(item.node_id);
                    }
                    return next;
                  })
                }
              >
                {t("cleanup.selectSafe")}
              </button>
              <button
                type="button"
                className="button primary small"
                disabled={selectedItems.length === 0 || preview.isPending}
                onClick={() => preview.mutate()}
              >
                {preview.isPending ? <Loader2 size={14} className="spin" /> : <Trash2 size={14} />}
                {t("cleanup.review")}
              </button>
            </div>
          </div>

          <CleanupItemList
            items={visible}
            selected={selected}
            locale={locale}
            truncated={Boolean(cleanup.data?.truncated)}
            onToggle={toggle}
            onContextMenu={openContextMenu}
          />

          <div className="cleanup-summary">
            <div>
              <span>{t("cleanup.selectedCount", { count: selectedItems.length })}</span>
              <strong>{formatBytes(selectedBytes, locale)}</strong>
            </div>
            <p>{t("cleanup.safeHint")}</p>
            <button
              type="button"
              className="button primary"
              disabled={selectedItems.length === 0 || preview.isPending}
              onClick={() => preview.mutate()}
            >
              <Trash2 size={15} />
              {t("cleanup.review")}
            </button>
          </div>
        </section>
      </div>

      <Dialog.Root open={reviewOpen} onOpenChange={setReviewOpen}>
        <Dialog.Portal>
          <Dialog.Overlay className="dialog-overlay" />
          <Dialog.Content className="dialog-content cleanup-dialog" aria-describedby="cleanup-review-desc">
            <div className="dialog-head">
              <div>
                <Dialog.Title className="dialog-title">{t("cleanup.reviewTitle")}</Dialog.Title>
                <Dialog.Description id="cleanup-review-desc" className="dialog-desc">
                  {t("cleanup.reviewSubtitle")}
                </Dialog.Description>
              </div>
              <Dialog.Close asChild>
                <button type="button" className="icon-button" aria-label={t("common.close")}>
                  <X size={18} />
                </button>
              </Dialog.Close>
            </div>
            {plan ? (
              <>
                <div className="cleanup-review-summary">
                  <div>
                    <span>{t("cleanup.selectedCount", { count: plan.items.length })}</span>
                    <strong>{formatBytes(plan.total_allocated, locale)}</strong>
                  </div>
                  <span className="tag">{t("cleanup.reviewNote")}</span>
                </div>
                <div className="cleanup-review-list">
                  {plan.items.map((item) => (
                    <div className="cleanup-review-row" key={item.node_id}>
                      <span className={cn("safety-dot", item.safety)} />
                      <span className="cleanup-review-path" dir="ltr">{item.path}</span>
                      <span>{formatBytes(item.allocated, locale)}</span>
                    </div>
                  ))}
                </div>
                {plan.warnings.map((warning) => (
                  <p className="cleanup-warning" key={warning}>
                    <AlertTriangle size={14} /> {warning}
                  </p>
                ))}
                <div className="cleanup-mode">
                  <span className="field-label">{t("cleanup.mode")}</span>
                  <div className="segmented wide">
                    <button
                      type="button"
                      className={mode === "trash" ? "is-active" : ""}
                      onClick={() => setMode("trash")}
                    >
                      <Trash2 size={13} /> {t("cleanup.moveToTrash")}
                    </button>
                    <button
                      type="button"
                      className={mode === "permanent" ? "is-active danger" : ""}
                      onClick={() => setMode("permanent")}
                    >
                      {t("cleanup.deletePermanently")}
                    </button>
                  </div>
                </div>
                {mode === "permanent" ? (
                  <div className="permanent-warning">
                    <AlertTriangle size={16} />
                    <div>
                      <strong>{t("cleanup.permanentWarning")}</strong>
                      <p>{t("cleanup.permanentConfirm")}</p>
                      <input
                        className="field confirm-field"
                        value={confirmText}
                        onChange={(event) => setConfirmText(event.target.value)}
                        placeholder="DELETE"
                        dir="ltr"
                        aria-label={t("cleanup.permanentConfirm")}
                      />
                    </div>
                  </div>
                ) : null}
                <div className="dialog-actions">
                  <Dialog.Close asChild>
                    <button type="button" className="button ghost">{t("common.cancel")}</button>
                  </Dialog.Close>
                  <button
                    type="button"
                    className={cn("button", mode === "permanent" ? "danger-button" : "primary")}
                    disabled={
                      execute.isPending ||
                      (mode === "permanent" && confirmText !== "DELETE")
                    }
                    onClick={() => execute.mutate()}
                  >
                    {execute.isPending ? <Loader2 size={15} className="spin" /> : <Trash2 size={15} />}
                    {mode === "permanent"
                      ? t("cleanup.executeDelete", { size: formatBytes(plan.total_allocated, locale) })
                      : t("cleanup.executeTrash", { size: formatBytes(plan.total_allocated, locale) })}
                  </button>
                </div>
              </>
            ) : (
              <div className="cleanup-loading">
                <Loader2 size={18} className="spin" /> {t("cleanup.preflight")}
              </div>
            )}
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>

      <Dialog.Root open={Boolean(result)} onOpenChange={(next) => !next && setResult(null)}>
        <Dialog.Portal>
          <Dialog.Overlay className="dialog-overlay" />
          <Dialog.Content className="dialog-content cleanup-result-dialog" aria-describedby="cleanup-result-desc">
            <div className="result-icon">
              <Check size={24} />
            </div>
            <Dialog.Title className="dialog-title">{t("cleanup.resultTitle")}</Dialog.Title>
            <Dialog.Description id="cleanup-result-desc" className="dialog-desc">
              {result
                ? t("cleanup.resultBody", {
                    removed: result.removed,
                    bytes: formatBytes(result.bytes, locale),
                  })
                : ""}
            </Dialog.Description>
            {result && result.failed > 0 ? (
              <div className="cleanup-result-errors">
                <p className="form-error">{t("cleanup.resultFailed", { count: result.failed })}</p>
                {result.errors.slice(0, 8).map((failure) => (
                  <div key={failure.path}>
                    <span dir="ltr">{failure.path}</span>
                    <small>{failure.message}</small>
                  </div>
                ))}
              </div>
            ) : null}
            <div className="dialog-actions">
              <button type="button" className="button primary" onClick={() => setResult(null)}>
                {t("cleanup.done")}
              </button>
            </div>
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>
    </div>
  );
}
