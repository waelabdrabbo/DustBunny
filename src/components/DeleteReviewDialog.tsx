import { useEffect, useMemo, useState, type ReactNode } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { useTranslation } from "react-i18next";
import { confirmDestructive } from "@/lib/confirm";
import { cn, formatBytes, formatCount, pluralize } from "@/lib/format";
import { useAppStore } from "@/lib/store";
import { useHeldValue } from "@/lib/useHeldValue";
import type { CleanupProgressEvent } from "@/lib/api";
import type { DeleteMode } from "@/lib/types";
import Button from "./Button";
import Collapse from "./Collapse";
import DialogActions from "./DialogActions";
import DialogShell from "./DialogShell";
import { DisclosureChevron } from "./Disclosure";
import InlineLoading from "./InlineLoading";
import {
  DeleteModeField,
  ReviewError,
  ReviewItemsSummary,
  ReviewLedger,
  ReviewList,
  ReviewPath,
  ReviewRow,
  ReviewSummary,
  ReviewSummaryIcon,
  ReviewWarning,
} from "./Review";

export interface DeleteReviewItem {
  key: string;
  path: string;
  display?: string;
  safety?: string;
  tag?: ReactNode;
  size: string;
}

export interface DeleteReviewGroup {
  key: string;
  title: ReactNode;
  subtitle?: ReactNode;
  visual?: ReactNode;
  size: string;
  items: DeleteReviewItem[];
}

export interface DeleteReviewDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title?: string;
  description?: string;
  items: DeleteReviewItem[];
  groups?: DeleteReviewGroup[];
  totalBytes: number;
  warnings?: string[];
  loading?: boolean;
  loadingLabel?: string;
  error?: string | null;
  onRetry?: () => void;
  executing?: boolean;
  initialMode?: DeleteMode;
  progress?: CleanupProgressEvent | null;
  onExecute: (mode: DeleteMode) => void;
  onRemoveItem?: (key: string) => void;
  executeLabel?: (mode: DeleteMode, formattedSize: string) => string;
  header?: ReactNode;
}

const EMPTY_WARNINGS: string[] = [];

/**
 * Shared pre-delete review dialog implementing the Cleanup bulk-delete flow:
 * ledger summary, inspectable path list, Trash vs permanent selector, and
 * extra confirmation before permanent deletion.
 */
export default function DeleteReviewDialog({
  open,
  onOpenChange,
  title,
  description,
  items,
  groups,
  totalBytes,
  warnings = EMPTY_WARNINGS,
  loading = false,
  loadingLabel,
  error = null,
  onRetry,
  executing = false,
  initialMode,
  progress,
  onExecute,
  onRemoveItem,
  executeLabel,
  header,
}: DeleteReviewDialogProps) {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const defaultDeleteMode = useAppStore((state) => state.deleteMode);
  const [pickedMode, setPickedMode] = useState<DeleteMode | null>(null);
  const [expandedGroups, setExpandedGroups] = useState<Set<string>>(
    () => new Set(),
  );
  const mode = pickedMode ?? initialMode ?? defaultDeleteMode;

  const snapshot = useMemo(
    () => ({ title, description, items, groups, totalBytes, warnings, header }),
    [title, description, items, groups, totalBytes, warnings, header],
  );
  const held = useHeldValue(open, snapshot);
  const shownProgress = useHeldValue(open, progress ?? null);

  const handleOpenChange = (next: boolean) => {
    if (!next && executing) return;
    onOpenChange(next);
  };

  useEffect(() => {
    if (!open) {
      setPickedMode(null);
      setExpandedGroups(new Set());
    }
  }, [open]);

  const toggleGroup = (key: string) => {
    setExpandedGroups((current) => {
      const next = new Set(current);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });
  };

  const heldGroups = held.groups && held.groups.length > 0 ? held.groups : null;
  const heldItems = heldGroups
    ? heldGroups.flatMap((group) => group.items)
    : held.items;
  const liveCount =
    groups && groups.length > 0
      ? groups.reduce((sum, group) => sum + group.items.length, 0)
      : items.length;

  const formattedSize = formatBytes(held.totalBytes, locale);
  const hasSize =
    held.totalBytes > 0 || heldItems.some((item) => Boolean(item.size));
  const commitLabel = executeLabel
    ? executeLabel(mode, formattedSize)
    : mode === "permanent"
      ? t("cleanup.executeDelete", { size: formattedSize })
      : t("cleanup.executeTrash", { size: formattedSize });

  const requestExecute = async () => {
    if (executing || loading || liveCount === 0) return;
    if (mode === "permanent") {
      const returnFocus =
        document.activeElement instanceof HTMLElement
          ? document.activeElement
          : null;
      const confirmed = await confirmDestructive({
        title: t("cleanup.confirmPermanentTitle"),
        message: t("cleanup.confirmPermanentBody", {
          count: liveCount,
          size: formattedSize,
        }),
        okLabel: t("cleanup.deletePermanently"),
        cancelLabel: t("common.cancel"),
        tone: "danger",
        returnFocus,
      });
      if (!confirmed) return;
    }
    onExecute(mode);
  };

  const modeLabel =
    mode === "permanent"
      ? t("cleanup.deletePermanently")
      : t("cleanup.moveToTrash");

  const renderSummary = () => {
    if (held.header) return null;
    if (heldGroups && heldGroups.length === 1) {
      const singleGroup = heldGroups[0]!;
      return (
        <ReviewSummary
          visual={singleGroup.visual ?? <ReviewSummaryIcon mode={mode} />}
          title={singleGroup.title}
          subtitle={
            singleGroup.subtitle ??
            t("apps.groupCount", { count: singleGroup.items.length })
          }
          trailingValue={hasSize ? formattedSize : undefined}
          trailingMeta={modeLabel}
        />
      );
    }
    if (heldGroups && heldGroups.length > 1) {
      return (
        <ReviewSummary
          visual={<ReviewSummaryIcon mode={mode} />}
          title={t("cleanup.reviewGroupCount", {
            count: heldGroups.length,
            formatted: formatCount(heldGroups.length, locale),
          })}
          subtitle={t("cleanup.reviewItemCount", {
            count: heldItems.length,
            formatted: formatCount(heldItems.length, locale),
          })}
          trailingValue={hasSize ? formattedSize : undefined}
          trailingMeta={modeLabel}
        />
      );
    }
    return (
      <ReviewItemsSummary
        items={heldItems}
        totalBytes={held.totalBytes}
        mode={mode}
        locale={locale}
      />
    );
  };

  return (
    <Dialog.Root open={open} onOpenChange={handleOpenChange}>
      <DialogShell
        title={held.title ?? t("cleanup.review")}
        description={held.description}
        className="cleanup-dialog"
        busy={executing}
      >
        <div className="dialog-body review-dialog-body">
          {loading ? (
            <InlineLoading label={loadingLabel ?? t("cleanup.preflight")} />
          ) : (
            <>
              {held.header}
              {error && onRetry ? (
                <ReviewError
                  message={t("errors.generic")}
                  detail={error}
                  onRetry={onRetry}
                />
              ) : (
                <>
                  {renderSummary()}
                  <ReviewLedger>
                    {hasSize
                      ? t(
                          pluralize(
                            heldItems.length,
                            "cleanup.ledgerOne",
                            "cleanup.ledgerMany",
                          ),
                          {
                            count: formatCount(heldItems.length, locale),
                            size: formattedSize,
                            mode: modeLabel,
                          },
                        )
                      : t("cleanup.ledgerNoSize", {
                          count: heldItems.length,
                          formatted: formatCount(heldItems.length, locale),
                          mode: modeLabel,
                        })}
                  </ReviewLedger>
                  {heldGroups && heldGroups.length > 1 ? (
                    <ul className="review-group-list">
                      {heldGroups.map((group) => {
                        const expanded = expandedGroups.has(group.key);
                        const expandable = group.items.length > 0;
                        return (
                          <li
                            key={group.key}
                            className={cn(
                              "review-group-item",
                              expanded && "is-open",
                            )}
                          >
                            <button
                              type="button"
                              className="review-group-toggle"
                              aria-expanded={expandable ? expanded : undefined}
                              disabled={!expandable}
                              onClick={() => toggleGroup(group.key)}
                            >
                              {group.visual}
                              <span className="review-group-copy">
                                <strong
                                  className="review-group-title"
                                  dir="auto"
                                >
                                  {group.title}
                                </strong>
                                <span className="review-group-meta">
                                  {group.subtitle ? (
                                    <span className="review-group-subtitle">
                                      {group.subtitle}
                                    </span>
                                  ) : null}
                                  <span
                                    className={cn(
                                      "review-group-count",
                                      Boolean(group.subtitle) && "has-dot",
                                    )}
                                  >
                                    {t("apps.groupCount", {
                                      count: group.items.length,
                                    })}
                                  </span>
                                </span>
                              </span>
                              <span className="review-group-trailing">
                                {group.size ? (
                                  <span className="review-group-size">
                                    {group.size}
                                  </span>
                                ) : null}
                                <DisclosureChevron
                                  open={expanded}
                                  idle={!expandable}
                                  size={14}
                                />
                              </span>
                            </button>
                            {expandable ? (
                              <Collapse open={expanded}>
                                <div className="review-group-items">
                                  {group.items.map((item) => (
                                    <ReviewRow
                                      key={item.key}
                                      safety={item.safety ?? "review"}
                                      path={
                                        <ReviewPath
                                          path={item.path}
                                          display={item.display}
                                        />
                                      }
                                      tag={item.tag}
                                      size={item.size}
                                      onRemove={
                                        onRemoveItem
                                          ? () => onRemoveItem(item.key)
                                          : undefined
                                      }
                                      removeDisabled={executing || loading}
                                    />
                                  ))}
                                </div>
                              </Collapse>
                            ) : null}
                          </li>
                        );
                      })}
                    </ul>
                  ) : (
                    <ReviewList>
                      {heldItems.map((item) => (
                        <ReviewRow
                          key={item.key}
                          safety={item.safety ?? "review"}
                          path={
                            <ReviewPath
                              path={item.path}
                              display={item.display}
                            />
                          }
                          tag={item.tag}
                          size={item.size}
                          onRemove={
                            onRemoveItem
                              ? () => onRemoveItem(item.key)
                              : undefined
                          }
                          removeDisabled={executing || loading}
                        />
                      ))}
                    </ReviewList>
                  )}
                  {held.warnings.map((warning) => (
                    <ReviewWarning key={warning}>{warning}</ReviewWarning>
                  ))}
                  <DeleteModeField
                    value={mode}
                    onChange={setPickedMode}
                    progress={shownProgress}
                    error={error}
                  />
                </>
              )}
            </>
          )}
        </div>
        <DialogActions>
          <Dialog.Close asChild>
            <Button type="button" variant="ghost" disabled={executing}>
              {t("common.cancel")}
            </Button>
          </Dialog.Close>
          <Button
            type="button"
            variant={mode === "permanent" ? "danger" : "primary"}
            disabled={
              loading ||
              executing ||
              liveCount === 0 ||
              Boolean(error && onRetry)
            }
            loading={executing}
            onClick={() => void requestExecute()}
          >
            {commitLabel}
          </Button>
        </DialogActions>
      </DialogShell>
    </Dialog.Root>
  );
}
