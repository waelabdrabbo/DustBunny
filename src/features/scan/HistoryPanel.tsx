import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { ArrowUpRight, Clock3, GitCompareArrows, Loader2 } from "lucide-react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router-dom";
import { api } from "@/lib/api";
import { formatBytes, formatDate, formatPercent } from "@/lib/format";
import type { SnapshotMeta } from "@/lib/types";

export default function HistoryPanel({
  currentId,
  locale,
}: {
  currentId: string;
  locale: string;
}) {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const history = useQuery({ queryKey: ["history"], queryFn: api.historyList });
  const scans = (history.data ?? []).filter((scan) => scan.scope.roots.length > 0);
  const baselines = scans.filter((scan) => scan.id !== currentId);
  const [baseline, setBaseline] = useState("");
  return (
    <div className="history-panel">
      <div className="history-head">
        <div>
          <h2>{t("history.title")}</h2>
          <p>{t("history.subtitle")}</p>
        </div>
        <div className="history-compare-control">
          {baselines.length > 0 ? (
            <>
              <select
                className="select compact"
                value={baseline}
                onChange={(event) => setBaseline(event.target.value)}
                aria-label={t("history.compareSelect")}
              >
                <option value="">{t("history.compareSelect")}</option>
                {baselines.map((scan) => (
                  <option key={scan.id} value={scan.id}>
                    {formatDate(scan.created_at, locale)} · {formatBytes(scan.totals.allocated, locale)}
                  </option>
                ))}
              </select>
              <button
                type="button"
                className="button subtle small"
                disabled={!baseline}
                onClick={() => navigate(`/compare/${baseline}/${currentId}`)}
              >
                <GitCompareArrows size={14} />
                {t("history.compare")}
              </button>
            </>
          ) : (
            <span className="muted">{t("history.noCompare")}</span>
          )}
        </div>
      </div>
      {history.isLoading ? (
        <div className="inline-loading">
          <Loader2 size={16} className="spin" />
          {t("common.loading")}
        </div>
      ) : null}
      <div className="history-list">
        {scans.map((scan) => (
          <ScanHistoryRow
            key={scan.id}
            scan={scan}
            active={scan.id === currentId}
            locale={locale}
            onOpen={() => navigate(`/scan/${scan.id}`)}
          />
        ))}
        {!history.isLoading && scans.length === 0 ? (
          <div className="empty-panel">
            <Clock3 size={20} />
            <h3>{t("history.empty")}</h3>
            <p>{t("history.emptyBody")}</p>
          </div>
        ) : null}
      </div>
    </div>
  );
}

function ScanHistoryRow({
  scan,
  active,
  locale,
  onOpen,
}: {
  scan: SnapshotMeta;
  active: boolean;
  locale: string;
  onOpen: () => void;
}) {
  const { t } = useTranslation();
  return (
    <button
      type="button"
      className={`history-row ${active ? "is-active" : ""}`}
      onClick={onOpen}
    >
      <span className="history-date">
        <strong>{formatDate(scan.created_at, locale, { month: "short", day: "numeric" })}</strong>
        <small>{formatDate(scan.created_at, locale, { hour: "2-digit", minute: "2-digit" })}</small>
      </span>
      <span className="history-root" dir="auto">
        {scan.roots.map((root) => root.display_path).join(", ") || t("common.unknown")}
        <span className="history-tags">
          {scan.pinned ? <span className="tag">{t("history.pinned")}</span> : null}
          {scan.live.enabled ? <span className="tag live">{t("history.live")}</span> : null}
          {scan.coverage.confidence !== "high" ? (
            <span className="tag warning">{t(`coverage.${scan.coverage.confidence}`)}</span>
          ) : null}
        </span>
      </span>
      <span className="history-figures">
        <strong>{formatBytes(scan.totals.allocated, locale)}</strong>
        <small>{formatPercent(scan.coverage.scope_completeness, locale)}</small>
      </span>
      <ArrowUpRight size={15} className="rtl-flip history-arrow" />
    </button>
  );
}
