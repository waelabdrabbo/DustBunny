import { memo, type MouseEvent } from "react";
import {
  ChevronDown,
  ChevronRight,
  RotateCcw,
  ShieldAlert,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { cn } from "@/lib/format";
import { localizedState, restartKey, riskKey } from "@/lib/debloat";
import type { DebloatTweak } from "@/lib/types";
import Collapse from "@/components/Collapse";
import IconButton from "@/components/IconButton";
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
  const unavailable = !tweak.available || tweak.enabled === null;
  const enableBlocked = tweak.enabled === false && !tweak.can_enable;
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
          <button
            type="button"
            role="switch"
            className={cn("debloat-switch", desired && "is-on")}
            aria-checked={desired}
            aria-label={t("debloat.toggleLabel", { name: tweak.name })}
            disabled={switchDisabled}
            onClick={onToggle}
          >
            <span aria-hidden="true" />
          </button>
        </span>
      </Tooltip>
      <div className="debloat-tweak-main">
        <div className="debloat-tweak-surface" onClick={onBodyClick}>
          <div className="debloat-tweak-head">
            <div className="debloat-tweak-title">
              <strong>{tweak.name}</strong>
              {pending ? (
                <Tag tone="neutral" className="debloat-pending-tag">
                  {t("debloat.pending")}
                </Tag>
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
              {tweak.enabled === false && !tweak.managed ? (
                <Tag tone="quiet">{t("debloat.offBeforeTag")}</Tag>
              ) : null}
            </div>
            <div className="debloat-tweak-end">
              {showCategory ? (
                <span className="debloat-tweak-cat">{categoryLabel}</span>
              ) : null}
              <span className="debloat-state-label">
                {localizedState(t, tweak.state_label)}
              </span>
              <IconButton
                type="button"
                className="borderless"
                size="sm"
                aria-expanded={expanded}
                aria-controls={detailsId}
                label={
                  expanded
                    ? t("debloat.hideDetails", { name: tweak.name })
                    : t("debloat.showDetails", { name: tweak.name })
                }
                onClick={onExpand}
              >
                {expanded ? (
                  <ChevronDown size={15} />
                ) : (
                  <ChevronRight size={15} />
                )}
              </IconButton>
            </div>
          </div>
          <p className="debloat-tweak-summary">{tweak.summary}</p>
        </div>
        <Collapse open={expanded} className="debloat-collapse">
          <div className="debloat-details" id={detailsId}>
            <p>{tweak.description}</p>
            <dl className="debloat-detail-grid">
              <div>
                <dt>{t("debloat.benefit")}</dt>
                <dd>{tweak.benefit}</dd>
              </div>
              <div>
                <dt>{t("debloat.sideEffect")}</dt>
                <dd>{tweak.side_effect}</dd>
              </div>
            </dl>
            {detailFacts ? (
              <p className="debloat-tweak-facts">{detailFacts}</p>
            ) : null}
            {tweak.partial ? (
              <p className="debloat-note">
                <ShieldAlert size={14} aria-hidden="true" />
                {t("debloat.partialNote")}
              </p>
            ) : null}
            {!tweak.available && tweak.unavailable_reason ? (
              <p className="debloat-note warn">
                <ShieldAlert size={14} aria-hidden="true" />
                {tweak.unavailable_reason}
              </p>
            ) : null}
            {enableBlocked && tweak.enable_blocked_reason ? (
              <p className="debloat-note warn">
                <ShieldAlert size={14} aria-hidden="true" />
                {tweak.enable_blocked_reason}
              </p>
            ) : null}
            {tweak.managed ? (
              <p className="debloat-note">
                <RotateCcw size={14} aria-hidden="true" />
                {t("debloat.managedNote")}
              </p>
            ) : null}
          </div>
        </Collapse>
      </div>
    </li>
  );
});

export default DebloatTweakRow;
