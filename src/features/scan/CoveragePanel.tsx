import * as Dialog from "@radix-ui/react-dialog";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  AlertTriangle,
  CheckCircle2,
  ChevronRight,
  HardDrive,
  ShieldAlert,
} from "lucide-react";
import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { api } from "@/lib/api";
import { accounting } from "@/lib/accounting";
import { confirmDestructive } from "@/lib/confirm";
import { errorMessage } from "@/lib/errors";
import {
  formatBytes,
  formatCount,
  formatDate,
  formatDuration,
  formatPercent,
} from "@/lib/format";
import { hiddenKindLabelKey } from "@/lib/hidden";
import { useAppStore } from "@/lib/store";
import { useReturnFocus } from "@/lib/useReturnFocus";
import type {
  Confidence,
  HiddenKind,
  LocalSnapshotInfo,
  VolumeSpaceDetails,
} from "@/lib/types";

import Button from "@/components/Button";
import Collapse from "@/components/Collapse";
import DialogCloseButton from "@/components/DialogCloseButton";
import DialogHeader from "@/components/DialogHeader";
import FormField from "@/components/FormField";
import Notice from "@/components/Notice";
import RetryAction from "@/components/RetryAction";
import Select from "@/components/Select";
import Spinner from "@/components/Spinner";
import TextButton from "@/components/TextButton";

const THIN_SIZES_GB = [1, 2, 5, 10] as const;
const BYTES_PER_GB = 1000 ** 3;
const THIN_DEFAULT_BYTES = 2 * BYTES_PER_GB;

const HIDDEN_HINTS: Record<HiddenKind, string> = {
  system_volume: "coverage.hiddenSystemVolumeHint",
  local_snapshots: "coverage.hiddenLocalSnapshotsHint",
  purgeable: "coverage.hiddenPurgeableHint",
  system_reserve: "coverage.hiddenSystemReserveHint",
  unreadable: "coverage.hiddenUnreadableHint",
};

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
  const queryClient = useQueryClient();
  const snapshotsPanelId = useId();
  const returnFocus = useReturnFocus();
  const [snapshotsOpen, setSnapshotsOpen] = useState(false);
  const [thinOpen, setThinOpen] = useState(false);
  const [thinBytes, setThinBytes] = useState(THIN_DEFAULT_BYTES);
  const [thinning, setThinning] = useState(false);
  const [busySnapshotId, setBusySnapshotId] = useState<string | null>(null);
  const [mutated, setMutated] = useState(false);

  const coverage = useQuery({
    queryKey: ["coverage", scanId],
    queryFn: () => api.coverage(scanId),
    enabled: !scanning,
    retry: 0,
  });
  const mount =
    coverage.data?.volumes[0]?.mount ??
    coverage.data?.scope.roots.find((root) => root.is_volume_root)
      ?.display_path ??
    null;
  const capturedSnapshots = coverage.data?.space?.snapshots.length ?? 0;
  const snapshotsQuery = useQuery({
    queryKey: ["snapshots", scanId, mount],
    queryFn: () => api.snapshotsList(mount as string),
    enabled:
      snapshotsOpen &&
      !remote &&
      !scanning &&
      mount !== null &&
      capturedSnapshots === 0,
    retry: 0,
    initialData: coverage.data?.space,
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
  const hiddenTotal = report.hidden.reduce(
    (total, row) => total + row.bytes,
    0,
  );
  const space = snapshotsQuery.data ?? report.space;
  const snapshotRows = space?.snapshots ?? [];
  const showSnapshots =
    mount !== null && (snapshotRows.length > 0 || (macos && volumeAtRoot));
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
  const hiddenLabel = (kind: HiddenKind, name: string) =>
    kind === "system_volume"
      ? t("coverage.hiddenSystemVolume", { name })
      : t(hiddenKindLabelKey(kind));
  const thinOptions = THIN_SIZES_GB.map((size) => ({
    value: String(size * BYTES_PER_GB),
    label: t("coverage.thinSize", { size }),
  }));

  const applySpace = (next: VolumeSpaceDetails) => {
    if (mount !== null) {
      queryClient.setQueryData(["snapshots", scanId, mount], next);
    }
    void queryClient.invalidateQueries({ queryKey: ["volumes"] });
    void queryClient.invalidateQueries({ queryKey: ["coverage", scanId] });
    setMutated(true);
  };

  const deleteSnapshot = async (snapshot: LocalSnapshotInfo) => {
    if (mount === null || busySnapshotId !== null) return;
    const confirmed = await confirmDestructive({
      title: t("coverage.snapshotDeleteTitle"),
      message: t("coverage.snapshotDeleteBody", { name: snapshot.name }),
      okLabel: t("coverage.snapshotDeleteConfirm"),
      cancelLabel: t("common.cancel"),
      tone: "danger",
    });
    if (!confirmed) return;
    setBusySnapshotId(snapshot.id);
    try {
      applySpace(await api.snapshotDelete(mount, snapshot.id));
      toast({
        title: t("coverage.snapshotDeleted", { name: snapshot.name }),
        tone: "success",
      });
    } catch (error) {
      toast({
        title: t("coverage.snapshotDeleteError"),
        message: errorMessage(error),
        tone: "danger",
      });
    } finally {
      setBusySnapshotId(null);
    }
  };

  const thinSnapshots = async () => {
    if (mount === null || thinning) return;
    setThinning(true);
    try {
      applySpace(await api.snapshotsThin(mount, thinBytes));
      setThinOpen(false);
      toast({
        title: t("coverage.snapshotsThinned", {
          size: formatBytes(thinBytes, locale),
        }),
        tone: "success",
      });
    } catch (error) {
      toast({
        title: t("coverage.snapshotsThinError"),
        message: errorMessage(error),
        tone: "danger",
      });
    } finally {
      setThinning(false);
    }
  };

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

      {report.hidden.length > 0 || showSnapshots ? (
        <section className="coverage-card">
          <div className="section-heading compact">
            <h3>{t("coverage.hiddenTitle")}</h3>
            <span className="section-count">
              {formatBytes(hiddenTotal, locale)}
            </span>
          </div>
          <p className="coverage-copy">{t("coverage.hiddenHint")}</p>
          {report.hidden.length > 0 ? (
            <>
              <div className="hidden-bar" aria-hidden="true">
                {report.hidden.map((row) => (
                  <span
                    key={`${row.kind}-${row.name}-${row.mount ?? ""}`}
                    className={`hidden-bar-segment hidden-tone-${row.kind}`}
                    style={{ flexGrow: Math.max(0, row.bytes) }}
                  />
                ))}
              </div>
              <dl className="hidden-legend">
                {report.hidden.map((row) => (
                  <div key={`${row.kind}-${row.name}-${row.mount ?? ""}`}>
                    <dt>
                      <span
                        className={`hidden-swatch hidden-tone-${row.kind}`}
                        aria-hidden="true"
                      />
                      <span className="hidden-legend-label">
                        {hiddenLabel(row.kind, row.name)}
                      </span>
                      <span className="hidden-legend-hint">
                        {t(HIDDEN_HINTS[row.kind])}
                      </span>
                    </dt>
                    <dd>{formatBytes(row.bytes, locale)}</dd>
                  </div>
                ))}
              </dl>
            </>
          ) : null}

          {showSnapshots ? (
            <div className="snapshot-section">
              <button
                type="button"
                className="snapshot-toggle"
                aria-expanded={snapshotsOpen}
                aria-controls={snapshotsPanelId}
                onClick={() => setSnapshotsOpen((open) => !open)}
              >
                <ChevronRight
                  size={15}
                  className="snapshot-chevron rtl-flip"
                  aria-hidden="true"
                />
                <span>{t("coverage.snapshotsTitle")}</span>
                {space?.snapshots_bytes != null ? (
                  <span className="section-count">
                    {formatBytes(space.snapshots_bytes, locale)}
                  </span>
                ) : null}
              </button>
              <Collapse open={snapshotsOpen}>
                <div id={snapshotsPanelId} className="snapshot-body">
                  <p className="coverage-copy">{t("coverage.snapshotsHint")}</p>
                  {snapshotsQuery.isError ? (
                    <p className="form-error" role="alert">
                      {t("coverage.snapshotsListError")}
                    </p>
                  ) : snapshotsQuery.isLoading ? (
                    <p className="coverage-copy">
                      <Spinner size={14} /> {t("common.loading")}
                    </p>
                  ) : snapshotRows.length === 0 ? (
                    <p className="coverage-copy">
                      {t("coverage.snapshotsEmpty")}
                    </p>
                  ) : (
                    <ul className="snapshot-list">
                      {snapshotRows.map((snapshot) => (
                        <li key={snapshot.id} className="snapshot-row">
                          <div className="snapshot-main">
                            <span className="snapshot-name" dir="ltr">
                              {snapshot.name || snapshot.id}
                            </span>
                            <span className="snapshot-meta">
                              <span>
                                {snapshot.created_at
                                  ? formatDate(snapshot.created_at, locale)
                                  : t("coverage.snapshotUnknownDate")}
                              </span>
                              <span aria-hidden="true">·</span>
                              <span>
                                {snapshot.bytes !== null
                                  ? formatBytes(snapshot.bytes, locale)
                                  : t("coverage.snapshotSizeUnknown")}
                              </span>
                              <span aria-hidden="true">·</span>
                              <span className="snapshot-state">
                                {snapshot.deletable
                                  ? t("coverage.snapshotDeletable")
                                  : t("coverage.snapshotKept")}
                              </span>
                            </span>
                          </div>
                          {snapshot.deletable && !remote ? (
                            <Button
                              type="button"
                              size="sm"
                              variant="danger-ghost"
                              loading={busySnapshotId === snapshot.id}
                              disabled={busySnapshotId !== null}
                              onClick={() => void deleteSnapshot(snapshot)}
                            >
                              {t("coverage.snapshotDelete")}
                            </Button>
                          ) : null}
                        </li>
                      ))}
                    </ul>
                  )}
                  {macos && !remote ? (
                    <div className="snapshot-actions">
                      <Button
                        type="button"
                        size="sm"
                        variant="subtle"
                        onClick={() => {
                          setThinBytes(THIN_DEFAULT_BYTES);
                          setThinOpen(true);
                        }}
                      >
                        {t("coverage.thinSnapshots")}
                      </Button>
                    </div>
                  ) : null}
                  {mutated ? (
                    <p className="coverage-copy snapshot-note">
                      {t("coverage.snapshotsRescanNote")}
                    </p>
                  ) : null}
                </div>
              </Collapse>
            </div>
          ) : null}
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

      <Dialog.Root
        open={thinOpen}
        onOpenChange={(next) => {
          if (!thinning) setThinOpen(next);
        }}
      >
        <Dialog.Portal>
          <Dialog.Overlay className="dialog-overlay" />
          <Dialog.Content
            className="dialog-content thin-snapshots-dialog"
            {...returnFocus}
          >
            <DialogHeader
              title={t("coverage.thinSnapshots")}
              description={t("coverage.thinSnapshotsBody")}
              actions={<DialogCloseButton />}
            />
            <div className="dialog-body">
              <FormField label={t("coverage.thinSnapshotsSize")}>
                <Select
                  value={String(thinBytes)}
                  onValueChange={(value) => setThinBytes(Number(value))}
                  options={thinOptions}
                  disabled={thinning}
                />
              </FormField>
              <p className="coverage-copy snapshot-thin-hint">
                {t("coverage.thinSnapshotsHint")}
              </p>
            </div>
            <div className="dialog-actions">
              <Dialog.Close asChild>
                <Button type="button" variant="ghost" disabled={thinning}>
                  {t("common.cancel")}
                </Button>
              </Dialog.Close>
              <Button
                type="button"
                variant="danger"
                loading={thinning}
                onClick={() => void thinSnapshots()}
              >
                {t("coverage.thinSnapshotsConfirm")}
              </Button>
            </div>
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>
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
