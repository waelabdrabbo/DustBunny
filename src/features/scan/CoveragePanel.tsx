import { useQuery } from "@tanstack/react-query";
import {
  AlertTriangle,
  CheckCircle2,
  HardDrive,
  ShieldAlert,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { api } from "@/lib/api";
import { accounting } from "@/lib/accounting";
import { errorMessage } from "@/lib/errors";
import {
  formatBytes,
  formatCount,
  formatDuration,
  formatPercent,
} from "@/lib/format";
import { useAppStore } from "@/lib/store";
import type { Confidence } from "@/lib/types";

import RetryAction from "@/components/RetryAction";
import Notice from "@/components/Notice";
import TextButton from "@/components/TextButton";
import Spinner from "@/components/Spinner";
export default function CoveragePanel({
  scanId,
  locale,
  scanning,
  remote = false,
}: {
  scanId: string;
  locale: string;
  scanning: boolean;
  remote?: boolean;
}) {
  const { t } = useTranslation();
  const platform = useAppStore((state) => state.platform);
  const toast = useAppStore((state) => state.toast);
  const coverage = useQuery({
    queryKey: ["coverage", scanId],
    queryFn: () => api.coverage(scanId),
    enabled: !scanning,
    retry: 0,
  });

  if (scanning || coverage.isLoading) {
    return (
      <div className="tab-placeholder">
        <Spinner size={18} />
        <span>{t("coverage.unavailable")}</span>
      </div>
    );
  }
  if (coverage.isError || !coverage.data) {
    return (
      <div className="tab-placeholder danger">
        <ShieldAlert size={18} />
        <span>{t("errors.coverage")}</span>
        <RetryAction
          label={t("common.retry")}
          onClick={() => coverage.refetch()}
        />
      </div>
    );
  }

  const report = coverage.data;
  const confidenceLabel = t(`coverage.${report.confidence}`);
  const confidenceCopy = t(
    `coverage.confidence${capitalize(report.confidence)}`,
  );
  const issues = report.issues;
  const hasIssues = issues.length > 0;
  const volume = accounting(report.bytes.allocated, report.volume_used_bytes);
  const showVolume = volume.share !== null;
  const volumeAtRoot = report.scope.roots.some((root) => root.is_volume_root);
  const volumeMissingLabel =
    remote || volumeAtRoot
      ? t("coverage.notRecorded")
      : t("coverage.volumeCoverageUnavailable");
  const macos = platform === "macos";
  const denied = report.counts.dirs_denied > 0;
  const advice = [
    denied
      ? macos
        ? t("coverage.adviceFda")
        : t("coverage.advicePermissions")
      : null,
    report.counts.errors > 0 && !(denied && macos)
      ? t("coverage.advicePermissions")
      : null,
    report.counts.skipped_mounts > 0 ? t("coverage.adviceMounts") : null,
    report.canceled ? t("coverage.adviceCanceled") : null,
  ].filter((item): item is string => Boolean(item));
  const adviceItems = [...new Set(advice)];
  const openPrivacy = () =>
    void api.openPrivacySettings().catch((error) =>
      toast({
        title: t("access.openError"),
        message: errorMessage(error),
        tone: "danger",
      }),
    );

  return (
    <div className="coverage-panel">
      <div className="coverage-top">
        {(() => {
          const radius = 60;
          const circumference = 2 * Math.PI * radius;
          const fraction = Math.max(
            0.02,
            Math.min(1, report.scope_completeness),
          );
          return (
            <div
              className={`coverage-gauge confidence-${report.confidence}`}
              aria-label={`${t("coverage.scopeCompleteness")} ${formatPercent(report.scope_completeness, locale)}`}
            >
              <svg
                className="coverage-gauge-svg"
                viewBox="0 0 132 132"
                aria-hidden="true"
              >
                <circle
                  className="coverage-gauge-track"
                  cx="66"
                  cy="66"
                  r={radius}
                />
                <circle
                  className="coverage-gauge-arc"
                  cx="66"
                  cy="66"
                  r={radius}
                  strokeDasharray={circumference}
                  strokeDashoffset={circumference * (1 - fraction)}
                />
              </svg>
              <div className="coverage-gauge-inner">
                <strong>
                  {formatPercent(report.scope_completeness, locale)}
                </strong>
                <span>{t("coverage.scopeCompleteness")}</span>
              </div>
            </div>
          );
        })()}
        <div>
          <span className={`confidence-pill ${report.confidence}`}>
            <ConfidenceIcon confidence={report.confidence} />
            {confidenceLabel}
          </span>
          <p className="coverage-copy">{confidenceCopy}</p>
          <div className="coverage-facts">
            <div>
              <span>{t("coverage.bytes")}</span>
              <strong>{formatBytes(report.bytes.allocated, locale)}</strong>
            </div>
            <div>
              <span>{t("coverage.volumeUsed")}</span>
              <strong className={showVolume ? undefined : "fact-missing"}>
                {showVolume
                  ? formatBytes(volume.used, locale)
                  : volumeMissingLabel}
              </strong>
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

      {remote ? (
        <Notice variant="note" className="coverage-remote-note">
          {t("coverage.remoteNote")}
        </Notice>
      ) : null}

      {report.hidden.length > 0 ? (
        <section className="coverage-card">
          <div className="section-heading compact">
            <h3>{t("coverage.hiddenTitle")}</h3>
            <span className="section-count">
              {formatBytes(
                report.hidden.reduce((total, row) => total + row.bytes, 0),
                locale,
              )}
            </span>
          </div>
          <p className="coverage-copy">{t("coverage.hiddenHint")}</p>
          <dl className="hidden-breakdown">
            {report.hidden.map((row) => (
              <div key={`${row.kind}-${row.name}-${row.mount ?? ""}`}>
                <dt>
                  <span className="hidden-dot" aria-hidden="true" />
                  {row.kind === "system_volume"
                    ? t("coverage.hiddenSystemVolume", { name: row.name })
                    : t("coverage.hiddenUnreadable")}
                </dt>
                <dd>{formatBytes(row.bytes, locale)}</dd>
              </div>
            ))}
          </dl>
        </section>
      ) : null}

      <section className="coverage-card">
        <div className="section-heading compact">
          <h3>{t("coverage.counts")}</h3>
        </div>
        <dl className="coverage-counts">
          <Count
            label={t("coverage.dirsVisited")}
            value={report.counts.dirs_visited}
            locale={locale}
          />
          <Count
            label={t("coverage.files")}
            value={report.counts.files}
            locale={locale}
          />
          <Count
            label={t("coverage.denied")}
            value={report.counts.dirs_denied}
            locale={locale}
          />
          <Count
            label={t("coverage.errors")}
            value={report.counts.errors}
            locale={locale}
          />
          <Count
            label={t("coverage.symlinks")}
            value={report.counts.symlinks}
            locale={locale}
          />
          <Count
            label={t("coverage.hardlinks")}
            value={report.counts.hardlinks}
            locale={locale}
          />
          <Count
            label={t("coverage.placeholders")}
            value={report.counts.placeholders}
            locale={locale}
          />
          <Count
            label={t("coverage.excluded")}
            value={report.counts.excluded_entries}
            locale={locale}
          />
          <Count
            label={t("coverage.mounts")}
            value={report.counts.skipped_mounts}
            locale={locale}
          />
          <Count
            label={t("coverage.mountAliases")}
            value={report.counts.mount_aliases ?? 0}
            locale={locale}
          />
        </dl>
        <div className="volume-note">
          <HardDrive size={14} />
          <span>
            {report.volumes
              .map(
                (volume) =>
                  `${volume.name || volume.mount} · ${formatBytes(volume.used_bytes, locale)} / ${formatBytes(volume.total_bytes, locale)}`,
              )
              .join(" · ") || "—"}
          </span>
        </div>
        {!hasIssues ? (
          <p className="coverage-ok">
            <CheckCircle2 size={15} /> {t("coverage.noIssues")}
          </p>
        ) : null}
      </section>

      {hasIssues ? (
        <section className="coverage-card issues-card">
          <div className="section-heading compact">
            <h3>{t("coverage.issues")}</h3>
            <span className="section-count">
              {t("coverage.showingIssues", {
                shown: issues.length,
                total: report.issue_count,
              })}
            </span>
          </div>
          {adviceItems.length ? (
            <ul className="advice-list">
              {adviceItems.map((item) => (
                <li key={item}>{item}</li>
              ))}
            </ul>
          ) : null}
          {denied && macos ? (
            <div className="coverage-advice-action">
              <TextButton type="button" onClick={openPrivacy}>
                {t("access.openSettings")}
              </TextButton>
            </div>
          ) : null}
          <div className="issue-list">
            {issues.slice(0, 100).map((issue) => (
              <div
                className="issue-row"
                key={`${issue.path_b64}-${issue.kind}`}
              >
                <AlertTriangle
                  size={14}
                  className={`issue-icon ${issue.kind}`}
                />
                <span className="issue-kind">
                  {issue.kind.replaceAll("_", " ")}
                </span>
                <span className="issue-path" dir="ltr">
                  {issue.display_path}
                </span>
                {issue.message ? (
                  <span className="issue-message">{issue.message}</span>
                ) : null}
              </div>
            ))}
          </div>
        </section>
      ) : adviceItems.length ? (
        <section className="coverage-card issues-card">
          <div className="section-heading compact">
            <h3>{t("coverage.advice")}</h3>
          </div>
          <ul className="advice-list">
            {adviceItems.map((item) => (
              <li key={item}>{item}</li>
            ))}
          </ul>
          {denied && macos ? (
            <div className="coverage-advice-action">
              <TextButton type="button" onClick={openPrivacy}>
                {t("access.openSettings")}
              </TextButton>
            </div>
          ) : null}
        </section>
      ) : null}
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

function Count({
  label,
  value,
  locale,
}: {
  label: string;
  value: number;
  locale: string;
}) {
  return (
    <div>
      <dt>{label}</dt>
      <dd>{formatCount(value, locale)}</dd>
    </div>
  );
}
