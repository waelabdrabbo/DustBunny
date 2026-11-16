import * as Dialog from "@radix-ui/react-dialog";
import { AlertTriangle, Check, X } from "lucide-react";
import { useTranslation } from "react-i18next";
import { useReturnFocus } from "@/lib/useReturnFocus";
import { cn } from "@/lib/format";
import {
  itemStatusKey,
  localizedState,
  restartKey,
  riskKey,
} from "@/lib/debloat";
import type { DebloatHistoryRecord, DebloatPlan } from "@/lib/types";
import Button from "@/components/Button";
import DialogHeader from "@/components/DialogHeader";
import IconButton from "@/components/IconButton";
import Tag, { type TagTone } from "@/components/Tag";

const riskTone: Record<string, TagTone> = {
  low: "quiet",
  medium: "warning",
  high: "danger",
};

interface Props {
  open: boolean;
  plan: DebloatPlan | null;
  preview: DebloatHistoryRecord | null;
  consent: boolean;
  busy: boolean;
  error: string | null;
  onConsentChange: (value: boolean) => void;
  onClose: () => void;
  onApply: (dryRun: boolean) => void;
}

export default function DebloatReviewDialog({
  open,
  plan,
  preview,
  consent,
  busy,
  error,
  onConsentChange,
  onClose,
  onApply,
}: Props) {
  const { t } = useTranslation();
  const returnFocus = useReturnFocus();
  const canApply = Boolean(
    plan && plan.changes.length > 0 && (!plan.requires_consent || consent),
  );
  return (
    <Dialog.Root
      open={open}
      onOpenChange={(next) => {
        if (!next && !busy) onClose();
      }}
    >
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content
          className="dialog-content debloat-review-dialog"
          {...returnFocus}
        >
          <DialogHeader
            title={t("debloat.reviewTitle")}
            description={t("debloat.reviewSubtitle", {
              os: plan?.os_name ?? "",
            })}
            actions={
              <Dialog.Close asChild>
                <IconButton
                  label={t("common.close")}
                  disabled={busy}
                  onClick={onClose}
                >
                  <X size={15} />
                </IconButton>
              </Dialog.Close>
            }
          />
          {plan ? (
            <div className="debloat-review-body">
              <dl className="debloat-review-facts">
                <div>
                  <dt>
                    {plan.changes.length === 1
                      ? t("debloat.reviewChangeOne", {
                          count: plan.changes.length,
                        })
                      : t("debloat.reviewChanges", {
                          count: plan.changes.length,
                        })}
                  </dt>
                  <dd>{t("debloat.reviewChangesHint")}</dd>
                </div>
                <div>
                  <dt>
                    {t("debloat.reviewSkipped", { count: plan.skipped.length })}
                  </dt>
                  <dd>{t("debloat.reviewSkippedHint")}</dd>
                </div>
                <div>
                  <dt>{t("debloat.reviewAccess")}</dt>
                  <dd>
                    {plan.requires_admin
                      ? t("debloat.reviewAdminNeeded")
                      : t("debloat.reviewAdminNotNeeded")}
                  </dd>
                </div>
                <div>
                  <dt>{t("debloat.reviewRestart")}</dt>
                  <dd>{t(restartKey[plan.restart])}</dd>
                </div>
              </dl>

              {plan.warnings.length > 0 ? (
                <ul className="debloat-review-warnings" role="list">
                  {plan.warnings.map((warning) => (
                    <li key={warning}>
                      <AlertTriangle size={14} aria-hidden="true" />
                      <span>{warning}</span>
                    </li>
                  ))}
                </ul>
              ) : null}

              {plan.changes.length === 0 ? (
                <p className="debloat-review-empty">
                  {t("debloat.noChangesBody")}
                </p>
              ) : (
                <ul
                  className="debloat-review-list"
                  aria-label={t("debloat.reviewListLabel")}
                >
                  {plan.changes.map((change) => (
                    <li key={change.tweak.id} className="debloat-review-item">
                      <div className="debloat-review-item-head">
                        <strong>{change.tweak.name}</strong>
                        <Tag tone={riskTone[change.tweak.risk] ?? "neutral"}>
                          {t(riskKey[change.tweak.risk])}
                        </Tag>
                      </div>
                      <p className="debloat-review-change">
                        <span>{localizedState(t, change.before_label)}</span>
                        <span aria-hidden="true">→</span>
                        <span>{localizedState(t, change.after_label)}</span>
                      </p>
                      <p className="debloat-review-side">
                        {change.tweak.side_effect}
                      </p>
                    </li>
                  ))}
                </ul>
              )}

              {plan.skipped.length > 0 ? (
                <details className="debloat-review-skipped">
                  <summary>
                    {t("debloat.reviewSkippedTitle", {
                      count: plan.skipped.length,
                    })}
                  </summary>
                  <ul>
                    {plan.skipped.map((item) => (
                      <li key={item.tweak.id}>
                        <strong>{item.tweak.name}</strong>
                        <span>{item.blocked_reason}</span>
                      </li>
                    ))}
                  </ul>
                </details>
              ) : null}

              {plan.requires_consent ? (
                <label className="debloat-consent">
                  <input
                    type="checkbox"
                    checked={consent}
                    disabled={busy}
                    onChange={(event) => onConsentChange(event.target.checked)}
                  />
                  <span>
                    <strong>{t("debloat.consentTitle")}</strong>
                    <span>{t("debloat.consentBody")}</span>
                  </span>
                </label>
              ) : null}

              {preview ? (
                <div className="debloat-preview-result" role="status">
                  <p className="debloat-preview-title">
                    <Check size={14} aria-hidden="true" />
                    {t("debloat.previewTitle")}
                  </p>
                  <ul>
                    {preview.items.map((item) => (
                      <li
                        key={item.tweak_id}
                        className={cn(`is-${item.status}`)}
                      >
                        <span>{item.name}</span>
                        <span>{t(itemStatusKey(item.status))}</span>
                      </li>
                    ))}
                  </ul>
                  <p className="debloat-preview-note">
                    {t("debloat.previewNote")}
                  </p>
                </div>
              ) : null}

              {error ? (
                <p className="form-error" role="alert">
                  {error}
                </p>
              ) : null}
            </div>
          ) : null}
          <div className="dialog-actions debloat-review-actions">
            <Button
              type="button"
              variant="ghost"
              disabled={busy}
              onClick={onClose}
            >
              {t("common.cancel")}
            </Button>
            <Button
              type="button"
              variant="subtle"
              disabled={busy || !plan || plan.changes.length === 0}
              onClick={() => onApply(true)}
            >
              {t("debloat.previewOnly")}
            </Button>
            <Button
              type="button"
              variant={plan?.requires_consent ? "danger" : "primary"}
              disabled={!canApply || busy}
              loading={busy}
              icon={<Check size={14} />}
              onClick={() => onApply(false)}
            >
              {busy ? t("debloat.applying") : t("debloat.applyChanges")}
            </Button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
