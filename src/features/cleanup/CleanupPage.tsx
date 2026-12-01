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
import Page from "@/app/Page";
import CleanupPanel from "./CleanupPanel";
import CleanupFrame from "./CleanupFrame";
import { AutomationView, DomainCleanersView } from "./ProCleanupViews";
import { useSmartCleanup } from "./useSmartCleanup";
import { domainCleanersQuery } from "./domainCleanersQuery";
import AccessNotice from "@/features/access/AccessNotice";
import BrandIllustration from "@/components/BrandIllustration";
import ProgressBar from "@/components/ProgressBar";
import Button from "@/components/Button";
import Chip from "@/components/Chip";
import IconButton from "@/components/IconButton";
import PageHeader from "@/components/PageHeader";
import EmptyState from "@/components/EmptyState";
import SegmentedControl from "@/components/SegmentedControl";
import TextButton from "@/components/TextButton";
import Tooltip from "@/components/Tooltip";

type CleanupTab = "smart" | "domains" | "automation";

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
  const smart = tab === "smart" && phase !== "unavailable";
  const sweepStage =
    phase === "idle" || phase === "scanning" || phase === "analyzing";
  const sweepAnimated = phase === "scanning" || phase === "analyzing";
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
      mode={phase !== "unavailable" && tab !== "automation" ? "fill" : "scroll"}
      header={
        <PageHeader
          title={t("cleanup.title")}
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

      {smart ? <AccessNotice variant="inline" /> : null}

      {smart && sweepStage ? (
        <CleanupFrame>
          <section
            className={phase === "idle" ? "cleanup-start" : "cleanup-progress"}
            aria-labelledby={
              phase === "idle"
                ? "cleanup-start-title"
                : phase === "analyzing"
                  ? "cleanup-analyzing-title"
                  : undefined
            }
            aria-label={
              phase === "scanning"
                ? t("cleanup.scanningTitle", { scope })
                : undefined
            }
          >
            <span className="cleanup-start-visual" aria-hidden="true">
              <BrandIllustration kind="sweep" animated={sweepAnimated} />
            </span>

            <div className="cleanup-stage-body">
              {phase === "idle" ? (
                <>
                  <h2 id="cleanup-start-title">{t("cleanup.startTitle")}</h2>
                  <p className="cleanup-start-lede">{t("cleanup.startBody")}</p>
                  {homeDir ? (
                    <Chip className="cleanup-start-scope">
                      <span className="cleanup-start-scope-label">
                        {t("cleanup.scopeLabel")}
                      </span>
                      <Tooltip value={homeDir}>
                        <span
                          className="cleanup-start-scope-path"
                          dir="ltr"
                          tabIndex={0}
                        >
                          {compactPath(homeDir, 48)}
                        </span>
                      </Tooltip>
                    </Chip>
                  ) : null}
                  <div className="cleanup-start-actions">
                    <Button
                      type="button"
                      variant="primary"
                      disabled={busy || infoLoading}
                      loading={busy}
                      onClick={startHome}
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
                </>
              ) : null}

              {phase === "scanning" ? (
                <div className="cleanup-scan-stage" aria-busy="true">
                  <div className="scan-progress-top">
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
                  <div className="scan-progress-figures">
                    {progress ? (
                      <>
                        <span>
                          {t("scan.filesScanned", {
                            count: progress.total_files,
                            formatted: formatCount(
                              progress.total_files,
                              locale,
                            ),
                          })}
                        </span>
                        <span>{formatBytes(progress.allocated, locale)}</span>
                        <span>
                          {t("scan.dirsScanned", {
                            count: progress.dirs_visited,
                            formatted: formatCount(
                              progress.dirs_visited,
                              locale,
                            ),
                          })}
                        </span>
                        {progress.errors > 0 ? (
                          <span className="warn">
                            {t("scan.errors", { count: progress.errors })}
                          </span>
                        ) : null}
                      </>
                    ) : null}
                  </div>
                  <div className="cleanup-scan-actions">
                    <Button
                      type="button"
                      onClick={stop}
                      loading={stopping}
                      variant="danger-ghost"
                    >
                      {t("scan.stop")}
                    </Button>
                  </div>
                </div>
              ) : null}

              {phase === "analyzing" ? (
                <div
                  className="cleanup-analyzing"
                  role="status"
                  aria-busy="true"
                >
                  <h2 id="cleanup-analyzing-title">
                    {t("cleanup.analyzingTitle")}
                  </h2>
                  <p className="cleanup-progress-hint">
                    {t("cleanup.analyzingBody")}
                  </p>
                </div>
              ) : null}
            </div>
          </section>
        </CleanupFrame>
      ) : null}

      {smart && phase === "failed" ? (
        <CleanupFrame>
          <EmptyState
            icon={WarningIcon}
            size="large"
            className="cleanup-stage"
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
        </CleanupFrame>
      ) : null}

      {smart && phase === "canceled" ? (
        <CleanupFrame>
          <EmptyState
            icon={StopIcon}
            size="large"
            className="cleanup-stage"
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
        </CleanupFrame>
      ) : null}

      {smart && phase === "missing" ? (
        <CleanupFrame>
          <EmptyState
            icon={HardDriveIcon}
            size="large"
            className="cleanup-stage"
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
        </CleanupFrame>
      ) : null}

      {smart && phase === "read-only" ? (
        <CleanupFrame>
          <EmptyState
            icon={HardDriveIcon}
            size="large"
            className="cleanup-stage"
            title={t("cleanup.readOnlyTitle")}
            body={t("cleanup.readOnlyBody")}
            action={{
              label: t("common.chooseFolder"),
              primary: true,
              disabled: busy,
              onClick: pickAndStart,
            }}
          />
        </CleanupFrame>
      ) : null}

      {smart && phase === "error" ? (
        <CleanupFrame>
          <EmptyState
            icon={WarningIcon}
            size="large"
            className="cleanup-stage"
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
        </CleanupFrame>
      ) : null}

      {smart && results && scanId && summary ? (
        <>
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
