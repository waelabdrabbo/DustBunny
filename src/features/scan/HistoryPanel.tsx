import { useQuery } from "@tanstack/react-query";
import { useMemo, useState } from "react";
import { ExportIcon } from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { api } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { formatBytes, formatDate, formatPercent } from "@/lib/format";
import { locationKey } from "@/lib/history";
import CompareDetail from "@/features/history/CompareDetail";
import type { HistoryEntry, RootCoverage } from "@/lib/types";

import BrandIllustration from "@/components/BrandIllustration";
import EmptyState from "@/components/EmptyState";
import ExportDialog from "@/components/ExportDialog";
import IconButton from "@/components/IconButton";
import Tag from "@/components/Tag";
import LoadingState from "@/components/LoadingState";
import SizeFigure from "@/components/SizeFigure";
export default function HistoryPanel({
  currentId,
  roots,
  locale,
}: {
  currentId: string;
  /** The current run's roots; empty when only its recorded history is available. */
  roots: ReadonlyArray<RootCoverage>;
  locale: string;
}) {
  const { t } = useTranslation();
  const history = useQuery({ queryKey: ["history"], queryFn: api.historyList });
  const scans = useMemo(() => history.data ?? [], [history.data]);

  // Only this run's location: other places have their own history.
  const runs = useMemo(() => {
    const recordedRoots =
      scans.find((scan) => scan.id === currentId)?.roots ?? [];
    const key = locationKey({
      id: currentId,
      roots: roots.length ? roots : recordedRoots,
    });
    return scans
      .filter((scan) => locationKey(scan) === key)
      .sort((a, b) => b.created_at.localeCompare(a.created_at));
  }, [scans, currentId, roots]);

  const currentIndex = runs.findIndex((run) => run.id === currentId);
  const currentRun = currentIndex >= 0 ? runs[currentIndex] : undefined;
  const others = runs.filter((run) => run.id !== currentId);
  // Default to the run right before the current one; when this is the oldest
  // run, the nearest newer one is still worth comparing against.
  const defaultRun =
    currentIndex >= 0 ? (runs[currentIndex + 1] ?? others[0]) : others[0];
  const [picked, setPicked] = useState("");
  const [exportOpen, setExportOpen] = useState(false);
  const selectedRun =
    others.find((run) => run.id === picked) ?? defaultRun ?? null;

  // The comparison always reads older → newer, matching the compare view's
  // "Earlier" and "Later" columns.
  const ordered = useMemo(() => {
    if (!selectedRun || !currentRun) return null;
    return selectedRun.created_at <= currentRun.created_at
      ? { baseline: selectedRun, target: currentRun }
      : { baseline: currentRun, target: selectedRun };
  }, [selectedRun, currentRun]);

  const comparison = useQuery({
    queryKey: ["compare", ordered?.baseline.id, ordered?.target.id],
    queryFn: () => api.historyCompare(ordered!.baseline.id, ordered!.target.id),
    enabled: Boolean(ordered),
  });

  return (
    <div className="history-panel">
      <div className="history-panel-body">
        <section className="history-panel-list" aria-label={t("history.title")}>
          <div className="history-list">
            {runs.map((scan) =>
              scan.id === currentId ? (
                <div
                  key={scan.id}
                  className="history-row is-active history-row-current"
                  aria-current="true"
                >
                  <RowBody scan={scan} locale={locale} />
                </div>
              ) : (
                <button
                  key={scan.id}
                  type="button"
                  className="history-row history-row-select"
                  aria-pressed={scan.id === selectedRun?.id}
                  onClick={() => setPicked(scan.id)}
                >
                  <RowBody scan={scan} locale={locale} />
                </button>
              ),
            )}
            {history.isLoading ? (
              <LoadingState
                rows={3}
                density="compact"
                label={t("common.loading")}
              />
            ) : null}
            {!history.isLoading && !history.isError && runs.length === 0 ? (
              <EmptyState
                illustration={<BrandIllustration kind="history" />}
                title={t("history.empty")}
                body={t("history.emptyBody")}
              />
            ) : null}
          </div>
        </section>

        <section
          className="history-compare-pane"
          aria-label={t("history.compare")}
        >
          {history.isLoading ? (
            <LoadingState rows={4} label={t("common.loading")} />
          ) : history.isError ? (
            <p className="form-error">{errorMessage(history.error)}</p>
          ) : !currentRun ? (
            <EmptyState
              className="pane-empty"
              illustration={<BrandIllustration kind="compare" />}
              title={t("history.currentNotRecorded")}
            />
          ) : others.length === 0 ? (
            <EmptyState
              className="pane-empty"
              illustration={<BrandIllustration kind="compare" />}
              title={t("history.noOtherRuns")}
            />
          ) : selectedRun && ordered ? (
            <>
              <header className="history-compare-head">
                <strong>
                  {formatDate(ordered.baseline.created_at, locale)} →{" "}
                  {formatDate(ordered.target.created_at, locale)}
                </strong>
                {comparison.data?.exact_tree_diff ? (
                  <Tag tone="live">{t("history.exactTreeDiff")}</Tag>
                ) : null}
                {comparison.data ? (
                  <IconButton
                    label={t("export.menuAction")}
                    onClick={() => setExportOpen(true)}
                  >
                    <ExportIcon size={15} />
                  </IconButton>
                ) : null}
              </header>
              {comparison.isLoading ? (
                <LoadingState rows={3} label={t("common.loading")} />
              ) : null}
              {comparison.isError ? (
                <p className="form-error">{errorMessage(comparison.error)}</p>
              ) : comparison.data ? (
                <>
                  <CompareDetail data={comparison.data} locale={locale} />
                  <ExportDialog
                    open={exportOpen}
                    onOpenChange={setExportOpen}
                    scanId={currentId}
                    target="comparison"
                    comparisonPair={{
                      baseId: ordered.baseline.id,
                      targetId: ordered.target.id,
                    }}
                    defaultStem="dustbunny-comparison"
                    locale={locale}
                  />
                </>
              ) : null}
            </>
          ) : null}
        </section>
      </div>
    </div>
  );
}

function RowBody({ scan, locale }: { scan: HistoryEntry; locale: string }) {
  const { t } = useTranslation();
  return (
    <>
      <span className="history-date">
        <strong>
          {formatDate(scan.created_at, locale, {
            month: "short",
            day: "numeric",
          })}
        </strong>
        <small>
          {formatDate(scan.created_at, locale, {
            hour: "2-digit",
            minute: "2-digit",
          })}
        </small>
      </span>
      <span className="history-tags history-tags-cell">
        {scan.pinned ? <Tag>{t("history.pinned")}</Tag> : null}
        {scan.coverage.confidence !== "high" ? (
          <Tag tone="warning">{t(`coverage.${scan.coverage.confidence}`)}</Tag>
        ) : null}
      </span>
      <SizeFigure
        className="history-figures"
        value={formatBytes(scan.totals.allocated, locale)}
        caption={formatPercent(scan.coverage.scope_completeness, locale)}
      />
    </>
  );
}
