import { useEffect, useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import {
  FolderOpenIcon,
  HardDriveIcon,
  LaptopIcon,
  StopIcon,
  WarningIcon,
} from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { errorMessage } from "@/lib/errors";
import { scanShare, useSteadyShare } from "@/lib/progress";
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
import { AutomationView, DomainCleanersView } from "./ProCleanupViews";
import { useSmartCleanup } from "./useSmartCleanup";
import { domainCleanersQuery } from "./domainCleanersQuery";
import AccessNotice from "@/features/access/AccessNotice";

import BrandIllustration from "@/components/BrandIllustration";
import ProgressBar from "@/components/ProgressBar";
import Button from "@/components/Button";
import IconButton from "@/components/IconButton";
import TextButton from "@/components/TextButton";
import PageFooter from "@/components/PageFooter";
import PageHeader from "@/components/PageHeader";
import EmptyState from "@/components/EmptyState";
import SegmentedControl from "@/components/SegmentedControl";
import Tooltip from "@/components/Tooltip";
import Chip from "@/components/Chip";

type CleanupTab = "smart" | "domains" | "automation";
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
  const [tab, setTab] = useState<CleanupTab>("smart");
  const {
    phase,
    scanId,
    scan,
    cleanup,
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
  const queryClient = useQueryClient();

  // Start the junk list while the Smart tab is showing, so switching tabs
  // finds it ready instead of waiting on the first answer.
  useEffect(() => {
    void queryClient.prefetchQuery(domainCleanersQuery(false));
  }, [queryClient]);

  const summary = scan.data;
  const progress = summary?.progress;
  const share = useSteadyShare(scanShare(progress), scanId);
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
      mode={
        (tab === "smart" && results) ||
        (phase !== "unavailable" && tab === "domains")
          ? "fill"
          : "scroll"
      }
      footer={
        phase !== "unavailable" ? (
          <PageFooter note={t("cleanup.safetyShort")} />
        ) : undefined
      }
      header={
        <PageHeader
          title={t("cleanup.title")}
          subtitle={t("cleanup.subtitle")}
          actions={
            <>
              {tab === "smart" && results && scanId ? (
                <>
                  <Button
                    variant={hasItems ? "ghost" : "primary"}
                    disabled={busy}
                    loading={busy}
                    onClick={rescan}
                  >
                    {t("scan.rescan")}
                  </Button>
                  <IconButton
                    type="button"
                    disabled={busy}
                    onClick={pickAndStart}
                    label={t("common.chooseFolder")}
                  >
                    <FolderOpenIcon />
                  </IconButton>
                </>
              ) : null}
              {phase !== "unavailable" ? (
                <SegmentedControl
                  label={t("cleanup.viewSwitcherLabel")}
                  value={tab}
                  onChange={setTab}
                  options={[
                    { value: "smart", label: t("cleanup.tabSmart") },
                    { value: "domains", label: t("cleanup.tabDomains") },
                    { value: "automation", label: t("cleanup.tabAutomation") },
                  ]}
                />
              ) : null}
            </>
          }
        />
      }
    >
      {phase === "unavailable" ? (
        <EmptyState
          icon={LaptopIcon}
          size="large"
          title={t("errors.notTauri")}
          body={t("errors.notTauriBody")}
        />
      ) : null}

      {phase !== "unavailable" && tab === "domains" ? (
        <DomainCleanersView />
      ) : null}

      {phase !== "unavailable" && tab === "automation" ? (
        <AutomationView />
      ) : null}

      {tab === "smart" && phase === "idle" ? (
        <section
          className="cleanup-start"
          aria-labelledby="cleanup-start-title"
        >
          <div className="cleanup-start-main">
            {homeDir ? (
              <Chip className="cleanup-scope-chip">
                <span className="cleanup-scope-tag">
                  {t("cleanup.scopeLabel")}
                </span>
                <Tooltip value={homeDir}>
                  <span className="cleanup-scope-path" dir="ltr" tabIndex={0}>
                    {compactPath(homeDir, 48)}
                  </span>
                </Tooltip>
              </Chip>
            ) : null}
            <h2 id="cleanup-start-title">{t("cleanup.startTitle")}</h2>
            <p className="cleanup-start-lede">{t("cleanup.startBody")}</p>
            <div className="cleanup-start-actions">
              <Button
                type="button"
                disabled={busy || infoLoading}
                loading={busy}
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
          <div className="cleanup-start-visual" aria-hidden="true">
            <BrandIllustration kind="sweep" />
          </div>
        </section>
      ) : null}

      {tab === "smart" && phase === "idle" ? (
        <AccessNotice variant="inline" />
      ) : null}

      {tab === "smart" && phase === "idle" ? (
        <section
          className="cleanup-catalogue"
          aria-labelledby="cleanup-catalogue-title"
        >
          <h2 id="cleanup-catalogue-title">{t("cleanup.catalogueTitle")}</h2>
          <ul className="cleanup-definitions">
            {introCategories.map((category) => {
              return (
                <li key={category}>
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

      {tab === "smart" && phase === "scanning" ? (
        <section className="cleanup-scan-card" aria-busy="true">
          <div className="cleanup-scan-head">
            <div>
              <h2>{t("cleanup.scanningTitle", { scope })}</h2>
              <p>{t("cleanup.scanningHint")}</p>
            </div>
            <Button
              type="button"
              onClick={stop}
              loading={stopping}
              variant="danger-ghost"
            >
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
          <ProgressBar
            className="scan-progress-bar"
            value={share ?? 0}
            label={t("scan.progress")}
          />
          {progress ? (
            <div className="scan-progress-figures">
              <span>
                {t("scan.filesScanned", {
                  count: progress.total_files,
                  formatted: formatCount(progress.total_files, locale),
                })}
              </span>
              <span>{formatBytes(progress.allocated, locale)}</span>
              <span>
                {t("scan.dirsScanned", {
                  count: progress.dirs_visited,
                  formatted: formatCount(progress.dirs_visited, locale),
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

      {tab === "smart" && phase === "analyzing" ? (
        <EmptyState
          busy
          size="large"
          surface="card"
          title={t("cleanup.analyzingTitle")}
          body={t("cleanup.analyzingBody")}
        />
      ) : null}

      {tab === "smart" && phase === "failed" ? (
        <EmptyState
          icon={WarningIcon}
          size="large"
          surface="card"
          title={t("scan.failed")}
          body={t("cleanup.failedBody")}
          detail={summary?.error ?? undefined}
          action={{
            label: t("common.retry"),
            primary: true,
            disabled: busy,
            onClick: rescan,
          }}
          secondaryAction={{
            label: t("common.chooseFolder"),
            disabled: busy,
            onClick: pickAndStart,
          }}
        />
      ) : null}

      {tab === "smart" && phase === "canceled" ? (
        <EmptyState
          icon={StopIcon}
          size="large"
          surface="card"
          title={t("scan.canceled")}
          body={t("cleanup.canceledBody")}
          action={{
            label: t("cleanup.startAgain"),
            primary: true,
            disabled: busy,
            onClick: rescan,
          }}
          secondaryAction={{
            label: t("common.chooseFolder"),
            disabled: busy,
            onClick: pickAndStart,
          }}
        />
      ) : null}

      {tab === "smart" && phase === "missing" ? (
        <EmptyState
          icon={HardDriveIcon}
          size="large"
          surface="card"
          title={t("cleanup.missingTitle")}
          body={t("cleanup.missingBody")}
          action={{
            label: t("cleanup.startAgain"),
            primary: true,
            disabled: busy,
            onClick: rescan,
          }}
          secondaryAction={{
            label: t("common.chooseFolder"),
            disabled: busy,
            onClick: pickAndStart,
          }}
        />
      ) : null}

      {tab === "smart" && phase === "read-only" ? (
        <EmptyState
          icon={HardDriveIcon}
          size="large"
          surface="card"
          title={t("cleanup.readOnlyTitle")}
          body={t("cleanup.readOnlyBody")}
          action={{
            label: t("common.chooseFolder"),
            primary: true,
            disabled: busy,
            onClick: pickAndStart,
          }}
        />
      ) : null}

      {tab === "smart" && phase === "error" ? (
        <EmptyState
          icon={WarningIcon}
          size="large"
          surface="card"
          title={t("cleanup.errorTitle")}
          body={t("cleanup.errorBody")}
          detail={cleanup.error ? errorMessage(cleanup.error) : undefined}
          action={{
            label: t("common.retry"),
            primary: true,
            loading: cleanup.isFetching,
            onClick: retryCleanup,
          }}
          secondaryAction={{
            label: t("cleanup.startAgain"),
            disabled: busy,
            onClick: rescan,
          }}
        />
      ) : null}

      {tab === "smart" && results && scanId && summary ? (
        <>
          <AccessNotice variant="inline" />
          <p className="cleanup-result-meta">
            <Tooltip value={rootPath}>
              <span
                tabIndex={0}
                className="cleanup-result-scope"
                dir={
                  singleRoot && !(homeDir && singleRoot === homeDir)
                    ? "ltr"
                    : undefined
                }
              >
                {scope}
              </span>
            </Tooltip>
            <span aria-hidden="true">·</span>
            <span>
              {t("cleanup.scannedWhen", {
                when: formatRelative(summary.created_at, locale),
              })}
            </span>
            <span aria-hidden="true">·</span>
            <span>
              {t("cleanup.scannedFiles", {
                count: summary.totals.files,
                formatted: formatCount(summary.totals.files, locale),
              })}
            </span>
          </p>
          <CleanupPanel scanId={scanId} />
        </>
      ) : null}
    </Page>
  );
}
