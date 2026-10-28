import { useEffect, useMemo, useState } from "react";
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
import { cn, formatBytes, formatDate, formatPercent } from "@/lib/format";
import { useListNavigation } from "@/hooks/useListNavigation";
import { copyPath, createContextMenuHandler, type ContextMenuItem } from "@/lib/native-context-menu";
import { useRevealLabel } from "@/lib/useNativeLabels";
import { isEditableTarget, isModalOpen, matchesModifier } from "@/lib/platform";
import { useAppStore } from "@/lib/store";
import type {
  CategorySummary,
  CleanupCategory,
  CleanupItem,
  CleanupPlan,
  CleanupResult,
  SafetyLevel,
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
  });
  const items = cleanup.data?.items ?? [];

  useEffect(() => {
    setSelected(
      new Set(
        (cleanup.data?.items ?? [])
          .filter((item) => item.safety === "safe")
          .map((item) => item.node_id),
      ),
    );
    const first = categoryOrder.find((value) => cleanup.data?.categories.some((cat) => cat.category === value));
    setCategory((current) => current ?? first ?? null);
  }, [scanId, cleanup.data]);

  const summaries = useMemo(() => {
    const map = new Map<CleanupCategory, CategorySummary>();
    for (const summary of cleanup.data?.categories ?? []) map.set(summary.category, summary);
    return map;
  }, [cleanup.data]);

  const visible = items.filter((item) => !category || item.category === category);
  const { containerRef, onKeyDown, getItemProps } = useListNavigation<HTMLDivElement>({
    itemSelector: ".cleanup-item-main",
  });
  const selectedItems = items.filter((item) => selected.has(item.node_id));
  const selectedBytes = selectedItems.reduce((sum, item) => sum + item.allocated, 0);
  const totalBytes = items.reduce((sum, item) => sum + item.allocated, 0);

  const toggle = (id: number) => {
    setSelected((current) => {
      const next = new Set(current);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const fail = (err: unknown) => {
    const message = typeof err === "string" ? err : err instanceof Error ? err.message : String(err);
    setError(message);
  };

  const reveal = (path: string) => {
    void api.revealPath(path).catch(fail);
  };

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
                {visible.length} items · {formatBytes(visible.reduce((sum, item) => sum + item.allocated, 0), locale)}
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

          <div className="cleanup-items" role="list" ref={containerRef} onKeyDown={onKeyDown}>
            {visible.map((item, index) => {
              const checked = selected.has(item.node_id);
              const menuItems: ContextMenuItem[] = [
                {
                  id: "reveal",
                  label: revealLabel,
                  action: () => reveal(item.path),
                },
                {
                  id: "copy-path",
                  label: t("shortcuts.copyPath"),
                  action: () => void copyPath(item.path),
                },
                { separator: true },
                {
                  id: "toggle",
                  label: checked ? t("cleanup.deselect") : t("cleanup.select"),
                  action: () => toggle(item.node_id),
                },
              ];
              return (
                <CleanupRow
                  key={item.node_id}
                  item={item}
                  checked={checked}
                  locale={locale}
                  onToggle={() => toggle(item.node_id)}
                  itemProps={getItemProps(index)}
                  contextMenu={createContextMenuHandler("cleanup-item", menuItems)}
                />
              );
            })}
            {visible.length === 0 ? <div className="empty-inline">{t("cleanup.noItems")}</div> : null}
            {cleanup.data?.truncated ? (
              <div className="empty-inline">{t("chart.truncated")}</div>
            ) : null}
          </div>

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

function CleanupRow({
  item,
  checked,
  locale,
  onToggle,
  itemProps,
  contextMenu,
}: {
  item: CleanupItem;
  checked: boolean;
  locale: string;
  onToggle: () => void;
  itemProps?: { tabIndex?: number; onFocus?: () => void };
  contextMenu?: (event: React.MouseEvent) => void;
}) {
  const { t } = useTranslation();
  const Icon = item.is_dir ? Folder : FileWarning;
  const date = item.mtime > 0 ? new Date(item.mtime * 1000).toISOString() : null;
  return (
    <div
      className={cn("cleanup-item", checked && "is-selected")}
      role="listitem"
      onContextMenu={contextMenu}
    >
      <label className="cleanup-check">
        <input
          type="checkbox"
          checked={checked}
          onChange={onToggle}
          aria-label={`${t("cleanup.select")} ${item.name}`}
        />
      </label>
      <button type="button" className="cleanup-item-main" onClick={onToggle} {...itemProps}>
        <span className={cn("cleanup-item-icon", item.is_dir && "folder")}>
          <Icon size={15} />
        </span>
        <span className="cleanup-item-copy">
          <span className="cleanup-item-name" dir="auto">{item.name}</span>
          <span className="cleanup-item-path" dir="ltr" title={item.path}>{item.path}</span>
        </span>
        <span className={cn("safety-pill", item.safety)}>{t(`cleanup.${safetyKey(item.safety)}`)}</span>
        <span className="cleanup-item-figures">
          <strong>{formatBytes(item.allocated, locale)}</strong>
          <small>{date ? formatDate(date, locale, { year: "numeric", month: "short", day: "numeric" }) : "—"}</small>
        </span>
      </button>
    </div>
  );
}

function safetyKey(safety: SafetyLevel): string {
  return safety === "safe" ? "safe" : safety === "risky" ? "risky" : "reviewTier";
}

// Retain percentage helper for future category shares.
void formatPercent;
