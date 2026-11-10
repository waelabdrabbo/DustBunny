import { useEffect, useState } from "react";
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
import Tag, { type TagTone } from "@/components/Tag";

const riskTone: Record<DebloatTweak["risk"], TagTone> = {
  low: "quiet",
  medium: "warning",
  high: "danger",
};

interface Props {
  tweak: DebloatTweak;
  categoryLabel: string;
  desired: boolean;
  pending: boolean;
  expanded: boolean;
  onToggle: () => void;
  onExpand: () => void;
}

export default function DebloatTweakRow({
  tweak,
  categoryLabel,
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
  const detailsId = `debloat-details-${tweak.id}`;
  const [detailsMounted, setDetailsMounted] = useState(expanded);

  useEffect(() => {
    if (expanded) setDetailsMounted(true);
  }, [expanded]);
  return (
    <li
      className={cn(
        "debloat-tweak",
        pending && "is-pending",
        unavailable && "is-unavailable",
        expanded && "is-expanded",
      )}
    >
      <button
        type="button"
        role="switch"
        className={cn("debloat-switch", desired && "is-on")}
        aria-checked={desired}
        aria-label={t("debloat.toggleLabel", { name: tweak.name })}
        disabled={switchDisabled}
        onClick={onToggle}
        title={
          unavailable
            ? (tweak.unavailable_reason ?? t("debloat.unavailable"))
            : enableBlocked
              ? (tweak.enable_blocked_reason ?? t("debloat.enableBlocked"))
              : undefined
        }
      >
        <span aria-hidden="true" />
      </button>
      <div className="debloat-tweak-main">
        <div className="debloat-tweak-head">
          <div className="debloat-tweak-title">
            <strong>{tweak.name}</strong>
            {pending ? (
              <Tag tone="neutral" className="debloat-pending-tag">
                {t("debloat.pending")}
              </Tag>
            ) : null}
            {!tweak.available ? (
              <Tag tone="quiet">{t("debloat.unavailable")}</Tag>
            ) : null}
            {tweak.enabled === false && !tweak.managed ? (
              <Tag tone="quiet">{t("debloat.offBeforeTag")}</Tag>
            ) : null}
          </div>
          <button
            type="button"
            className="debloat-expand"
            aria-expanded={expanded}
            aria-controls={detailsId}
            aria-label={
              expanded
                ? t("debloat.hideDetails", { name: tweak.name })
                : t("debloat.showDetails", { name: tweak.name })
            }
            onClick={onExpand}
          >
            {expanded ? <ChevronDown size={15} /> : <ChevronRight size={15} />}
          </button>
        </div>
        <p className="debloat-tweak-summary">{tweak.summary}</p>
        <div className="debloat-tweak-meta">
          <span className="debloat-category-label">{categoryLabel}</span>
          <Tag tone={riskTone[tweak.risk]}>{t(riskKey[tweak.risk])}</Tag>
          {tweak.preset ? (
            <Tag tone="neutral">
              {t(
                `debloat.preset${tweak.preset.charAt(0).toUpperCase()}${tweak.preset.slice(1)}`,
              )}
            </Tag>
          ) : null}
          {tweak.requires_admin ? (
            <Tag tone="quiet">{t("debloat.adminTag")}</Tag>
          ) : null}
          {tweak.restart !== "none" ? (
            <Tag tone="quiet">{t(restartKey[tweak.restart])}</Tag>
          ) : null}
          <span className="debloat-state-label">
            {localizedState(t, tweak.state_label)}
          </span>
        </div>
        {detailsMounted ? (
          <div
            className="motion-collapse debloat-collapse"
            data-state={expanded ? "open" : "closed"}
            inert={!expanded}
          >
            <div className="motion-collapse-inner">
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
            </div>
          </div>
        ) : null}
      </div>
    </li>
  );
}
