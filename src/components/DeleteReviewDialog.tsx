import { useState, type ReactNode } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { useTranslation } from "react-i18next";
import { confirmDestructive } from "@/lib/confirm";
import { formatBytes, formatCount, pluralize } from "@/lib/format";
import { useAppStore } from "@/lib/store";
import type { DeleteMode } from "@/lib/types";
import Button from "./Button";
import DialogActions from "./DialogActions";
import DialogShell from "./DialogShell";
import InlineLoading from "./InlineLoading";
import {
  DeleteModeField,
  ReviewError,
  ReviewLedger,
  ReviewList,
  ReviewPath,
  ReviewRow,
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

export interface DeleteReviewDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title?: string;
  description?: string;
  items: DeleteReviewItem[];
  totalBytes: number;
  warnings?: string[];
  loading?: boolean;
  loadingLabel?: string;
  error?: string | null;
  onRetry?: () => void;
  executing?: boolean;
  initialMode?: DeleteMode;
  onExecute: (mode: DeleteMode) => void;
  executeLabel?: (mode: DeleteMode, formattedSize: string) => string;
  header?: ReactNode;
}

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
  totalBytes,
  warnings = [],
  loading = false,
  loadingLabel,
  error = null,
  onRetry,
  executing = false,
  initialMode,
  onExecute,
  executeLabel,
  header,
}: DeleteReviewDialogProps) {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const defaultDeleteMode = useAppStore((state) => state.deleteMode);
  const [pickedMode, setPickedMode] = useState<DeleteMode | null>(null);
  const mode = pickedMode ?? initialMode ?? defaultDeleteMode;

  const handleOpenChange = (next: boolean) => {
    if (!next && executing) return;
    if (!next) setPickedMode(null);
    onOpenChange(next);
  };

  const formattedSize = formatBytes(totalBytes, locale);
  const commitLabel = executeLabel
    ? executeLabel(mode, formattedSize)
    : mode === "permanent"
      ? t("cleanup.executeDelete", { size: formattedSize })
      : t("cleanup.executeTrash", { size: formattedSize });

  const requestExecute = async () => {
    if (executing || loading || items.length === 0) return;
    if (mode === "permanent") {
      const returnFocus =
        document.activeElement instanceof HTMLElement
          ? document.activeElement
          : null;
      const confirmed = await confirmDestructive({
        title: t("cleanup.confirmPermanentTitle"),
        message: t("cleanup.confirmPermanentBody", {
          count: items.length,
          size: formattedSize,
        }),
        okLabel: t("cleanup.deletePermanently"),
        cancelLabel: t("common.cancel"),
        tone: "danger",
        returnFocus,
      });
      if (!confirmed) return;
    }
    setPickedMode(null);
    onExecute(mode);
  };

  return (
    <Dialog.Root open={open} onOpenChange={handleOpenChange}>
      <DialogShell
        title={title ?? t("cleanup.review")}
        description={description ?? t("cleanup.reviewSubtitle")}
        className="cleanup-dialog"
      >
        {loading ? (
          <InlineLoading label={loadingLabel ?? t("cleanup.preflight")} />
        ) : (
          <>
            <div className="dialog-body">
              {header}
              {error && onRetry ? (
                <ReviewError
                  message={t("errors.generic")}
                  detail={error}
                  onRetry={onRetry}
                />
              ) : (
                <>
                  <ReviewLedger>
                    {t(
                      pluralize(
                        items.length,
                        "cleanup.ledgerOne",
                        "cleanup.ledgerMany",
                      ),
                      {
                        count: formatCount(items.length, locale),
                        size: formattedSize,
                        mode:
                          mode === "permanent"
                            ? t("cleanup.deletePermanently")
                            : t("cleanup.moveToTrash"),
                      },
                    )}
                  </ReviewLedger>
                  <ReviewList>
                    {items.map((item) => (
                      <ReviewRow
                        key={item.key}
                        safety={item.safety ?? "review"}
                        path={
                          <ReviewPath path={item.path} display={item.display} />
                        }
                        tag={item.tag}
                        size={item.size}
                      />
                    ))}
                  </ReviewList>
                  {warnings.map((warning) => (
                    <ReviewWarning key={warning}>{warning}</ReviewWarning>
                  ))}
                  <DeleteModeField value={mode} onChange={setPickedMode} />
                  {error ? (
                    <p className="form-error" role="alert">
                      {error}
                    </p>
                  ) : null}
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
                  executing || items.length === 0 || Boolean(error && onRetry)
                }
                loading={executing}
                onClick={() => void requestExecute()}
              >
                {commitLabel}
              </Button>
            </DialogActions>
          </>
        )}
      </DialogShell>
    </Dialog.Root>
  );
}
