import { useQuery } from "@tanstack/react-query";
import { AlertTriangle, ArrowLeft, ArrowUpRight, RefreshCw, ShieldAlert } from "lucide-react";
import { useTranslation } from "react-i18next";
import { useNavigate, useParams } from "react-router-dom";
import { api } from "@/lib/api";
import { cn, formatBytes, formatCount, formatDate, formatDuration, formatPercent } from "@/lib/format";
import Page from "@/app/Page";
import { useRescan } from "./useRescan";

export default function ComparePage() {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const { baseId, targetId } = useParams<{ baseId: string; targetId: string }>();
  const navigate = useNavigate();
  const rescan = useRescan();
  const diff = useQuery({
    queryKey: ["compare", baseId, targetId],
    queryFn: () => api.historyCompare(baseId!, targetId!),
    enabled: Boolean(baseId && targetId),
  });

  if (diff.isLoading) {
    return (
      <div className="page loading-page">
        <span className="spinner" />
        {t("common.loading")}
      </div>
    );
  }

  if (diff.isError || !diff.data) {
    return (
      <div className="page centered-state">
        <AlertTriangle size={28} />
        <h1>{t("errors.history")}</h1>
        <p>{String(diff.error ?? "")}</p>
        <button type="button" className="button primary" onClick={() => navigate("/history")}>
          {t("nav.history")}
        </button>
      </div>
    );
  }

  const data = diff.data;
  const net = data.net_allocated;
  const positive = net >= 0;
  const coverageDelta =
    data.target_coverage.scope_completeness - data.base_coverage.scope_completeness;
  const durationDelta = data.target_duration_ms - data.base_duration_ms;

  return (
    <Page
      className="compare-page"
      header={
        <header className="page-head compare-head">
          <div>
            <button type="button" className="text-button" onClick={() => navigate("/history")}>
              <ArrowLeft size={14} className="rtl-flip" /> {t("history.title")}
            </button>
            <h1 className="display-title">{t("history.compare")}</h1>
            <p className="page-subtitle">
              {formatDate(data.base_created_at, locale)} → {formatDate(data.target_created_at, locale)}
            </p>
          </div>
          <button
            type="button"
            className="button ghost"
            onClick={() =>
              data.target_available
                ? navigate(`/scan/${data.target_id}`)
                : rescan({ roots: data.target_roots })
            }
          >
            {data.target_available ? t("history.open") : t("scan.rescan")}
            {data.target_available ? (
              <ArrowUpRight size={15} className="rtl-flip" />
            ) : (
              <RefreshCw size={14} className="rtl-flip" />
            )}
          </button>
        </header>
      }
    >
      <section className="compare-hero">
        <div className="compare-delta">
          <span>{t("history.trend")}</span>
          <strong className={net === 0 ? "" : positive ? "growth" : "shrink"}>
            {net === 0 ? "" : positive ? "+" : "−"}
            {formatBytes(Math.abs(net), locale)}
          </strong>
          <small>
            {formatBytes(data.base_totals.allocated, locale)} →{" "}
            {formatBytes(data.target_totals.allocated, locale)}
          </small>
        </div>
        <div className="compare-metrics">
          <Metric label={t("common.files")} value={formatCount(data.target_totals.files, locale)} />
          <Metric label={t("common.folders")} value={formatCount(data.target_totals.dirs, locale)} />
          <Metric
            label={t("chart.allocated")}
            value={formatBytes(data.target_totals.allocated, locale)}
            muted
          />
        </div>
      </section>

      {data.scope_mismatch || data.options_mismatch || data.coverage_mismatch ? (
        <>
          {data.scope_mismatch ? <Warning text={t("history.scopeMismatch")} /> : null}
          {data.options_mismatch ? <Warning text={t("history.optionsMismatch")} /> : null}
          {data.coverage_mismatch ? <Warning text={t("history.coverageMismatch")} /> : null}
        </>
      ) : null}

      <div className="compare-columns">
        <section className="compare-roots">
          <h2>{t("scan.scope")}</h2>
          <div className="compare-root-row">
            <span className="tag">{t("history.earlier")}</span>
            <span dir="ltr">{data.base_roots.join(", ") || "—"}</span>
          </div>
          <div className="compare-root-row">
            <span className="tag live">{t("history.later")}</span>
            <span dir="ltr">{data.target_roots.join(", ") || "—"}</span>
          </div>
          <p className="compare-note">{t("history.recordedNumbers")}</p>
        </section>

        <section className="compare-changes">
          <div className="section-heading">
            <h2>{t("history.compareTotals")}</h2>
          </div>
          <div className="compare-counts">
            <DeltaRow
              label={t("chart.allocated")}
              base={formatBytes(data.base_totals.allocated, locale)}
              target={formatBytes(data.target_totals.allocated, locale)}
              delta={signedBytes(net, locale)}
              tone={tone(net)}
            />
            <DeltaRow
              label={t("inspector.logical")}
              base={formatBytes(data.base_totals.logical, locale)}
              target={formatBytes(data.target_totals.logical, locale)}
              delta={signedBytes(data.net_logical, locale)}
              tone={tone(data.net_logical)}
            />
            <DeltaRow
              label={t("history.files")}
              base={formatCount(data.base_totals.files, locale)}
              target={formatCount(data.target_totals.files, locale)}
              delta={signedCount(data.file_delta, locale)}
              tone={tone(data.file_delta)}
            />
            <DeltaRow
              label={t("history.folders")}
              base={formatCount(data.base_totals.dirs, locale)}
              target={formatCount(data.target_totals.dirs, locale)}
              delta={signedCount(data.dir_delta, locale)}
              tone={tone(data.dir_delta)}
            />
            <DeltaRow
              label={t("coverage.scopeCompleteness")}
              base={formatPercent(data.base_coverage.scope_completeness, locale)}
              target={formatPercent(data.target_coverage.scope_completeness, locale)}
              delta={signedPercent(coverageDelta, locale)}
              tone={tone(coverageDelta)}
            />
            <DeltaRow
              label={t("history.duration")}
              base={formatDuration(data.base_duration_ms)}
              target={formatDuration(data.target_duration_ms)}
              delta={signedDuration(durationDelta)}
            />
            <DeltaRow
              label={t("coverage.issues")}
              base={formatCount(data.base_coverage.issue_count, locale)}
              target={formatCount(data.target_coverage.issue_count, locale)}
              delta={signedCount(data.target_coverage.issue_count - data.base_coverage.issue_count, locale)}
              tone={tone(data.target_coverage.issue_count - data.base_coverage.issue_count)}
            />
          </div>
          <div className="compare-confidence">
            <ConfidenceTag label={t("history.earlier")} value={data.base_coverage.confidence} />
            <ConfidenceTag label={t("history.later")} value={data.target_coverage.confidence} />
          </div>
        </section>
      </div>
    </Page>
  );
}

function Metric({ label, value, muted }: { label: string; value: string; muted?: boolean }) {
  return (
    <div className={cn("compare-metric", muted && "muted")}>
      <span>{label}</span>
      <strong>{value}</strong>
    </div>
  );
}

function DeltaRow({
  label,
  base,
  target,
  delta,
  tone,
}: {
  label: string;
  base: string;
  target: string;
  delta: string;
  tone?: "growth" | "shrink" | "";
}) {
  return (
    <div>
      <span>{label}</span>
      <strong>
        {base} → {target}
        <em className={cn("compare-delta-value", tone)}>{delta}</em>
      </strong>
    </div>
  );
}

function Warning({ text }: { text: string }) {
  return (
    <section className="compare-warning">
      <ShieldAlert size={18} />
      <p>{text}</p>
    </section>
  );
}

function ConfidenceTag({ label, value }: { label: string; value: string }) {
  const { t } = useTranslation();
  return (
    <span className={cn("tag", value === "low" ? "danger" : value === "medium" ? "warning" : "")}>
      {label} · {t(`coverage.${value}`)}
    </span>
  );
}

function tone(delta: number): "growth" | "shrink" | "" {
  if (delta > 0) return "growth";
  if (delta < 0) return "shrink";
  return "";
}

function signedBytes(delta: number, locale: string): string {
  if (delta === 0) return "—";
  return `${delta > 0 ? "+" : "−"}${formatBytes(Math.abs(delta), locale)}`;
}

function signedCount(delta: number, locale: string): string {
  if (delta === 0) return "—";
  return `${delta > 0 ? "+" : "−"}${formatCount(Math.abs(delta), locale)}`;
}

function signedPercent(delta: number, locale: string): string {
  if (Math.abs(delta) < 0.0005) return "—";
  return `${delta > 0 ? "+" : "−"}${formatPercent(Math.abs(delta), locale)}`;
}

function signedDuration(deltaMs: number): string {
  if (Math.abs(deltaMs) < 500) return "—";
  return `${deltaMs > 0 ? "+" : "−"}${formatDuration(Math.abs(deltaMs))}`;
}
