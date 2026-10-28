import { useQuery } from "@tanstack/react-query";
import { ArrowLeft, ArrowUpRight, AlertTriangle, Minus, Plus, ShieldAlert } from "lucide-react";
import { useTranslation } from "react-i18next";
import { useNavigate, useParams } from "react-router-dom";
import { api } from "@/lib/api";
import { cn, formatBytes, formatDate } from "@/lib/format";
import Page from "@/app/Page";
import type { DiffChange } from "@/lib/types";

export default function ComparePage() {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const { baseId, targetId } = useParams<{ baseId: string; targetId: string }>();
  const navigate = useNavigate();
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
  const positive = data.net_bytes >= 0;
  const addedTotal = data.added_bytes;
  const removedTotal = data.removed_bytes;
  const changedTotal = data.changed_files;

  return (
    <Page
      className="compare-page"
      header={
        <header className="page-head compare-head">
          <div>
            <button type="button" className="text-button" onClick={() => navigate("/history")}>
              <ArrowLeft size={14} className="rtl-flip" /> {t("history.title")}
            </button>
            <p className="micro-label">{t("history.compare")}</p>
            <h1 className="display-title">{t("history.compare")}</h1>
            <p className="page-subtitle">
              {formatDate(data.base_created_at, locale)} → {formatDate(data.target_created_at, locale)}
            </p>
          </div>
          <button
            type="button"
            className="button ghost"
            onClick={() => navigate(`/scan/${data.target_id}`)}
          >
            {t("history.open")} <ArrowUpRight size={15} className="rtl-flip" />
          </button>
        </header>
      }
    >
      <section className="compare-hero">
        <div className="compare-delta">
          <span>{t("history.trend")}</span>
          <strong className={data.net_bytes === 0 ? "" : positive ? "growth" : "shrink"}>
            {positive ? "+" : "−"}
            {formatBytes(Math.abs(data.net_bytes), locale)}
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
        <div className="compare-bars">
          <CompareBar label={t("history.compareAdded")} value={addedTotal} total={Math.max(1, addedTotal + removedTotal + changedTotal)} tone="added" locale={locale} />
          <CompareBar label={t("history.compareRemoved")} value={removedTotal} total={Math.max(1, addedTotal + removedTotal + changedTotal)} tone="removed" locale={locale} />
          <CompareBar label={t("history.compareChanged")} value={changedTotal} total={Math.max(1, addedTotal + removedTotal + changedTotal)} tone="changed" locale={locale} />
        </div>
      </section>

      {data.coverage_mismatch || data.scope_mismatch ? (
        <section className="compare-warning">
          <ShieldAlert size={18} />
          <div>
            <strong>{t("history.coverageMismatch")}</strong>
            {data.scope_mismatch ? (
              <p>
                {t("history.differentScope")}: {data.added_roots.length} added ·{" "}
                {data.removed_roots.length} removed roots
              </p>
            ) : null}
          </div>
        </section>
      ) : null}

      <div className="compare-columns">
        <section className="compare-roots">
          <h2>{t("scan.scope")}</h2>
          <div className="compare-root-row">
            <span className="tag">old</span>
            <span dir="ltr">{data.base_roots.join(", ")}</span>
          </div>
          <div className="compare-root-row">
            <span className="tag live">new</span>
            <span dir="ltr">{data.target_roots.join(", ")}</span>
          </div>
          <div className="compare-counts">
            <div><span>{t("history.compareAdded")}</span><strong className="growth">+{data.added_files} files · +{data.added_dirs} folders</strong></div>
            <div><span>{t("history.compareRemoved")}</span><strong className="shrink">−{data.removed_files} files · −{data.removed_dirs} folders</strong></div>
            <div><span>{t("history.compareChanged")}</span><strong>{data.changed_files} files</strong></div>
          </div>
        </section>

        <section className="compare-changes">
          <div className="section-heading">
            <h2>{t("history.topChanges")}</h2>
            {data.truncated ? <span className="section-count">{t("chart.truncated")}</span> : null}
          </div>
          <div className="change-list">
            {data.changes.map((change) => (
              <ChangeRow key={`${change.change}-${change.path}`} change={change} locale={locale} />
            ))}
            {data.changes.length === 0 ? <div className="empty-inline">{t("history.noChanges")}</div> : null}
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

function CompareBar({
  label,
  value,
  total,
  tone,
  locale,
}: {
  label: string;
  value: number;
  total: number;
  tone: string;
  locale: string;
}) {
  return (
    <div className="compare-bar-row">
      <span>{label}</span>
      <div className={cn("compare-bar-track", tone)}>
        <i style={{ width: `${Math.min(100, (value / total) * 100)}%` }} />
      </div>
      <strong>{formatBytes(value, locale)}</strong>
    </div>
  );
}

function ChangeRow({ change, locale }: { change: DiffChange; locale: string }) {
  const positive = change.delta >= 0;
  return (
    <div className="change-row">
      <span className={cn("change-pill", change.change)}>
        {change.change === "added" ? <Plus size={11} /> : change.change === "removed" ? <Minus size={11} /> : "±"}
      </span>
      <div className="change-copy">
        <span className="change-name" dir="auto">{change.name}</span>
        <span className="change-path" dir="ltr">{change.path}</span>
      </div>
      <div className={cn("change-delta", positive ? "growth" : "shrink")}>
        {positive ? "+" : "−"}
        {formatBytes(Math.abs(change.delta), locale)}
      </div>
      <span className="change-kind">{change.kind}</span>
    </div>
  );
}

function formatCount(value: number, locale: string): string {
  return new Intl.NumberFormat(locale, { maximumFractionDigits: 0 }).format(value);
}
