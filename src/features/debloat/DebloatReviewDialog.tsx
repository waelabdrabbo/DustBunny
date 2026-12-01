import { useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { useTranslation } from "react-i18next";
import {
  categoryLabelKey,
  groupByCategory,
  localizedState,
  localizedTweakCopy,
  restartKey,
  riskKey,
} from "@/lib/debloat";
import { useHeldValue } from "@/lib/useHeldValue";
import type {
  DebloatHistoryRecord,
  DebloatPlan,
  DebloatProgressEvent,
} from "@/lib/types";
import Button from "@/components/Button";
import Checkbox from "@/components/Checkbox";
import Collapse from "@/components/Collapse";
import { DisclosureChevron } from "@/components/Disclosure";
import { ReviewWarning } from "@/components/Review";
import StatList from "@/components/StatList";
import Tag, { type TagTone } from "@/components/Tag";
import DialogShell from "@/components/DialogShell";
import DialogActions from "@/components/DialogActions";
import DebloatProgress from "./DebloatProgress";

const riskTone: Record<string, TagTone> = {
  medium: "warning",
  high: "danger",
};

interface Props {
  open: boolean;
  plan: DebloatPlan | null;
  consent: boolean;
  createRestorePoint?: boolean;
  busy: boolean;
  /** The step the running apply reports; nothing shows until the first one. */
  progress?: DebloatProgressEvent | null;
  dryRunBusy?: boolean;
  dryRunResult?: DebloatHistoryRecord | null;
  error: string | null;
  onConsentChange: (value: boolean) => void;
  onCreateRestorePointChange?: (value: boolean) => void;
  onClose: () => void;
  onDryRun?: () => void;
  onApply: () => void;
}

export default function DebloatReviewDialog({
  open,
  plan,
  consent,
  createRestorePoint = false,
  busy,
  progress = null,
  dryRunBusy = false,
  dryRunResult = null,
  error,
  onConsentChange,
  onCreateRestorePointChange,
  onClose,
  onDryRun,
  onApply,
}: Props) {
  const { t } = useTranslation();
  const [skippedOpen, setSkippedOpen] = useState(false);
  const shownPlan = useHeldValue(open, plan);
  const changeGroups = shownPlan
    ? groupByCategory(shownPlan.changes, (change) => change.tweak.category)
    : [];
  const canApply = Boolean(
    plan && plan.changes.length > 0 && (!plan.requires_consent || consent),
  );
  return (
    <Dialog.Root
      open={open}
      onOpenChange={(next) => {
        if (!next && !busy && !dryRunBusy) onClose();
      }}
    >
      <DialogShell
        title={t("debloat.review")}
        description={t("debloat.reviewSubtitle", {
          os: shownPlan?.os_name ?? "",
        })}
        className="debloat-review-dialog"
        busy={busy || dryRunBusy}
      >
        {shownPlan ? (
          <div className="debloat-review-body dialog-body">
            <StatList
              className="debloat-review-facts"
              items={[
                {
                  label: t("debloat.changeCount", {
                    count: shownPlan.changes.length,
                  }),
                  value: t("debloat.reviewChangesHint"),
                },
                {
                  label: t("debloat.reviewSkipped", {
                    count: shownPlan.skipped.length,
                  }),
                  value: t("debloat.reviewSkippedHint"),
                },
                {
                  label: t("debloat.reviewAccess"),
                  value: shownPlan.requires_admin
                    ? t("debloat.reviewAdminNeeded")
                    : t("debloat.reviewAdminNotNeeded"),
                },
                {
                  label: t("debloat.reviewRestart"),
                  value: t(restartKey[shownPlan.restart]),
                },
              ]}
            />

            {shownPlan.warnings.length > 0 ? (
              <div className="debloat-review-warnings">
                {shownPlan.warnings.map((warning) => (
                  <ReviewWarning key={warning}>{warning}</ReviewWarning>
                ))}
              </div>
            ) : null}

            {shownPlan.changes.length === 0 ? (
              <p className="debloat-review-empty">
                {t("debloat.noChangesBody")}
              </p>
            ) : (
              <div className="debloat-review-groups">
                {changeGroups.map((group) => {
                  const label = t(categoryLabelKey(group.category));
                  return (
                    <section
                      key={group.category}
                      className="debloat-review-group"
                      aria-label={label}
                    >
                      <h3 className="debloat-review-group-title">{label}</h3>
                      <ul className="debloat-review-list">
                        {group.items.map((change) => {
                          const copy = localizedTweakCopy(t, change.tweak);
                          return (
                            <li
                              key={change.tweak.id}
                              className="debloat-review-item"
                            >
                              <div className="debloat-review-item-head">
                                <strong>{copy.name}</strong>
                                {change.tweak.risk !== "low" ? (
                                  <Tag
                                    tone={
                                      riskTone[change.tweak.risk] ?? "neutral"
                                    }
                                  >
                                    {t(riskKey[change.tweak.risk])}
                                  </Tag>
                                ) : null}
                              </div>
                              <p className="debloat-review-change">
                                <span>
                                  {localizedState(t, change.before_label)}
                                </span>
                                <span aria-hidden="true">→</span>
                                <span>
                                  {localizedState(t, change.after_label)}
                                </span>
                              </p>
                              <p className="debloat-review-side">
                                {copy.side_effect}
                              </p>
                              {change.tweak.targets &&
                              change.tweak.targets.length > 0 ? (
                                <ul className="debloat-target-list">
                                  {change.tweak.targets.map((target) => (
                                    <li key={target}>
                                      <code dir="ltr">{target}</code>
                                    </li>
                                  ))}
                                </ul>
                              ) : null}
                            </li>
                          );
                        })}
                      </ul>
                    </section>
                  );
                })}
              </div>
            )}

            {dryRunResult ? (
              <div className="debloat-dry-run-result" role="status">
                <strong>{t("debloat.dryRunSummaryTitle")}</strong>
                <ul>
                  {dryRunResult.items.map((item) => (
                    <li key={item.tweak_id}>
                      <span>{item.name}</span>
                      <code dir="ltr">{item.message || item.status}</code>
                    </li>
                  ))}
                </ul>
              </div>
            ) : null}

            {shownPlan.skipped.length > 0 ? (
              <div className="debloat-review-skipped">
                <button
                  type="button"
                  className="debloat-review-skipped-toggle"
                  aria-expanded={skippedOpen}
                  onClick={() => setSkippedOpen((current) => !current)}
                >
                  <DisclosureChevron
                    open={skippedOpen}
                    placement="leading"
                    size={13}
                  />
                  <span>
                    {t("debloat.reviewSkippedTitle", {
                      count: shownPlan.skipped.length,
                    })}
                  </span>
                </button>
                <Collapse open={skippedOpen}>
                  <ul>
                    {shownPlan.skipped.map((item) => (
                      <li key={item.tweak.id}>
                        <strong>{item.tweak.name}</strong>
                        <span>{item.blocked_reason}</span>
                      </li>
                    ))}
                  </ul>
                </Collapse>
              </div>
            ) : null}

            {shownPlan.platform === "windows" &&
            shownPlan.changes.length > 0 &&
            onCreateRestorePointChange ? (
              <label className="debloat-consent">
                <Checkbox
                  checked={createRestorePoint}
                  disabled={busy}
                  onChange={(event) =>
                    onCreateRestorePointChange(event.target.checked)
                  }
                />
                <span>
                  <strong>{t("debloat.restorePointTitle")}</strong>
                  <span>{t("debloat.restorePointBody")}</span>
                </span>
              </label>
            ) : null}

            {shownPlan.requires_consent ? (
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
        <DialogActions className="debloat-review-actions">
          {busy && progress ? <DebloatProgress progress={progress} /> : null}
          <Button
            type="button"
            variant="ghost"
            disabled={busy || dryRunBusy}
            onClick={onClose}
          >
            {t("common.cancel")}
          </Button>
          {onDryRun && shownPlan && shownPlan.changes.length > 0 ? (
            <Button
              type="button"
              variant="ghost"
              disabled={busy || dryRunBusy}
              loading={dryRunBusy}
              onClick={onDryRun}
            >
              {t("debloat.dryRunAction")}
            </Button>
          ) : null}
          <Button
            type="button"
            variant="primary"
            disabled={!canApply || busy || dryRunBusy}
            loading={busy}
            onClick={onApply}
          >
            {busy ? t("debloat.applying") : t("debloat.applyChanges")}
          </Button>
        </DialogActions>
      </DialogShell>
    </Dialog.Root>
  );
}
