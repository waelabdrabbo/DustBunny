import { CheckCircle2, ShieldAlert } from "lucide-react";
import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  cn,
  formatBytes,
  formatCount,
  formatDuration,
  formatPercent,
  signedText,
} from "@/lib/format";
import type { CatalogChange, HistoryComparison, TypeChange } from "@/lib/types";

import Tag from "@/components/Tag";
import TextButton from "@/components/TextButton";
/** Rows shown per list; a run records far more than a pane can show. */
const VISIBLE_ROWS = 6;

/** The comparison itself, without page chrome: hero, warnings and totals. */
export default function CompareDetail({
  data,
  locale,
}: {
  data: HistoryComparison;
  locale: string;
}) {
  const { t } = useTranslation();
  const net = data.net_allocated;
  const positive = net >= 0;
  const coverageDelta =
    data.target_coverage.scope_completeness -
    data.base_coverage.scope_completeness;
  const durationDelta = data.target_duration_ms - data.base_duration_ms;

  // Numbers that differ while the files do not are scan noise, not content.
  // A recorded catalog can still have moved bytes between folders or types.
  const unchanged =
    net === 0 &&
    data.net_logical === 0 &&
    data.file_delta === 0 &&
    data.dir_delta === 0 &&
    data.folder_changes.length === 0 &&
    data.file_changes.length === 0 &&
    data.type_changes.length === 0;
  const trustworthy =
    !data.scope_mismatch && !data.options_mismatch && !data.coverage_mismatch;

  if (unchanged && trustworthy) {
    return (
      <div className="empty-panel pane-empty">
        <CheckCircle2 size={22} />
        <h3>{t("history.noChanges")}</h3>
      </div>
    );
  }

  return (
    <>
      <section className="compare-hero">
        <div className="compare-delta">
          <span>{t("history.trend")}</span>
          <strong className={net === 0 ? "" : positive ? "growth" : "shrink"}>
            {signedText(
              net === 0 ? "" : positive ? "+" : "−",
              formatBytes(Math.abs(net), locale),
            )}
          </strong>
          <small>
            {formatBytes(data.base_totals.allocated, locale)} →{" "}
            {formatBytes(data.target_totals.allocated, locale)}
          </small>
        </div>
        <div className="compare-metrics">
          <Metric
            label={t("history.files")}
            value={formatCount(data.target_totals.files, locale)}
          />
          <Metric
            label={t("history.folders")}
            value={formatCount(data.target_totals.dirs, locale)}
          />
          <Metric
            label={t("chart.allocated")}
            value={formatBytes(data.target_totals.allocated, locale)}
          />
        </div>
      </section>

      {data.scope_mismatch ||
      data.options_mismatch ||
      data.coverage_mismatch ? (
        <>
          {data.scope_mismatch ? (
            <Warning text={t("history.scopeMismatch")} />
          ) : null}
          {data.options_mismatch ? (
            <Warning text={t("history.optionsMismatch")} />
          ) : null}
          {data.coverage_mismatch ? (
            <Warning text={t("history.coverageMismatch")} />
          ) : null}
        </>
      ) : null}

      <section className="compare-changes">
        <div className="section-heading">
          <h2>{t("history.compareTotals")}</h2>
          {data.exact_tree_diff ? (
            <Tag tone="live">{t("history.exactTreeDiff")}</Tag>
          ) : null}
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
            target={formatPercent(
              data.target_coverage.scope_completeness,
              locale,
            )}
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
            delta={signedCount(
              data.target_coverage.issue_count - data.base_coverage.issue_count,
              locale,
            )}
            tone={tone(
              data.target_coverage.issue_count - data.base_coverage.issue_count,
            )}
          />
        </div>
      </section>

      {data.detail_recorded ? (
        <>
          <LedgerSection
            title={t("history.foldersChanged")}
            rows={data.folder_changes}
            empty={t("history.noFolderChanges")}
            locale={locale}
          />
          <LedgerSection
            title={t("history.filesChanged")}
            rows={data.file_changes}
            empty={t("history.noFileChanges")}
            locale={locale}
          />
          <TypeSection rows={data.type_changes} locale={locale} />
          <p className="compare-note">{t("history.catalogNote")}</p>
        </>
      ) : (
        <p className="compare-note">{t("history.detailMissing")}</p>
      )}
    </>
  );
}

function Metric({
  label,
  value,
  muted,
}: {
  label: string;
  value: string;
  muted?: boolean;
}) {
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

/** One recorded list — folders or files — ordered by the size of its change. */
function LedgerSection({
  title,
  rows,
  empty,
  locale,
}: {
  title: string;
  rows: CatalogChange[];
  empty: string;
  locale: string;
}) {
  const { t } = useTranslation();
  const [expanded, setExpanded] = useState(false);
  const visible = expanded ? rows : rows.slice(0, VISIBLE_ROWS);
  const hidden = rows.length - visible.length;
  const largestDelta = useMemo(() => {
    let max = 1;
    for (const row of visible) {
      const abs = Math.abs(row.delta);
      if (abs > max) max = abs;
    }
    return max;
  }, [visible]);
  return (
    <section className="compare-changes" aria-label={title}>
      <div className="section-heading">
        <h2>{title}</h2>
        {rows.length > 0 ? (
          <span className="section-count">{rows.length}</span>
        ) : null}
      </div>
      {visible.length === 0 ? (
        <div className="empty-inline">{empty}</div>
      ) : (
        <ul className="change-list">
          {visible.map((row) => {
            const pct = Math.max(
              4,
              Math.round((Math.abs(row.delta) / largestDelta) * 100),
            );
            const direction = row.delta > 0 ? "growth" : "shrink";
            return (
              <li className="change-row" key={row.path}>
                <div className="change-copy">
                  <span className="change-name" dir="auto">
                    {nameOf(row.path)}
                  </span>
                  <span className="change-path">{row.path}</span>
                </div>
                <div className="butterfly-track" aria-hidden="true">
                  <span className="butterfly-half is-shrink">
                    {direction === "shrink" ? (
                      <i style={{ inlineSize: `${pct}%` }} />
                    ) : null}
                  </span>
                  <span className="butterfly-axis" />
                  <span className="butterfly-half is-growth">
                    {direction === "growth" ? (
                      <i style={{ inlineSize: `${pct}%` }} />
                    ) : null}
                  </span>
                </div>
                <span className="change-figures">
                  <strong className={cn("change-delta", tone(row.delta))}>
                    {signedBytes(row.delta, locale)}
                  </strong>
                  <small>
                    {formatBytes(row.base_allocated, locale)} →{" "}
                    {formatBytes(row.target_allocated, locale)}
                  </small>
                </span>
              </li>
            );
          })}
        </ul>
      )}
      {hidden > 0 ? (
        <TextButton
          type="button"
          onClick={() => setExpanded(true)}
          className="change-more"
        >
          {t("history.showMore", { count: hidden })}
        </TextButton>
      ) : null}
    </section>
  );
}

function TypeSection({ rows, locale }: { rows: TypeChange[]; locale: string }) {
  const { t } = useTranslation();
  const largest = useMemo(() => {
    let max = 1;
    for (const row of rows) {
      const abs = Math.abs(row.delta);
      if (abs > max) max = abs;
    }
    return max;
  }, [rows]);
  return (
    <section className="compare-changes" aria-label={t("history.byType")}>
      <div className="section-heading">
        <h2>{t("history.byType")}</h2>
      </div>
      {rows.length === 0 ? (
        <div className="empty-inline">{t("history.noTypeChanges")}</div>
      ) : (
        <div className="compare-bars">
          {rows.map((row) => {
            const pct = Math.max(
              4,
              Math.round((Math.abs(row.delta) / largest) * 100),
            );
            return (
              <div className="compare-bar-row" key={row.file_type}>
                <span>{t(`types.${row.file_type}`)}</span>
                <div className="butterfly-track" aria-hidden="true">
                  <span className="butterfly-half is-shrink">
                    {row.delta < 0 ? (
                      <i style={{ inlineSize: `${pct}%` }} />
                    ) : null}
                  </span>
                  <span className="butterfly-axis" />
                  <span className="butterfly-half is-growth">
                    {row.delta > 0 ? (
                      <i style={{ inlineSize: `${pct}%` }} />
                    ) : null}
                  </span>
                </div>
                <strong className={tone(row.delta)}>
                  {signedBytes(row.delta, locale)}
                </strong>
              </div>
            );
          })}
        </div>
      )}
    </section>
  );
}

function tone(delta: number): "growth" | "shrink" | "" {
  if (delta > 0) return "growth";
  if (delta < 0) return "shrink";
  return "";
}

function signedBytes(delta: number, locale: string): string {
  if (delta === 0) return "—";
  return signedText(
    delta > 0 ? "+" : "−",
    formatBytes(Math.abs(delta), locale),
  );
}

function signedCount(delta: number, locale: string): string {
  if (delta === 0) return "—";
  return signedText(
    delta > 0 ? "+" : "−",
    formatCount(Math.abs(delta), locale),
  );
}

function signedPercent(delta: number, locale: string): string {
  if (Math.abs(delta) < 0.0005) return "—";
  return signedText(
    delta > 0 ? "+" : "−",
    formatPercent(Math.abs(delta), locale),
  );
}

function signedDuration(deltaMs: number): string {
  if (Math.abs(deltaMs) < 500) return "—";
  return signedText(deltaMs > 0 ? "+" : "−", formatDuration(Math.abs(deltaMs)));
}

/** The last component of a recorded path, on either separator. */
function nameOf(path: string): string {
  const trimmed = path.replace(/[\\/]+$/, "");
  const cut = Math.max(trimmed.lastIndexOf("/"), trimmed.lastIndexOf("\\"));
  return cut >= 0 ? trimmed.slice(cut + 1) : trimmed;
}
