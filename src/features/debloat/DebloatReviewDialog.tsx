import * as Dialog from "@radix-ui/react-dialog";
import { CheckIcon, WarningIcon } from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { useReturnFocus } from "@/lib/useReturnFocus";
import { localizedState, restartKey, riskKey } from "@/lib/debloat";
import type { DebloatPlan } from "@/lib/types";
import Button from "@/components/Button";
import Checkbox from "@/components/Checkbox";
import DialogHeader from "@/components/DialogHeader";
import DialogCloseButton from "@/components/DialogCloseButton";
import Tag, { type TagTone } from "@/components/Tag";

const riskTone: Record<string, TagTone> = {
  low: "quiet",
  medium: "warning",
  high: "danger",
};

interface Props {
  open: boolean;
  plan: DebloatPlan | null;
  consent: boolean;
  busy: boolean;
  error: string | null;
  onConsentChange: (value: boolean) => void;
  onClose: () => void;
  onApply: () => void;
}

export default function DebloatReviewDialog({
  open,
  plan,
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
            title={t("debloat.review")}
            description={t("debloat.reviewSubtitle", {
              os: plan?.os_name ?? "",
            })}
            actions={<DialogCloseButton />}
          />
          {plan ? (
            <div className="debloat-review-body dialog-body">
              <dl className="debloat-review-facts">
                <div>
                  <dt>
                    {t("debloat.changeCount", {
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
                      <WarningIcon size={14} aria-hidden="true" />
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
                  <Checkbox
                    tone="warning"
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
              variant="primary"
              disabled={!canApply || busy}
              loading={busy}
              icon={<CheckIcon size={14} />}
              onClick={onApply}
            >
              {busy ? t("debloat.applying") : t("debloat.applyChanges")}
            </Button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
