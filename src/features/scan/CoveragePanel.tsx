import { useQuery } from "@tanstack/react-query";
import { AlertTriangle, CheckCircle2, HardDrive, Loader2, ShieldAlert } from "lucide-react";
import { useTranslation } from "react-i18next";
import { api } from "@/lib/api";
import { formatBytes, formatDuration, formatPercent } from "@/lib/format";
import type { Confidence } from "@/lib/types";

export default function CoveragePanel({
  scanId,
  locale,
  scanning,
}: {
  scanId: string;
  locale: string;
  scanning: boolean;
}) {
  const { t } = useTranslation();
  const coverage = useQuery({
    queryKey: ["coverage", scanId],
    queryFn: () => api.coverage(scanId),
    enabled: !scanning,
    retry: 0,
  });

  if (scanning || coverage.isLoading) {
    return (
      <div className="tab-placeholder">
        <Loader2 size={18} className="spin" />
        <span>{t("coverage.unavailable")}</span>
      </div>
    );
  }
  if (coverage.isError || !coverage.data) {
    return (
      <div className="tab-placeholder danger">
        <ShieldAlert size={18} />
        <span>{t("errors.coverage")}</span>
        <button type="button" className="button subtle small" onClick={() => coverage.refetch()}>
          {t("common.retry")}
        </button>
      </div>
    );
  }

  const report = coverage.data;
  const confidenceLabel = t(`coverage.${report.confidence}`);
  const confidenceCopy = t(`coverage.confidence${capitalize(report.confidence)}`);
  const issues = report.issues;
  const showVolume = report.volume_coverage !== null;

  return (
    <div className="coverage-panel">
      <div className="coverage-top">
        <div
          className={`coverage-gauge confidence-${report.confidence}`}
          style={{ "--value": `${Math.max(2, report.scope_completeness * 100)}%` } as React.CSSProperties}
          aria-label={`${t("coverage.scopeCompleteness")} ${formatPercent(report.scope_completeness, locale)}`}
        >
          <div className="coverage-gauge-inner">
            <strong>{formatPercent(report.scope_completeness, locale)}</strong>
            <span>{t("coverage.scopeCompleteness")}</span>
          </div>
        </div>
        <div className="coverage-summary">
          <div className="confidence-line">
            <span className={`confidence-pill ${report.confidence}`}>
              <ConfidenceIcon confidence={report.confidence} />
              {confidenceLabel}
            </span>
            <span className="muted">{report.canceled ? t("scan.canceled") : t("scan.complete")}</span>
          </div>
          <h2>{t("coverage.title")}</h2>
          <p>{confidenceCopy}</p>
          <div className="coverage-facts">
            <div>
              <span>{t("coverage.bytes")}</span>
              <strong>{formatBytes(report.bytes.allocated, locale)}</strong>
            </div>
            <div>
              <span>{t("coverage.volumeCoverage")}</span>
              <strong>{showVolume ? formatPercent(report.volume_coverage ?? 0, locale) : "—"}</strong>
            </div>
            <div>
              <span>{t("coverage.duration")}</span>
              <strong>{formatDuration(report.duration_ms)}</strong>
            </div>
            <div>
              <span>{t("coverage.issues")}</span>
              <strong>{report.issue_count}</strong>
            </div>
          </div>
        </div>
      </div>

      <div className="coverage-columns">
        <section className="coverage-card">
          <div className="section-heading compact">
            <h3>{t("coverage.counts")}</h3>
          </div>
          <dl className="coverage-counts">
            <Count label={t("coverage.dirsVisited")} value={report.counts.dirs_visited} locale={locale} />
            <Count label={t("coverage.files")} value={report.counts.files} locale={locale} />
            <Count label={t("coverage.denied")} value={report.counts.dirs_denied} locale={locale} />
            <Count label={t("coverage.errors")} value={report.counts.errors} locale={locale} />
            <Count label={t("coverage.symlinks")} value={report.counts.symlinks} locale={locale} />
            <Count label={t("coverage.hardlinks")} value={report.counts.hardlinks} locale={locale} />
            <Count label={t("coverage.placeholders")} value={report.counts.placeholders} locale={locale} />
            <Count label={t("coverage.excluded")} value={report.counts.excluded_entries} locale={locale} />
            <Count label={t("coverage.mounts")} value={report.counts.skipped_mounts} locale={locale} />
          </dl>
          <div className="volume-note">
            <HardDrive size={14} />
            <span>
              {report.volumes.map((volume) => `${volume.name || volume.mount} · ${formatBytes(volume.used_bytes, locale)} / ${formatBytes(volume.total_bytes, locale)}`).join(" · ") || "—"}
            </span>
          </div>
        </section>

        <section className="coverage-card">
          <div className="section-heading compact">
            <h3>{t("coverage.advice")}</h3>
          </div>
          <ul className="advice-list">
            {report.counts.dirs_denied > 0 ? <li>{t("coverage.adviceFda")}</li> : null}
            {report.counts.errors > 0 ? <li>{t("coverage.advicePermissions")}</li> : null}
            {report.counts.skipped_mounts > 0 ? <li>{t("coverage.adviceMounts")}</li> : null}
            {report.canceled ? <li>{t("coverage.adviceCanceled")}</li> : null}
            {report.counts.dirs_denied === 0 &&
            report.counts.errors === 0 &&
            report.counts.skipped_mounts === 0 &&
            !report.canceled ? (
              <li className="good">
                <CheckCircle2 size={15} /> {t("coverage.noIssues")}
              </li>
            ) : null}
          </ul>
        </section>
      </div>

      <section className="coverage-card issues-card">
        <div className="section-heading compact">
          <h3>{t("coverage.issues")}</h3>
          <span className="section-count">
            {t("coverage.showingIssues", { shown: issues.length, total: report.issue_count })}
          </span>
        </div>
        {issues.length === 0 ? (
          <div className="empty-inline">{t("coverage.noIssues")}</div>
        ) : (
          <div className="issue-list">
            {issues.slice(0, 100).map((issue) => (
              <div className="issue-row" key={`${issue.path_b64}-${issue.kind}`}>
                <AlertTriangle size={14} className={`issue-icon ${issue.kind}`} />
                <span className="issue-kind">{issue.kind.replaceAll("_", " ")}</span>
                <span className="issue-path" dir="ltr" title={issue.display_path}>
                  {issue.display_path}
                </span>
                {issue.message ? <span className="issue-message">{issue.message}</span> : null}
              </div>
            ))}
          </div>
        )}
      </section>
    </div>
  );
}

function capitalize(value: Confidence): string {
  return value.charAt(0).toUpperCase() + value.slice(1);
}

function ConfidenceIcon({ confidence }: { confidence: Confidence }) {
  if (confidence === "high") return <CheckCircle2 size={13} />;
  if (confidence === "low") return <ShieldAlert size={13} />;
  return <AlertTriangle size={13} />;
}

function Count({ label, value, locale }: { label: string; value: number; locale: string }) {
  return (
    <div>
      <dt>{label}</dt>
      <dd>{new Intl.NumberFormat(locale).format(value)}</dd>
    </div>
  );
}
