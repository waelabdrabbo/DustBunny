import { memo, type MouseEvent } from "react";
import {
  ArrowCounterClockwiseIcon,
  ShieldWarningIcon,
} from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { cn } from "@/lib/format";
import {
  isTweakApplied,
  localizedState,
  localizedTweakCopy,
  restartKey,
  riskKey,
} from "@/lib/debloat";
import type { DebloatTweak } from "@/lib/types";
import Collapse from "@/components/Collapse";
import { DisclosureChevron } from "@/components/Disclosure";
import IconButton from "@/components/IconButton";
import Notice from "@/components/Notice";
import StatList from "@/components/StatList";
import Switch from "@/components/Switch";
import Tag, { type TagTone } from "@/components/Tag";
import Tooltip from "@/components/Tooltip";

const riskTone: Record<DebloatTweak["risk"], TagTone> = {
  low: "quiet",
  medium: "warning",
  high: "danger",
};

interface Props {
  tweak: DebloatTweak;
  categoryLabel: string;
  showCategory?: boolean;
  inUnavailableGroup?: boolean;
  desired: boolean;
  pending: boolean;
  expanded: boolean;
  onToggle: () => void;
  onExpand: () => void;
}

const DebloatTweakRow = memo(function DebloatTweakRow({
  tweak,
  categoryLabel,
  showCategory = false,
  inUnavailableGroup = false,
  desired,
  pending,
  expanded,
  onToggle,
  onExpand,
}: Props) {
  const { t } = useTranslation();
  const copy = localizedTweakCopy(t, tweak);
  const unavailable = !tweak.available || tweak.enabled === null;
  const enableBlocked = tweak.apply_enables
    ? tweak.enabled === true && !tweak.can_disable
    : tweak.enabled === false && !tweak.can_enable;
  const switchDisabled = unavailable || enableBlocked;
  const switchHint = unavailable
    ? (tweak.unavailable_reason ?? t("debloat.unavailable"))
    : enableBlocked
      ? (tweak.enable_blocked_reason ?? t("debloat.enableBlocked"))
      : undefined;
  const detailsId = `debloat-details-${tweak.id}`;

  const onBodyClick = (event: MouseEvent<HTMLDivElement>) => {
    const target = event.target as HTMLElement | null;
    if (target?.closest("button, a, input")) return;
    onExpand();
  };

  const detailFacts = [
    tweak.risk === "low" ? t(riskKey[tweak.risk]) : null,
    tweak.preset
      ? t(
          `debloat.preset${tweak.preset.charAt(0).toUpperCase()}${tweak.preset.slice(1)}`,
        )
      : null,
  ]
    .filter(Boolean)
    .join(" · ");

  const currentState = localizedState(t, tweak.state_label);
  const desiredState = desired
    ? t("debloat.state.enabled")
    : t("debloat.state.disabled");

  return (
    <li
      className={cn(
        "debloat-tweak",
        pending && "is-pending",
        unavailable && "is-unavailable",
        expanded && "is-expanded",
      )}
    >
      <Tooltip hint={switchHint} side="left">
        <span className="debloat-switch-slot">
          <Switch
            checked={desired}
            aria-label={t("debloat.toggleLabel", { name: copy.name })}
            disabled={switchDisabled}
            onCheckedChange={onToggle}
          />
        </span>
      </Tooltip>
      <div className="debloat-tweak-main">
        <div className="debloat-tweak-surface" onClick={onBodyClick}>
          <div className="debloat-tweak-head">
            <div className="debloat-tweak-title">
              <strong>{copy.name}</strong>
              {pending ? (
                <Tag tone="neutral" className="debloat-pending-tag">
                  {t("debloat.pending")} · {currentState} → {desiredState}
                </Tag>
              ) : !unavailable && currentState ? (
                <Tag tone="quiet">{currentState}</Tag>
              ) : null}
              {tweak.drifted ? (
                <Tag tone="warning">{t("debloat.driftedTag")}</Tag>
              ) : null}
              {tweak.risk !== "low" ? (
                <Tag tone={riskTone[tweak.risk]}>{t(riskKey[tweak.risk])}</Tag>
              ) : null}
              {tweak.requires_admin ? (
                <Tag tone="quiet">{t("debloat.adminTag")}</Tag>
              ) : null}
              {tweak.restart !== "none" ? (
                <Tag tone="quiet">{t(restartKey[tweak.restart])}</Tag>
              ) : null}
              {!tweak.available && !inUnavailableGroup ? (
                <Tag tone="quiet">{t("debloat.unavailable")}</Tag>
              ) : null}
              {isTweakApplied(tweak) && !tweak.managed ? (
                <Tag tone="quiet">{t("debloat.offBeforeTag")}</Tag>
              ) : null}
            </div>
            <div className="debloat-tweak-end">
              {showCategory ? (
                <span className="debloat-tweak-cat">{categoryLabel}</span>
              ) : null}
              <IconButton
                type="button"
                className="borderless"
                size="sm"
                aria-expanded={expanded}
                aria-controls={detailsId}
                label={
                  expanded
                    ? t("debloat.hideDetails", { name: copy.name })
                    : t("debloat.showDetails", { name: copy.name })
                }
                onClick={onExpand}
              >
                <DisclosureChevron open={expanded} placement="trailing" />
              </IconButton>
            </div>
          </div>
          <p className="debloat-tweak-summary">{copy.summary}</p>
        </div>
        <Collapse open={expanded} className="debloat-collapse">
          <div className="debloat-details" id={detailsId}>
            <p>{copy.description}</p>
            <StatList
              className="debloat-detail-grid"
              items={[
                { label: t("debloat.benefit"), value: copy.benefit },
                { label: t("debloat.sideEffect"), value: copy.side_effect },
              ]}
            />
            {tweak.targets && tweak.targets.length > 0 ? (
              <div className="debloat-targets">
                <span className="field-label">{t("debloat.targetsLabel")}</span>
                <ul className="debloat-target-list">
                  {tweak.targets.map((target) => (
                    <li key={target}>
                      <code dir="ltr">{target}</code>
                    </li>
                  ))}
                </ul>
              </div>
            ) : null}
            {detailFacts ? (
              <p className="debloat-tweak-facts">{detailFacts}</p>
            ) : null}
            {tweak.partial ? (
              <Notice
                variant="note"
                icon={ShieldWarningIcon}
                className="debloat-note"
              >
                {t("debloat.partialNote")}
              </Notice>
            ) : null}
            {!tweak.available && tweak.unavailable_reason ? (
              <Notice
                variant="note"
                tone="warning"
                icon={ShieldWarningIcon}
                className="debloat-note warn"
              >
                {tweak.unavailable_reason}
              </Notice>
            ) : null}
            {enableBlocked && tweak.enable_blocked_reason ? (
              <Notice
                variant="note"
                tone="warning"
                icon={ShieldWarningIcon}
                className="debloat-note warn"
              >
                {tweak.enable_blocked_reason}
              </Notice>
            ) : null}
            {tweak.managed ? (
              <Notice
                variant="note"
                icon={ArrowCounterClockwiseIcon}
                className="debloat-note"
              >
                {t("debloat.managedNote")}
              </Notice>
            ) : null}
          </div>
        </Collapse>
      </div>
    </li>
  );
});

export default DebloatTweakRow;
