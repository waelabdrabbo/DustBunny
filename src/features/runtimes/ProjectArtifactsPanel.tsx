import { useCallback, useEffect, useMemo, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  ArrowsClockwiseIcon,
  FolderOpenIcon,
  PackageIcon,
  SortAscendingIcon,
  XIcon,
} from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { api, isTauri, onProjectArtifactsProgress } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { useFeedback } from "@/lib/feedback";
import { useSteadyShare } from "@/lib/progress";
import { useAppStore } from "@/lib/store";
import {
  cn,
  compactPath,
  formatBytes,
  formatCount,
  formatDuration,
  formatRelative,
  pluralize,
} from "@/lib/format";
import { useRevealLabel } from "@/lib/useNativeLabels";
import type {
  DeleteMode,
  ProjectArtifactKind,
  ProjectSweepProgress,
} from "@/lib/types";
import BrandIllustration from "@/components/BrandIllustration";
import Button from "@/components/Button";
import Checkbox from "@/components/Checkbox";
import Chip, { ChipButton } from "@/components/Chip";
import CleanupResultDialog, {
  type CleanupResultSummary,
} from "@/components/CleanupResultDialog";
import DeleteReviewDialog, {
  type DeleteReviewGroup,
  type DeleteReviewItem,
} from "@/components/DeleteReviewDialog";
import EmptyState from "@/components/EmptyState";
import IconButton from "@/components/IconButton";
import ProgressBar from "@/components/ProgressBar";
import SearchField from "@/components/SearchField";
import SectionFeedback from "@/components/SectionFeedback";
import Select from "@/components/Select";
import SelectionBar, {
  SelectionSummary,
  SelectionSummaryMark,
} from "@/components/SelectionBar";
import SizeFigure from "@/components/SizeFigure";
import Spinner from "@/components/Spinner";
import Tag from "@/components/Tag";
import TextButton from "@/components/TextButton";
import Toolbar from "@/components/Toolbar";
import Tooltip from "@/components/Tooltip";

type SortMode = "stale" | "size";
type KindFilter = "all" | ProjectArtifactKind;

function projectSweepShare(
  progress: ProjectSweepProgress | null,
): number | null {
  if (!progress) return null;
  if (progress.phase === "sizing" && progress.artifacts_found > 0) {
    return 0.4 + 0.6 * (progress.artifacts_sized / progress.artifacts_found);
  }
  const rootsTotal = Math.max(1, progress.roots_total);
  const inCurrentRoot = progress.dirs_visited / (progress.dirs_visited + 40);
  const walked = Math.min(
    rootsTotal,
    progress.roots_done + inCurrentRoot * 0.8,
  );
  return 0.4 * (walked / rootsTotal);
}

export default function ProjectArtifactsPanel() {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const revealLabel = useRevealLabel();
  const { notifySection } = useFeedback();
  const queryClient = useQueryClient();

  const scanRoots = useAppStore((state) => state.projectArtifactsRoots);
  const setScanRoots = useAppStore((state) => state.setProjectArtifactsRoots);
  const [picking, setPicking] = useState(false);
  const [sweepRun, setSweepRun] = useState(0);
  const [progress, setProgress] = useState<ProjectSweepProgress | null>(null);
  const [search, setSearch] = useState("");
  const [kindFilter, setKindFilter] = useState<KindFilter>("all");
  const [sortMode, setSortMode] = useState<SortMode>("stale");
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [reviewOpen, setReviewOpen] = useState(false);
  const [resultSummary, setResultSummary] =
    useState<CleanupResultSummary | null>(null);
  const [resultOpen, setResultOpen] = useState(false);

  const info = useQuery({
    queryKey: ["appInfo"],
    queryFn: api.appInfo,
    enabled: isTauri(),
  });
  const homeDir = info.data?.home_dir ?? null;

  const started = scanRoots !== null;
  const customRoots = scanRoots && scanRoots.length > 0 ? scanRoots : null;

  const sweep = useQuery({
    queryKey: ["projectArtifacts", scanRoots],
    queryFn: () => api.runtimesSweepProjects(customRoots),
    enabled: started,
  });

  useEffect(() => {
    if (!isTauri()) return;
    let active = true;
    let unlisten: (() => void) | undefined;
    void onProjectArtifactsProgress((event) => {
      if (active) setProgress(event);
    })
      .then((fn) => {
        if (active) unlisten = fn;
        else fn();
      })
      .catch((error) => console.warn("event listener unavailable", error));
    return () => {
      active = false;
      unlisten?.();
    };
  }, []);

  const stop = useMutation({
    mutationFn: () => api.runtimesCancelProjectSweep(),
    onError: (err) => {
      notifySection("project-artifacts-clean", {
        tone: "error",
        title: t("errors.generic"),
        message: errorMessage(err),
      });
    },
  });

  const share = useSteadyShare(projectSweepShare(progress), String(sweepRun));

  const allArtifacts = useMemo(
    () => sweep.data?.artifacts ?? [],
    [sweep.data?.artifacts],
  );

  const visible = useMemo(() => {
    const query = search.trim().toLowerCase();
    const list = allArtifacts.filter((item) => {
      if (kindFilter !== "all" && item.kind !== kindFilter) return false;
      if (!query) return true;
      return (
        item.project_name.toLowerCase().includes(query) ||
        item.artifact_path.toLowerCase().includes(query) ||
        item.artifact_name.toLowerCase().includes(query)
      );
    });
    return [...list].sort((a, b) =>
      sortMode === "size"
        ? b.bytes - a.bytes || a.project_mtime - b.project_mtime
        : a.project_mtime - b.project_mtime || b.bytes - a.bytes,
    );
  }, [allArtifacts, search, kindFilter, sortMode]);

  const selectedItems = useMemo(
    () => visible.filter((item) => selected.has(item.id)),
    [visible, selected],
  );
  const selectedBytes = useMemo(
    () => selectedItems.reduce((sum, item) => sum + item.bytes, 0),
    [selectedItems],
  );
  const allVisibleSelected =
    visible.length > 0 && selectedItems.length === visible.length;
  const someVisibleSelected = selectedItems.length > 0 && !allVisibleSelected;

  const toggle = useCallback((id: string) => {
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  }, []);

  const toggleAllVisible = useCallback(
    (on: boolean) => {
      setSelected((prev) => {
        const next = new Set(prev);
        for (const item of visible) {
          if (on) next.add(item.id);
          else next.delete(item.id);
        }
        return next;
      });
    },
    [visible],
  );

  const startDefaultScan = () => {
    setProgress(null);
    setSweepRun((n) => n + 1);
    setSelected(new Set());
    setScanRoots([]);
  };

  const restartScan = () => {
    setProgress(null);
    setSweepRun((n) => n + 1);
    void sweep.refetch();
  };

  const chooseFolder = async () => {
    if (picking) return;
    setPicking(true);
    try {
      const picked = await api.pickFolder(t("common.chooseFolder"));
      if (picked) {
        setProgress(null);
        setSweepRun((n) => n + 1);
        setScanRoots([picked]);
        setSelected(new Set());
      }
    } catch (err) {
      notifySection("project-artifacts-clean", {
        tone: "error",
        title: t("errors.generic"),
        message: errorMessage(err),
      });
    } finally {
      setPicking(false);
    }
  };

  const totalArtifactBytes = useMemo(
    () => allArtifacts.reduce((sum, item) => sum + item.bytes, 0),
    [allArtifacts],
  );

  const reviewItems = useMemo<DeleteReviewItem[]>(
    () =>
      selectedItems.map((item) => ({
        key: item.id,
        path: item.artifact_path,
        display: `${item.project_name} / ${item.artifact_name}`,
        safety: "safe",
        tag: <Tag tone="quiet">{item.artifact_name}</Tag>,
        size: formatBytes(item.bytes, locale),
      })),
    [locale, selectedItems],
  );

  const reviewGroups = useMemo<DeleteReviewGroup[]>(() => {
    const map = new Map<
      string,
      { name: string; path: string; items: typeof selectedItems }
    >();
    for (const item of selectedItems) {
      const key = item.project_path || item.project_name;
      const entry = map.get(key) ?? {
        name: item.project_name,
        path: item.project_path,
        items: [],
      };
      entry.items.push(item);
      map.set(key, entry);
    }
    return [...map.entries()].map(([key, group]) => {
      const bytes = group.items.reduce((sum, item) => sum + item.bytes, 0);
      return {
        key,
        title: group.name,
        subtitle: group.path ? (
          <span dir="ltr">{compactPath(group.path, 48)}</span>
        ) : undefined,
        visual: (
          <span className="review-group-mark" aria-hidden="true">
            <PackageIcon size={16} />
          </span>
        ),
        size: formatBytes(bytes, locale),
        items: group.items.map((item) => ({
          key: item.id,
          path: item.artifact_path,
          display: `${item.project_name} / ${item.artifact_name}`,
          safety: "safe",
          tag: <Tag tone="quiet">{item.artifact_name}</Tag>,
          size: formatBytes(item.bytes, locale),
        })),
      };
    });
  }, [locale, selectedItems]);

  const clean = useMutation({
    mutationFn: ({ mode }: { mode: DeleteMode }) =>
      api.runtimesCleanProjectArtifacts(
        selectedItems.map((i) => i.artifact_path),
        mode,
        true,
      ),
    onSuccess: (res, { mode }) => {
      setReviewOpen(false);
      setSelected(new Set());
      setResultSummary({
        title: t("runtimes.projectsCleanedTitle"),
        removed: res.removed,
        failed: res.failed,
        bytes: res.bytes,
        beforeBytes: totalArtifactBytes,
        mode,
        errors: res.errors,
      });
      setResultOpen(true);
      void queryClient.invalidateQueries({ queryKey: ["projectArtifacts"] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupActivity"] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupJournal"] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupReceipts"] });
    },
    onError: () => {},
  });

  const openReview = () => {
    if (selectedItems.length === 0 || clean.isPending) return;
    clean.reset();
    setReviewOpen(true);
  };

  const canceled = Boolean(sweep.data?.canceled);
  const scanning =
    started && (sweep.isLoading || (sweep.isFetching && canceled));
  const sweepStage = !started || scanning;
  const scope =
    customRoots && customRoots.length === 1
      ? compactPath(customRoots[0]!, 48)
      : t("cleanup.homeFolder");
  const filtered = Boolean(search.trim()) || kindFilter !== "all";
  const hasMatches =
    started && !scanning && !canceled && !sweep.isError && visible.length > 0;

  if (sweepStage) {
    return (
      <div className="runtimes-view">
        <section
          className="runtimes-panel"
          aria-label={
            scanning
              ? t("cleanup.scanningTitle", { scope })
              : t("runtimes.tabProjects")
          }
          aria-busy={scanning || undefined}
        >
          <div className={scanning ? "cleanup-progress" : "cleanup-start"}>
            <span className="cleanup-start-visual" aria-hidden="true">
              <BrandIllustration kind="dev-runtimes" animated={scanning} />
            </span>
            <div className="cleanup-stage-body">
              {!started ? (
                <>
                  <h2 id="projects-start-title">
                    {t("runtimes.projectsStartTitle")}
                  </h2>
                  <p className="cleanup-start-lede">
                    {t("runtimes.projectsStartBody")}
                  </p>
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
                      disabled={picking}
                      onClick={startDefaultScan}
                    >
                      {t("runtimes.projectsStartScan")}
                    </Button>
                    <TextButton
                      type="button"
                      disabled={picking}
                      onClick={() => void chooseFolder()}
                    >
                      {t("common.chooseFolder")}
                    </TextButton>
                  </div>
                </>
              ) : (
                <div className="cleanup-scan-stage" aria-busy="true">
                  <div className="scan-progress-top">
                    <span dir="auto">
                      {progress?.current_path
                        ? compactPath(progress.current_path, 72)
                        : t("cleanup.preparing")}
                    </span>
                    <span className="progress-meta">
                      {progress ? formatDuration(progress.elapsed_ms) : ""}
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
                          {t("scan.dirsScanned", {
                            count: progress.dirs_visited,
                            formatted: formatCount(
                              progress.dirs_visited,
                              locale,
                            ),
                          })}
                        </span>
                        {progress.artifacts_found > 0 ? (
                          <span>
                            {t(
                              pluralize(
                                progress.artifacts_found,
                                "cleanup.itemCountOne",
                                "cleanup.itemCountMany",
                              ),
                              {
                                count: formatCount(
                                  progress.artifacts_found,
                                  locale,
                                ),
                              },
                            )}
                          </span>
                        ) : null}
                        {progress.total_bytes > 0 ? (
                          <span>
                            {formatBytes(progress.total_bytes, locale)}
                          </span>
                        ) : null}
                      </>
                    ) : null}
                  </div>
                  <div className="cleanup-scan-actions">
                    <Button
                      type="button"
                      onClick={() => stop.mutate()}
                      loading={stop.isPending}
                      variant="danger-ghost"
                    >
                      {t("scan.stop")}
                    </Button>
                  </div>
                </div>
              )}
            </div>
            <SectionFeedback anchor="project-artifacts-clean" />
          </div>
        </section>
      </div>
    );
  }

  if (canceled) {
    return (
      <div className="runtimes-view">
        <section
          className="runtimes-panel"
          aria-label={t("runtimes.tabProjects")}
        >
          <EmptyState
            illustration={<BrandIllustration kind="error" />}
            size="large"
            className="cleanup-stage"
            title={t("scan.canceled")}
            body={t("cleanup.canceledBody")}
            action={{
              label: t("cleanup.startAgain"),
              primary: true,
              disabled: picking,
              onClick: restartScan,
            }}
            secondaryAction={{
              label: t("common.chooseFolder"),
              disabled: picking,
              onClick: () => void chooseFolder(),
            }}
          />
        </section>
      </div>
    );
  }

  return (
    <div className="runtimes-view">
      <section
        className="runtimes-panel"
        aria-label={t("runtimes.tabProjects")}
      >
        <Toolbar className="runtimes-panel-head">
          <SearchField
            containerClassName="cleanup-search"
            value={search}
            onChange={setSearch}
            placeholder={t("runtimes.projectsSearchPlaceholder")}
            label={t("runtimes.projectsSearchPlaceholder")}
            clearLabel={t("common.clear")}
          />
          <div className="runtimes-panel-controls">
            <Select
              className="compact"
              aria-label={t("runtimes.projectsFilterKind")}
              value={kindFilter}
              onValueChange={(v) => setKindFilter(v as KindFilter)}
              options={[
                { value: "all", label: t("runtimes.categoryAll") },
                { value: "node_modules", label: "node_modules" },
                { value: "rust_target", label: "Rust target/" },
                { value: "python_venv", label: "Python .venv" },
                { value: "next_build", label: "Next.js .next" },
                { value: "gradle_build", label: "Gradle build/" },
              ]}
            />
            <Select
              className="compact"
              icon={SortAscendingIcon}
              aria-label={t("runtimes.projectsSortLabel")}
              value={sortMode}
              onValueChange={(v) => setSortMode(v as SortMode)}
              options={[
                { value: "stale", label: t("runtimes.projectsSortStale") },
                { value: "size", label: t("runtimes.sortSize") },
              ]}
            />
            {customRoots && customRoots.length > 0 ? (
              <ChipButton
                type="button"
                aria-label={t("common.clear")}
                onClick={() => {
                  setProgress(null);
                  setSweepRun((n) => n + 1);
                  setScanRoots([]);
                  setSelected(new Set());
                }}
              >
                <span dir="ltr">{compactPath(customRoots[0]!, 28)}</span>
                <XIcon size={12} aria-hidden="true" />
              </ChipButton>
            ) : null}
            <IconButton
              type="button"
              size="sm"
              label={t("common.chooseFolder")}
              onClick={() => void chooseFolder()}
            >
              <FolderOpenIcon />
            </IconButton>
            <IconButton
              type="button"
              size="sm"
              label={t("runtimes.refresh")}
              disabled={sweep.isFetching}
              onClick={() => {
                void sweep.refetch().then((result) => {
                  if (!result.error) {
                    notifySection("project-artifacts-refresh", {
                      tone: "success",
                      message: t("runtimes.projectsRefreshed"),
                    });
                  }
                });
              }}
            >
              {sweep.isFetching ? (
                <Spinner size={12} />
              ) : (
                <ArrowsClockwiseIcon />
              )}
            </IconButton>
          </div>
        </Toolbar>

        {hasMatches ? (
          <header className="runtimes-section-head runtimes-panel-title">
            <h2 id="runtimes-projects-heading">{t("runtimes.tabProjects")}</h2>
            <div className="runtimes-section-actions">
              <label className="runtimes-bulk">
                <Checkbox
                  checked={allVisibleSelected}
                  indeterminate={someVisibleSelected}
                  onChange={() => toggleAllVisible(!allVisibleSelected)}
                  aria-label={t("runtimes.selectAllIn", {
                    section: t("runtimes.tabProjects"),
                  })}
                />
                <span>{t("common.all")}</span>
              </label>
            </div>
          </header>
        ) : null}

        <div className="runtimes-scroll">
          {sweep.isError ? (
            <EmptyState
              size="large"
              illustration={<BrandIllustration kind="error" />}
              title={t("errors.generic")}
              body={errorMessage(sweep.error)}
              action={{
                label: t("common.retry"),
                primary: true,
                onClick: () => void sweep.refetch(),
              }}
            />
          ) : visible.length === 0 ? (
            filtered && allArtifacts.length > 0 ? (
              <EmptyState
                size="large"
                illustration={<BrandIllustration kind="search-empty" />}
                title={t("runtimes.noMatches")}
                action={{
                  label: t("apps.clearFilters"),
                  onClick: () => {
                    setSearch("");
                    setKindFilter("all");
                  },
                }}
              />
            ) : (
              <EmptyState
                size="large"
                illustration={<BrandIllustration kind="dev-runtimes" />}
                title={t("runtimes.projectsEmptyTitle")}
                body={t("runtimes.projectsEmptyBody")}
                action={{
                  label: t("common.chooseFolder"),
                  onClick: () => void chooseFolder(),
                }}
              />
            )
          ) : (
            <ul
              className="runtimes-list"
              aria-labelledby="runtimes-projects-heading"
            >
              {visible.map((item) => {
                const checked = selected.has(item.id);
                const when =
                  item.project_mtime > 0
                    ? formatRelative(
                        new Date(item.project_mtime * 1000).toISOString(),
                        locale,
                      )
                    : null;
                return (
                  <li
                    key={item.id}
                    className={cn("runtimes-row", checked && "is-selected")}
                  >
                    <label className="runtimes-row-check">
                      <Checkbox
                        checked={checked}
                        onChange={() => toggle(item.id)}
                        aria-label={`${item.project_name} ${item.artifact_name}`}
                      />
                    </label>
                    <button
                      type="button"
                      className="runtimes-row-main"
                      aria-pressed={checked}
                      onClick={() => toggle(item.id)}
                    >
                      <span className="runtimes-row-copy">
                        <span className="runtimes-row-title">
                          <strong dir="auto">{item.project_name}</strong>
                          <Tag tone="quiet">{item.artifact_name}</Tag>
                        </span>
                        <span className="runtimes-row-meta">
                          <span dir="ltr">
                            {compactPath(item.artifact_path, 76)}
                          </span>
                          {when ? (
                            <span dir="auto">
                              {t("runtimes.modified", { when })}
                            </span>
                          ) : null}
                        </span>
                      </span>
                      <SizeFigure
                        className="runtimes-row-size"
                        value={formatBytes(item.bytes, locale)}
                      />
                    </button>
                    <span className="runtimes-row-action">
                      <IconButton
                        type="button"
                        size="sm"
                        label={revealLabel}
                        onClick={() =>
                          void api.revealPath(item.artifact_path).catch((err) =>
                            notifySection("project-artifacts-refresh", {
                              tone: "error",
                              message: errorMessage(err),
                            }),
                          )
                        }
                      >
                        <FolderOpenIcon size={14} />
                      </IconButton>
                    </span>
                  </li>
                );
              })}
            </ul>
          )}
        </div>

        <SectionFeedback anchor="project-artifacts-clean" />
        <SectionFeedback anchor="project-artifacts-refresh" />

        <SelectionBar
          className="runtimes-footer"
          label={
            selectedItems.length > 0
              ? undefined
              : allArtifacts.length > 0
                ? t(
                    pluralize(
                      allArtifacts.length,
                      "cleanup.itemCountOne",
                      "cleanup.itemCountMany",
                    ),
                    { count: formatCount(allArtifacts.length, locale) },
                  )
                : undefined
          }
          value={
            selectedItems.length > 0
              ? formatBytes(selectedBytes, locale)
              : allArtifacts.length > 0
                ? formatBytes(totalArtifactBytes, locale)
                : undefined
          }
          hint={
            selectedItems.length > 0 ? (
              <SelectionSummary
                locale={locale}
                items={selectedItems.map((item) => ({
                  id: item.id,
                  name: item.project_name,
                  icon: (
                    <SelectionSummaryMark>
                      <PackageIcon size={12} />
                    </SelectionSummaryMark>
                  ),
                }))}
              />
            ) : (
              t("cleanup.selectHint")
            )
          }
        >
          {selectedItems.length > 0 ? (
            <>
              <Button
                type="button"
                size="sm"
                variant="ghost"
                disabled={clean.isPending}
                onClick={() => setSelected(new Set())}
              >
                {t("common.clear")}
              </Button>
              <Button
                type="button"
                size="sm"
                variant="primary"
                disabled={clean.isPending}
                loading={clean.isPending}
                onClick={openReview}
              >
                {t("cleanup.review")}
              </Button>
            </>
          ) : null}
        </SelectionBar>
      </section>
      <DeleteReviewDialog
        open={reviewOpen}
        onOpenChange={(next) => {
          if (!next) clean.reset();
          setReviewOpen(next);
        }}
        items={reviewItems}
        groups={reviewGroups}
        totalBytes={selectedBytes}
        error={clean.isError ? errorMessage(clean.error) : null}
        executing={clean.isPending}
        onExecute={(mode) => clean.mutate({ mode })}
      />
      <CleanupResultDialog
        open={resultOpen}
        onOpenChange={setResultOpen}
        summary={resultSummary}
      />
    </div>
  );
}
