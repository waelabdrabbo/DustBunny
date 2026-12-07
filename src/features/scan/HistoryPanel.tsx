import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Fragment, useMemo, useRef, useState } from "react";
import {
  ExportIcon,
  PushPinIcon,
  PushPinSlashIcon,
  TrashIcon,
} from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { api } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { formatBytes, formatDate, formatPercent } from "@/lib/format";
import { locationKey } from "@/lib/history";
import { confirmDestructive } from "@/lib/confirm";
import { useRowFeedback } from "@/lib/useRowFeedback";
import CompareDetail from "@/features/history/CompareDetail";
import type { HistoryEntry, RootCoverage } from "@/lib/types";

import BrandIllustration from "@/components/BrandIllustration";
import ContextMenu, { type ContextMenuEntry } from "@/components/ContextMenu";
import RowFeedback from "@/components/RowFeedback";
import EmptyState from "@/components/EmptyState";
import ExportDialog from "@/components/ExportDialog";
import IconButton from "@/components/IconButton";
import Tag from "@/components/Tag";
import Tooltip from "@/components/Tooltip";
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

  const runActions = useRunActions();
  const runLabel = (scan: HistoryEntry) =>
    [
      formatDate(scan.created_at, locale),
      formatBytes(scan.totals.allocated, locale),
      t("home.coverageLabel", {
        percent: formatPercent(scan.coverage.scope_completeness, locale),
      }),
      scan.pinned ? t("history.pinned") : null,
    ]
      .filter(Boolean)
      .join(", ");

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
            {runs.map((scan) => {
              const current = scan.id === currentId;
              return (
                <Fragment key={scan.id}>
                  <ContextMenu items={runActions.itemsFor(scan, current)}>
                    <div
                      className="history-run"
                      aria-current={current ? "true" : undefined}
                    >
                      {current ? (
                        <div
                          className="history-row is-active history-row-current"
                          aria-hidden="true"
                        />
                      ) : (
                        <button
                          type="button"
                          className="history-row history-row-select"
                          aria-pressed={scan.id === selectedRun?.id}
                          aria-label={runLabel(scan)}
                          onClick={() => setPicked(scan.id)}
                        />
                      )}
                      <RunDate scan={scan} locale={locale} hidden={!current} />
                      {runActions.buttonsFor(scan, current)}
                      <SizeFigure
                        className="history-figures"
                        aria-hidden={current ? undefined : true}
                        value={formatBytes(scan.totals.allocated, locale)}
                        caption={formatPercent(
                          scan.coverage.scope_completeness,
                          locale,
                        )}
                      />
                    </div>
                  </ContextMenu>
                  <RowFeedback
                    feedback={runActions.rows.items.get(scan.id) ?? null}
                    onDismiss={() => runActions.rows.clear(scan.id)}
                  />
                </Fragment>
              );
            })}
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

/** Pinning and deletion act on one recorded run of the location. */
function useRunActions() {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const rows = useRowFeedback<string>();
  const triggers = useRef(new Map<string, HTMLButtonElement>());
  const refresh = () =>
    void queryClient.invalidateQueries({ queryKey: ["history"] });
  const failed = (id: string, error: unknown) =>
    rows.report(id, {
      tone: "error",
      title: t("errors.history"),
      message: errorMessage(error),
    });

  const pin = useMutation({
    mutationFn: ({ id, pinned }: { id: string; pinned: boolean }) =>
      api.historyPin(id, pinned),
    onSuccess: refresh,
    onError: (error, { id }) => failed(id, error),
  });
  const remove = useMutation({
    mutationFn: (id: string) => api.historyDelete(id),
    onSuccess: refresh,
    onError: (error, id) => failed(id, error),
  });

  const itemsFor = (
    scan: HistoryEntry,
    current: boolean,
  ): ContextMenuEntry[] => [
    {
      label: scan.pinned ? t("history.unpin") : t("history.pin"),
      onSelect: () => pin.mutate({ id: scan.id, pinned: !scan.pinned }),
    },
    { separator: true },
    {
      label: t("history.delete"),
      icon: <TrashIcon size={14} aria-hidden="true" />,
      danger: true,
      disabled: current,
      onSelect: () => confirmDelete(scan),
    },
  ];

  const confirmDelete = (scan: HistoryEntry) =>
    void confirmDestructive({
      title: t("history.delete"),
      message: t("history.deleteConfirm"),
      okLabel: t("common.delete"),
      cancelLabel: t("common.cancel"),
      returnFocus: triggers.current.get(scan.id),
    }).then((confirmed) => {
      if (confirmed) remove.mutate(scan.id);
    });

  const buttonsFor = (scan: HistoryEntry, current: boolean) => (
    <span className="history-run-actions">
      <IconButton
        size="sm"
        label={scan.pinned ? t("history.unpin") : t("history.pin")}
        onClick={() => pin.mutate({ id: scan.id, pinned: !scan.pinned })}
      >
        {scan.pinned ? <PushPinSlashIcon /> : <PushPinIcon />}
      </IconButton>
      <IconButton
        ref={(element) => {
          if (element) triggers.current.set(scan.id, element);
          else triggers.current.delete(scan.id);
        }}
        size="sm"
        label={t("history.delete")}
        disabled={current}
        onClick={() => confirmDelete(scan)}
      >
        <TrashIcon />
      </IconButton>
    </span>
  );

  return { itemsFor, buttonsFor, rows };
}

function RunDate({
  scan,
  locale,
  hidden,
}: {
  scan: HistoryEntry;
  locale: string;
  hidden: boolean;
}) {
  const { t } = useTranslation();
  return (
    <span className="history-date" aria-hidden={hidden || undefined}>
      <strong>
        {formatDate(scan.created_at, locale, {
          month: "short",
          day: "numeric",
        })}
        {scan.pinned ? (
          <Tooltip hint={t("history.pinHint")}>
            <span className="history-run-pin">
              <PushPinIcon size={11} weight="fill" aria-hidden="true" />
              <span className="sr-only">{t("history.pinned")}</span>
            </span>
          </Tooltip>
        ) : null}
      </strong>
      <small>
        {formatDate(scan.created_at, locale, {
          hour: "2-digit",
          minute: "2-digit",
        })}
      </small>
    </span>
  );
}
