import {
  AlertTriangle,
  FolderOpen,
  HardDrive,
  RefreshCw,
  ShieldCheck,
  Sparkles,
  Square,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { errorMessage } from "@/lib/errors";
import {
  compactPath,
  formatBytes,
  formatCount,
  formatDuration,
  formatRelative,
  formatSpeed,
} from "@/lib/format";
import { cleanupCategoryKey, cleanupDefinitionKey } from "@/lib/cleanupLabels";
import type { CleanupCategory } from "@/lib/types";
import Page from "@/app/Page";
import CleanupPanel from "./CleanupPanel";
import { categoryIcon } from "./categoryIcons";
import { useSmartCleanup } from "./useSmartCleanup";

import Button from "@/components/Button";
import IconButton from "@/components/IconButton";
import TextButton from "@/components/TextButton";
import Spinner from "@/components/Spinner";
import PageFooter from "@/components/PageFooter";
import PageHeader from "@/components/PageHeader";
/** The categories the first screen explains, in the order it explains them. */
const introCategories: CleanupCategory[] = [
  "developer_artifacts",
  "caches",
  "ai_tools",
  "app_leftovers",
  "system_data",
  "old_downloads",
  "old_files",
  "duplicates",
];

export default function CleanupPage() {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const {
    phase,
    scanId,
    scan,
    cleanup,
    lastSummary,
    homeDir,
    infoLoading,
    busy,
    stopping,
    startHome,
    pickAndStart,
    rescan,
    stop,
    retryCleanup,
  } = useSmartCleanup();

  const summary = scan.data;
  const progress = summary?.progress;
  const roots = summary?.roots.map((root) => root.display_path) ?? [];
  const rootPath = roots.join(", ");
  const singleRoot = roots.length === 1 ? roots[0] : undefined;
  const scope =
    roots.length > 1
      ? t("cleanup.scopeCount", { count: roots.length })
      : singleRoot && !(homeDir && singleRoot === homeDir)
        ? compactPath(singleRoot, 48)
        : t("cleanup.homeFolder");
  const results = phase === "results";
  const hasItems = (cleanup.data?.items.length ?? 0) > 0;
  const startLabel = infoLoading
    ? t("common.loading")
    : busy
      ? t("cleanup.starting")
      : homeDir
        ? t("cleanup.startScan")
        : t("common.chooseFolder");

  return (
    <Page
      className="cleanup-page"
      mode={results ? "fill" : "scroll"}
      header={
        <PageHeader title={t("cleanup.title")} subtitle={t("cleanup.subtitle")}>
          {results && scanId ? (
            <div className="head-actions">
              <Button
                variant={hasItems ? "ghost" : "primary"}
                disabled={busy}
                loading={busy}
                icon={<RefreshCw size={14} />}
                onClick={rescan}
              >
                {t("scan.rescan")}
              </Button>
              <IconButton
                type="button"
                title={t("common.chooseFolder")}
                disabled={busy}
                onClick={pickAndStart}
                label={t("common.chooseFolder")}
              >
                <FolderOpen size={15} />
              </IconButton>
            </div>
          ) : null}
        </PageHeader>
      }
    >
      {phase === "unavailable" ? (
        <section className="cleanup-state">
          <HardDrive size={22} />
          <h2>{t("cleanup.notTauriTitle")}</h2>
          <p>{t("cleanup.notTauriBody")}</p>
        </section>
      ) : null}

      {phase === "idle" ? (
        <section
          className="cleanup-start"
          aria-labelledby="cleanup-start-title"
        >
          <div className="cleanup-start-main">
            <h2 id="cleanup-start-title">{t("cleanup.startTitle")}</h2>
            <p className="cleanup-start-lede">{t("cleanup.startBody")}</p>
            <div className="cleanup-start-actions">
              <Button
                type="button"
                disabled={busy || infoLoading}
                loading={busy}
                icon={<Sparkles size={15} />}
                onClick={startHome}
                variant="primary"
              >
                {startLabel}
              </Button>
              {homeDir ? (
                <TextButton
                  type="button"
                  disabled={busy}
                  onClick={pickAndStart}
                >
                  {t("common.chooseFolder")}
                </TextButton>
              ) : null}
            </div>
          </div>
          <dl className="cleanup-facts">
            <div className="cleanup-fact">
              <dt className="cleanup-fact-label">
                {t("cleanup.lastCheckLabel")}
              </dt>
              {lastSummary ? (
                <>
                  <dd className="cleanup-fact-figure">
                    {formatBytes(lastSummary.bytes, locale)}
                  </dd>
                  <dd className="cleanup-fact-meta">
                    {formatRelative(lastSummary.computed_at, locale)}
                  </dd>
                </>
              ) : (
                <dd className="cleanup-fact-meta">
                  {t("cleanup.noLastCheck")}
                </dd>
              )}
            </div>
            {homeDir ? (
              <div className="cleanup-fact">
                <dt className="cleanup-fact-label">
                  {t("cleanup.scopeLabel")}
                </dt>
                <dd className="cleanup-start-scope">
                  <span
                    className="cleanup-scope-path"
                    dir="ltr"
                    title={homeDir}
                  >
                    {compactPath(homeDir, 48)}
                  </span>
                </dd>
              </div>
            ) : null}
            <div className="cleanup-fact">
              <dt className="cleanup-fact-label">
                {t("cleanup.privacyLabel")}
              </dt>
              <dd className="cleanup-privacy">
                <ShieldCheck size={13} aria-hidden="true" />
                <span>{t("cleanup.scopeNote")}</span>
              </dd>
            </div>
          </dl>
        </section>
      ) : null}

      {phase === "idle" ? (
        <section
          className="cleanup-catalogue"
          aria-labelledby="cleanup-catalogue-title"
        >
          <h2 id="cleanup-catalogue-title">{t("cleanup.catalogueTitle")}</h2>
          <ul className="cleanup-definitions">
            {introCategories.map((category) => {
              const Icon = categoryIcon[category];
              return (
                <li key={category}>
                  <Icon size={15} strokeWidth={1.8} aria-hidden="true" />
                  <div className="cleanup-def-copy">
                    <strong>
                      {t(`cleanup.${cleanupCategoryKey[category]}`)}
                    </strong>
                    <p>{t(`cleanup.${cleanupDefinitionKey[category]}`)}</p>
                  </div>
                </li>
              );
            })}
          </ul>
        </section>
      ) : null}

      {phase === "scanning" ? (
        <section className="cleanup-scan-card" aria-busy="true">
          <div className="cleanup-scan-head">
            <div>
              <h2>{t("cleanup.scanningTitle", { scope })}</h2>
              <p>{t("cleanup.scanningHint")}</p>
            </div>
            <Button
              type="button"
              disabled={stopping}
              onClick={stop}
              variant="danger-ghost"
            >
              {stopping ? <Spinner size={14} /> : <Square size={13} />}
              {t("scan.stop")}
            </Button>
          </div>
          <div className="scan-progress-top">
            <span className="progress-pulse" aria-hidden="true" />
            <span dir="auto">
              {progress?.current_path || t("cleanup.preparing")}
            </span>
            <span className="progress-meta">
              {progress
                ? `${formatDuration(progress.elapsed_ms)} · ${formatSpeed(progress.files_per_sec, locale)}`
                : ""}
            </span>
          </div>
          <div className="progress-sweep" />
          {progress ? (
            <div className="scan-progress-figures">
              <span>
                {t("scan.filesScanned", {
                  count: formatCount(progress.total_files, locale),
                })}
              </span>
              <span>{formatBytes(progress.allocated, locale)}</span>
              <span>
                {t("scan.dirsScanned", {
                  count: formatCount(progress.dirs_visited, locale),
                })}
              </span>
              {progress.errors > 0 ? (
                <span className="warn">
                  {t("scan.errors", { count: progress.errors })}
                </span>
              ) : null}
            </div>
          ) : null}
        </section>
      ) : null}

      {phase === "analyzing" ? (
        <section className="cleanup-state" role="status">
          <Spinner size={22} />
          <h2>{t("cleanup.analyzingTitle")}</h2>
          <p>{t("cleanup.analyzingBody")}</p>
        </section>
      ) : null}

      {phase === "failed" ? (
        <section className="cleanup-state">
          <AlertTriangle size={22} />
          <h2>{t("scan.failed")}</h2>
          <p>{t("cleanup.failedBody")}</p>
          {summary?.error ? (
            <p className="form-error">{summary.error}</p>
          ) : null}
          <div className="state-actions">
            <Button
              type="button"
              disabled={busy}
              onClick={rescan}
              variant="primary"
            >
              <RefreshCw size={14} />
              {t("common.retry")}
            </Button>
            <TextButton type="button" disabled={busy} onClick={pickAndStart}>
              {t("common.chooseFolder")}
            </TextButton>
          </div>
        </section>
      ) : null}

      {phase === "canceled" ? (
        <section className="cleanup-state">
          <Square size={20} />
          <h2>{t("scan.canceled")}</h2>
          <p>{t("cleanup.canceledBody")}</p>
          <div className="state-actions">
            <Button
              type="button"
              disabled={busy}
              onClick={rescan}
              variant="primary"
            >
              <Sparkles size={14} />
              {t("cleanup.startAgain")}
            </Button>
            <TextButton type="button" disabled={busy} onClick={pickAndStart}>
              {t("common.chooseFolder")}
            </TextButton>
          </div>
        </section>
      ) : null}

      {phase === "missing" ? (
        <section className="cleanup-state">
          <HardDrive size={22} />
          <h2>{t("cleanup.missingTitle")}</h2>
          <p>{t("cleanup.missingBody")}</p>
          <div className="state-actions">
            <Button
              type="button"
              disabled={busy}
              onClick={rescan}
              variant="primary"
            >
              <Sparkles size={14} />
              {t("cleanup.startAgain")}
            </Button>
            <TextButton type="button" disabled={busy} onClick={pickAndStart}>
              {t("common.chooseFolder")}
            </TextButton>
          </div>
        </section>
      ) : null}

      {phase === "read-only" ? (
        <section className="cleanup-state">
          <HardDrive size={22} />
          <h2>{t("cleanup.readOnlyTitle")}</h2>
          <p>{t("cleanup.readOnlyBody")}</p>
          <div className="state-actions">
            <Button
              type="button"
              disabled={busy}
              onClick={pickAndStart}
              variant="primary"
            >
              <FolderOpen size={14} />
              {t("common.chooseFolder")}
            </Button>
          </div>
        </section>
      ) : null}

      {phase === "error" ? (
        <section className="cleanup-state">
          <AlertTriangle size={22} />
          <h2>{t("cleanup.errorTitle")}</h2>
          <p>{t("cleanup.errorBody")}</p>
          {cleanup.error ? (
            <p className="form-error">{errorMessage(cleanup.error)}</p>
          ) : null}
          <div className="state-actions">
            <Button
              type="button"
              disabled={cleanup.isFetching}
              onClick={retryCleanup}
              variant="primary"
            >
              {cleanup.isFetching ? (
                <Spinner size={14} />
              ) : (
                <RefreshCw size={14} />
              )}
              {t("common.retry")}
            </Button>
            <TextButton type="button" disabled={busy} onClick={rescan}>
              {t("cleanup.startAgain")}
            </TextButton>
          </div>
        </section>
      ) : null}

      {results && scanId && summary ? (
        <>
          <p className="cleanup-result-meta">
            <HardDrive size={14} aria-hidden="true" />
            <span
              className="cleanup-result-scope"
              title={rootPath}
              dir={
                singleRoot && !(homeDir && singleRoot === homeDir)
                  ? "ltr"
                  : undefined
              }
            >
              {scope}
            </span>
            <span aria-hidden="true">·</span>
            <span>
              {t("cleanup.scannedWhen", {
                when: formatRelative(summary.created_at, locale),
              })}
            </span>
            <span aria-hidden="true">·</span>
            <span>
              {t("cleanup.scannedFiles", {
                count: formatCount(summary.totals.files, locale),
              })}
            </span>
          </p>
          <CleanupPanel scanId={scanId} />
        </>
      ) : null}

      {phase !== "unavailable" ? (
        <PageFooter icon={ShieldCheck} note={t("cleanup.safetyShort")} />
      ) : null}
    </Page>
  );
}
