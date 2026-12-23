import {
  Fragment,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  ArrowsClockwiseIcon,
  BroomIcon,
  ChartPieSliceIcon,
  CircleHalfIcon,
  DatabaseIcon,
  FileIcon,
  FolderIcon,
  GearSixIcon,
  LinkIcon,
  PackageIcon,
  PulseIcon,
  ScanIcon,
  SlidersHorizontalIcon,
  SparkleIcon,
  SquaresFourIcon,
  WarningIcon,
  XIcon,
} from "@phosphor-icons/react";
import { useResolvedTheme } from "@/lib/useResolvedTheme";
import { scanShare, useSteadyShare } from "@/lib/progress";
import { useSearchHost } from "./searchHost";
import { useTranslation } from "react-i18next";
import { api } from "@/lib/api";
import { errorMessage, isSupersededError } from "@/lib/errors";
import {
  cn,
  formatBytes,
  formatCount,
  formatRelative,
  shortName,
} from "@/lib/format";
import { matchesModifier } from "@/lib/platform";
import { useModifierLabel, useRevealLabel } from "@/lib/useNativeLabels";
import { copyPath } from "@/lib/clipboard";
import { folderFilter } from "@/lib/search";
import {
  indexFreshnessTimestamp,
  isIndexStatusStale,
} from "@/lib/indexFreshness";
import { useAppStore } from "@/lib/store";
import { useFeedbackState } from "@/lib/feedback";
import { useRowFeedback } from "@/lib/useRowFeedback";
import { usePresence } from "@/lib/usePresence";
import { useAnimatedHeight } from "@/lib/useAnimatedHeight";
import SearchField from "@/components/SearchField";
import ProgressBar from "@/components/ProgressBar";
import Notice from "@/components/Notice";
import Tag from "@/components/Tag";
import { LiveMark } from "@/components/LiveMark";
import {
  clearRecentSearches,
  readRecentSearches,
  recordRecentSearch,
  type RecentSearch,
} from "@/lib/recentSearches";
import ContextMenu, { type ContextMenuEntry } from "@/components/ContextMenu";
import EmptyState from "@/components/EmptyState";
import RowFeedback from "@/components/RowFeedback";
import SectionFeedback from "@/components/SectionFeedback";
import type {
  HistoryEntry,
  IndexStatus,
  SearchHit,
  SearchResponse,
  SearchSource,
} from "@/lib/types";

import BrandIllustration from "@/components/BrandIllustration";
import Button from "@/components/Button";
import SegmentedControl from "@/components/SegmentedControl";
import IconButton from "@/components/IconButton";
import TextButton from "@/components/TextButton";
import Tooltip from "@/components/Tooltip";
import Spinner from "@/components/Spinner";
import DialogShell from "@/components/DialogShell";
import InlineLoading from "@/components/InlineLoading";
import SizeFigure from "@/components/SizeFigure";
import RowMark from "@/components/RowMark";
import Kbd from "@/components/Kbd";
import { ChipButton } from "@/components/Chip";
function kindKey(hit: SearchHit): string {
  if (hit.is_dir || hit.kind === "dir") return "search.kindFolder";
  if (hit.kind === "symlink") return "search.kindSymlink";
  if (hit.kind === "file") return "search.kindFile";
  return "search.kindOther";
}

function useDebounced<T>(value: T, delay: number): T {
  const [debounced, setDebounced] = useState(value);
  useEffect(() => {
    const timer = window.setTimeout(() => setDebounced(value), delay);
    return () => window.clearTimeout(timer);
  }, [value, delay]);
  return debounced;
}

export default function SearchOverlay() {
  const open = useAppStore((state) => state.searchOpen);
  const host = useSearchHost();
  const { present } = usePresence(open, host.panel ? 0 : 180);
  if (host.panel ? !open : !present) return null;
  return <SearchOverlayContent open={open} />;
}

function SearchOverlayContent({ open }: { open: boolean }) {
  const { t, i18n } = useTranslation();
  const setOpen = useAppStore((state) => state.setSearchOpen);
  const activeScanId = useAppStore((state) => state.activeScanId);
  const searchSeed = useAppStore((state) => state.searchSeed);
  const searchSourceHint = useAppStore((state) => state.searchSourceHint);
  const searchFolder = useAppStore((state) => state.searchFolder);
  const setSearchSeed = useAppStore((state) => state.setSearchSeed);
  const feedback = useFeedbackState();
  const rows = useRowFeedback<number>();
  const host = useSearchHost();
  const queryClient = useQueryClient();
  const [query, setQuery] = useState("");
  const [scope, setScope] = useState<string | null>(null);
  const [active, setActive] = useState(0);
  const navByKeyboardRef = useRef(false);
  const [source, setSource] = useState<SearchSource>(() => {
    if (host.panel) return "index";
    if (searchSourceHint) return searchSourceHint;
    if (activeScanId) return "scan";
    const cachedHistory = queryClient.getQueryData<HistoryEntry[]>(["history"]);
    if (cachedHistory?.some((scan) => scan.available)) return "scan";
    const cachedIndex = queryClient.getQueryData<IndexStatus>(["indexStatus"]);
    if (cachedHistory && cachedIndex?.state === "ready") return "index";
    return "scan";
  });
  const [recent, setRecent] = useState<RecentSearch[]>([]);
  const inputRef = useRef<HTMLInputElement>(null);
  const dialogRef = useAnimatedHeight<HTMLDivElement>(open && !host.panel);
  /** Whether the last source choice was the user's, so the default leaves it be. */
  const pickedSource = useRef(false);
  const mod = useModifierLabel();
  const revealLabel = useRevealLabel();
  const platform = useAppStore((state) => state.platform);
  const resolvedTheme = useResolvedTheme();
  const typedQuery = query.trim();
  const isCommandMode = typedQuery.startsWith(">");
  const commandQuery = (isCommandMode ? typedQuery.slice(1) : typedQuery)
    .trim()
    .toLowerCase();
  const settledQuery = useDebounced(typedQuery, 180);
  const debounced = typedQuery === "" ? "" : settledQuery;

  const handoff = host.handoff;
  const paletteActions = useMemo(
    () => [
      {
        id: "choose-folder",
        label: t("common.chooseFolder"),
        keywords: "scan folder open browse",
        icon: FolderIcon,
        run: () => handoff({ kind: "choose-folder" }),
      },
      {
        id: "goto-status",
        label: t("nav.status"),
        keywords: "status cpu processor memory battery temperature fan network",
        icon: PulseIcon,
        run: () => handoff({ kind: "navigate", to: "/status" }),
      },
      {
        id: "goto-cleanup",
        label: t("nav.cleanup"),
        keywords: "cleanup clean junk cache reclaim",
        icon: BroomIcon,
        run: () => handoff({ kind: "navigate", to: "/cleanup" }),
      },
      {
        id: "goto-apps",
        label: t("nav.apps"),
        keywords: "applications apps uninstall reset bundles",
        icon: PackageIcon,
        run: () => handoff({ kind: "navigate", to: "/apps" }),
      },
      {
        id: "goto-debloat",
        label: t("nav.debloat"),
        keywords: "debloat tweaks optimize system",
        icon: SlidersHorizontalIcon,
        run: () => handoff({ kind: "navigate", to: "/debloat" }),
      },
      {
        id: "chart-sunburst",
        label: t("search.cmdSunburst"),
        keywords: "sunburst ring chart view",
        icon: ChartPieSliceIcon,
        run: () => handoff({ kind: "chart", chart: "sunburst" }),
      },
      {
        id: "chart-treemap",
        label: t("search.cmdTreemap"),
        keywords: "treemap grid chart view",
        icon: SquaresFourIcon,
        run: () => handoff({ kind: "chart", chart: "treemap" }),
      },
      {
        id: "lens-age",
        label: t("search.cmdLensAge"),
        keywords: "age dust old stale heatmap lens",
        icon: SparkleIcon,
        run: () => handoff({ kind: "lens", lens: "age" }),
      },
      {
        id: "lens-type",
        label: t("search.cmdLensType"),
        keywords: "type file extension lens color",
        icon: SparkleIcon,
        run: () => handoff({ kind: "lens", lens: "type" }),
      },
      {
        id: "lens-reclaimable",
        label: t("search.cmdLensReclaimable"),
        keywords: "reclaimable cleanup junk lens",
        icon: SparkleIcon,
        run: () => handoff({ kind: "lens", lens: "reclaimable" }),
      },
      {
        id: "toggle-theme",
        label: t("search.cmdToggleTheme"),
        keywords: "theme dark light appearance",
        icon: CircleHalfIcon,
        run: () =>
          handoff({
            kind: "theme",
            theme: resolvedTheme === "dark" ? "light" : "dark",
          }),
      },
      {
        id: "goto-settings",
        label: t("nav.settings"),
        keywords: "settings preferences options",
        icon: GearSixIcon,
        run: () => handoff({ kind: "settings" }),
      },
    ],
    [handoff, resolvedTheme, t],
  );
  const matchedCommands = useMemo(() => {
    if (isCommandMode) {
      if (!commandQuery) return paletteActions;
      return paletteActions.filter(
        (action) =>
          action.label.toLowerCase().includes(commandQuery) ||
          action.keywords.includes(commandQuery),
      );
    }
    if (host.panel || commandQuery.length < 2) return [];
    return paletteActions
      .filter(
        (action) =>
          action.label.toLowerCase().includes(commandQuery) ||
          action.keywords.includes(commandQuery),
      )
      .slice(0, 3);
  }, [commandQuery, host.panel, isCommandMode, paletteActions]);

  const index = useQuery({
    queryKey: ["indexStatus"],
    queryFn: api.indexStatus,
    enabled: open,
    staleTime: 5_000,
  });
  const indexReady = index.data?.state === "ready";
  const indexBuilding = index.data?.state === "building";
  const indexShare = useSteadyShare(
    scanShare(index.data?.progress),
    indexBuilding ? "building" : null,
  );
  const indexSyncing = index.data?.live_state === "syncing";
  const indexTimestamp = indexFreshnessTimestamp(index.data);
  const indexCountText = t("search.indexedCount", {
    files: formatCount(index.data?.totals?.files ?? 0, i18n.language),
  });
  const indexStateText =
    index.data?.live_state === "watching"
      ? t("search.indexLive")
      : indexSyncing
        ? t("search.indexSyncing")
        : indexTimestamp &&
            !(
              isIndexStatusStale(index.data) &&
              index.data?.live_state !== "out_of_sync"
            )
          ? t("search.builtAt", {
              when: formatRelative(indexTimestamp, i18n.language),
            })
          : null;
  const indexSummaryLabel = t("search.manageIndexStatus", {
    status: indexStateText
      ? `${indexCountText} · ${indexStateText}`
      : indexCountText,
  });

  const history = useQuery({
    queryKey: ["history"],
    queryFn: api.historyList,
    enabled: open && !activeScanId && !host.panel,
  });
  const latestScan = history.data?.find((scan) => scan.available) ?? null;
  /** The page's scan while a scan page is open, the newest loaded one otherwise. */
  const scanId = activeScanId ?? latestScan?.id ?? null;
  const scanLabel =
    !activeScanId && latestScan ? t("search.latestScan") : t("search.thisScan");

  useEffect(() => {
    if (!open) return;
    setQuery("");
    setScope(null);
    pickedSource.current = false;
  }, [open]);

  useEffect(() => {
    if (!open || pickedSource.current || searchSourceHint) return;
    if (activeScanId || scanId) return;
    if (!indexReady || history.isLoading) return;
    setSource("index");
  }, [
    open,
    searchSourceHint,
    activeScanId,
    scanId,
    indexReady,
    history.isLoading,
  ]);

  useEffect(() => {
    if (!open) return;
    setActive(0);
    setRecent(readRecentSearches());
    window.setTimeout(() => inputRef.current?.focus(), 30);
    if (searchSeed || searchFolder) {
      setQuery(searchSeed);
      setScope(searchFolder);
      if (searchSourceHint) setSource(searchSourceHint);
      setSearchSeed("");
    }
  }, [open, searchSeed, searchFolder, searchSourceHint, setSearchSeed]);

  const sourceAvailable = source === "scan" ? Boolean(scanId) : indexReady;
  const scopeFilter = source === "scan" && scope ? folderFilter(scope) : "";
  const searchQuery = scopeFilter
    ? `${scopeFilter} ${debounced}`.trim()
    : debounced;
  const queryActive =
    !isCommandMode && debounced.length >= 2 && sourceAvailable;
  const enabled = open && queryActive;

  const searchSourceId = source === "scan" ? scanId : "index";
  const searchKey = `${source}:${searchSourceId ?? ""}:${searchQuery}`;
  const latestSearchKeyRef = useRef(searchKey);
  useLayoutEffect(() => {
    latestSearchKeyRef.current = searchKey;
  }, [searchKey]);

  const search = useQuery({
    queryKey: ["search", source, searchSourceId, searchQuery],
    queryFn: async ({ queryKey }) => {
      const run = () =>
        source === "scan"
          ? api.searchScan(scanId!, searchQuery, 80)
          : api.indexSearch(searchQuery, 80);
      for (let attempt = 0; attempt < 2; attempt++) {
        try {
          return await run();
        } catch (error) {
          if (!isSupersededError(error)) throw error;
          if (latestSearchKeyRef.current === searchKey && attempt === 0) {
            continue;
          }
          const cached = queryClient.getQueryData<SearchResponse>(queryKey);
          if (cached !== undefined) {
            queueMicrotask(() => {
              void queryClient.invalidateQueries({
                queryKey,
                exact: true,
                refetchType: "none",
              });
            });
            return cached;
          }
          queueMicrotask(() => {
            if (queryClient.getQueryData(queryKey) === undefined) {
              queryClient.removeQueries({ queryKey, exact: true });
            }
          });
          throw error;
        }
      }
      return await run();
    },
    enabled,
    retry: false,
    staleTime: 10_000,
    placeholderData: (previousData, previousQuery) =>
      previousQuery?.queryKey[1] === source &&
      previousQuery?.queryKey[2] === searchSourceId
        ? previousData
        : undefined,
  });
  const searchError = search.isError && !isSupersededError(search.error);

  const buildIndex = useMutation({
    mutationFn: () => api.indexBuild(),
    onSuccess: (status) => {
      queryClient.setQueryData(["indexStatus"], status);
      setSource("index");
    },
    onError: (error) =>
      feedback.notifySection("search-index", {
        tone: "error",
        title: t("errors.generic"),
        message: errorMessage(error),
      }),
  });

  const refreshIndex = useMutation({
    mutationFn: () =>
      api.indexBuild(
        (index.data?.roots ?? []).map((root) => root.display_path),
      ),
    onSuccess: (status) => {
      queryClient.setQueryData(["indexStatus"], status);
      void queryClient.invalidateQueries({ queryKey: ["indexStatus"] });
      void queryClient.invalidateQueries({ queryKey: ["search"] });
    },
    onError: (error) =>
      feedback.notifySection("search-index", {
        tone: "error",
        title: t("errors.generic"),
        message: errorMessage(error),
      }),
  });

  const hits = useMemo(
    () => (queryActive ? (search.data?.hits ?? []) : []),
    [queryActive, search.data?.hits],
  );
  const activeCommandIndex = isCommandMode
    ? Math.min(active, Math.max(0, matchedCommands.length - 1))
    : -1;
  const activeCommand =
    isCommandMode && matchedCommands.length > 0
      ? matchedCommands[activeCommandIndex]
      : undefined;
  const activeHit = hits[Math.min(active, hits.length - 1)];
  const activeHitId = isCommandMode
    ? activeCommand
      ? `search-cmd-${activeCommand.id}`
      : undefined
    : activeHit
      ? `search-hit-${activeHit.node_id}`
      : undefined;
  const optionCount = isCommandMode ? matchedCommands.length : hits.length;

  useEffect(
    () => setActive(0),
    [debounced, source, isCommandMode, commandQuery],
  );

  useEffect(() => {
    if (!open || !activeHitId || !navByKeyboardRef.current) return;
    navByKeyboardRef.current = false;
    document.getElementById(activeHitId)?.scrollIntoView({ block: "nearest" });
  }, [activeHitId, open]);

  const remember = () => setRecent(recordRecentSearch(debounced, source));

  const openHit = async (hit: SearchHit) => {
    remember();
    if (source === "scan" && scanId) {
      handoff({
        kind: "navigate",
        to: `/scan/${scanId}?focus=${hit.is_dir ? hit.node_id : hit.parent_id}`,
      });
      return;
    }
    try {
      await api.openPath(hit.path);
      if (host.panel) setOpen(false);
    } catch (error) {
      rows.report(hit.node_id, {
        tone: "error",
        title: t("errors.pathMissing"),
        message: errorMessage(error),
      });
    }
  };

  const reveal = async (hit: SearchHit) => {
    remember();
    try {
      await api.revealPath(hit.path);
      if (host.panel) setOpen(false);
    } catch (error) {
      rows.report(hit.node_id, {
        tone: "error",
        title: t("errors.pathMissing"),
        message: errorMessage(error),
      });
    }
  };

  const applyRecent = (item: RecentSearch) => {
    const next = host.panel
      ? "index"
      : item.source === "scan" && !scanId && indexReady
        ? "index"
        : item.source === "index" && !indexReady && Boolean(scanId)
          ? "scan"
          : item.source;
    setSource(next);
    setQuery(item.query);
    inputRef.current?.focus();
  };

  const clearRecent = () => {
    clearRecentSearches();
    setRecent([]);
  };

  const onKeyDown = (event: React.KeyboardEvent) => {
    const last = Math.max(0, optionCount - 1);
    if (event.key === "ArrowDown") {
      event.preventDefault();
      navByKeyboardRef.current = true;
      setActive((value) => Math.min(last, value + 1));
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      navByKeyboardRef.current = true;
      setActive((value) => Math.max(0, value - 1));
    } else if (event.key === "Home") {
      event.preventDefault();
      navByKeyboardRef.current = true;
      setActive(0);
    } else if (event.key === "End") {
      event.preventDefault();
      navByKeyboardRef.current = true;
      setActive(last);
    } else if (event.key === "PageDown") {
      event.preventDefault();
      navByKeyboardRef.current = true;
      setActive((value) => Math.min(last, value + 5));
    } else if (event.key === "PageUp") {
      event.preventDefault();
      navByKeyboardRef.current = true;
      setActive((value) => Math.max(0, value - 5));
    } else if (event.key === "Enter" && isCommandMode && activeCommand) {
      event.preventDefault();
      activeCommand.run();
    } else if (event.key === "Enter" && activeHit) {
      event.preventDefault();
      if (matchesModifier(event, platform)) void reveal(activeHit);
      else void openHit(activeHit);
    } else if (event.key === "Escape") {
      setOpen(false);
    }
  };

  const examples = useMemo(
    () => ["report ext:pdf", "type:image size:>5mb", "mtime:<7d log"],
    [],
  );

  return (
    <Dialog.Root open={open} onOpenChange={setOpen}>
      <DialogShell
        ref={dialogRef}
        className="search-dialog"
        feedback={feedback}
        onKeyDown={onKeyDown}
      >
        <Dialog.Title className="sr-only">{t("search.launcher")}</Dialog.Title>
        <div className="search-bar">
          <SearchField
            variant="bar"
            inputRef={inputRef}
            value={query}
            onChange={setQuery}
            placeholder={
              source === "scan"
                ? scanId || history.isLoading
                  ? t("search.placeholderScan")
                  : t("search.placeholderNoScan")
                : indexReady || index.isLoading
                  ? t("search.placeholderIndex")
                  : t("search.placeholderNoIndex")
            }
            label={t("common.search")}
            clearLabel={t("common.clear")}
            role="combobox"
            aria-expanded={optionCount > 0}
            aria-controls="search-results"
            aria-autocomplete="list"
            aria-activedescendant={activeHitId}
            trailing={
              queryActive && search.isFetching ? (
                <Spinner size={16} className="muted" />
              ) : source === "index" && indexReady && query === "" ? (
                <Tooltip hint={t("search.manageIndex")}>
                  <TextButton
                    className="search-index-note"
                    aria-label={indexSummaryLabel}
                    onClick={() =>
                      handoff({ kind: "settings", section: "index" })
                    }
                  >
                    {indexCountText}
                    {index.data?.live_state === "watching" ? (
                      <>
                        {" · "}
                        <span className="search-index-live is-watching">
                          <LiveMark state="watching" />
                          {indexStateText}
                        </span>
                      </>
                    ) : indexSyncing ? (
                      <>
                        {" · "}
                        <span className="search-index-live is-syncing">
                          {indexStateText}
                        </span>
                      </>
                    ) : indexStateText ? (
                      ` · ${indexStateText}`
                    ) : null}
                  </TextButton>
                </Tooltip>
              ) : null
            }
          />
        </div>

        {host.panel ? null : (
          <div className="search-sources">
            <SegmentedControl
              label={t("search.launcher")}
              value={source}
              onChange={(next) => {
                pickedSource.current = true;
                setSource(next);
                if (next === "index") setScope(null);
                inputRef.current?.focus();
              }}
              options={[
                {
                  value: "scan",
                  icon: <ScanIcon size={13} aria-hidden="true" />,
                  label: scanLabel,
                },
                {
                  value: "index",
                  icon: <DatabaseIcon size={13} aria-hidden="true" />,
                  label: (
                    <>
                      {t("search.allIndexed")}
                      {indexReady ? (
                        <span className="search-source-dot" />
                      ) : null}
                    </>
                  ),
                },
              ]}
            />
          </div>
        )}

        <SectionFeedback anchor="search-index" />

        {scope && source === "scan" ? (
          <div className="search-scope">
            <FolderIcon size={13} aria-hidden="true" />
            <span>{t("search.scopeIn")}</span>
            <strong dir="auto">{shortName(scope)}</strong>
            <IconButton
              size="sm"
              onClick={() => setScope(null)}
              label={t("search.scopeClear")}
            >
              <XIcon size={12} />
            </IconButton>
          </div>
        ) : null}

        <Dialog.Description className="sr-only">
          {t("search.description")}
        </Dialog.Description>

        {source === "index" && !indexReady && !index.isLoading ? (
          <div className="index-cta">
            <div className="index-cta-icon">
              <DatabaseIcon size={21} />
            </div>
            <div>
              <h3>
                {t(
                  indexBuilding
                    ? "search.indexBuildingTitle"
                    : "search.indexTitle",
                )}
              </h3>
              <p>{t("search.indexBody")}</p>
              {indexBuilding && index.data?.progress ? (
                <div className="index-build-progress">
                  <ProgressBar
                    value={indexShare ?? 0}
                    label={t("search.indexBuildingTitle")}
                  />
                  <span>
                    {t("search.indexProgress", {
                      files: formatCount(
                        index.data.progress.total_files,
                        i18n.language,
                      ),
                      size: formatBytes(
                        index.data.progress.allocated,
                        i18n.language,
                      ),
                    })}
                  </span>
                </div>
              ) : null}
              {index.data?.state === "error" ? (
                <p className="form-error">{index.data.error}</p>
              ) : null}
            </div>
            <Button
              type="button"
              onClick={() => buildIndex.mutate()}
              disabled={indexBuilding || buildIndex.isPending}
              variant="primary"
              size="sm"
              loading={indexBuilding || buildIndex.isPending}
            >
              {t(indexBuilding ? "search.indexing" : "search.buildIndex")}
            </Button>
          </div>
        ) : null}

        {source === "index" && indexReady ? (
          <>
            {isIndexStatusStale(index.data) ? (
              <Notice
                variant="note"
                tone="warning"
                icon={WarningIcon}
                role="status"
                className="search-index-stale"
                actions={
                  <IconButton
                    type="button"
                    size="sm"
                    label={t("search.refreshIndex")}
                    aria-busy={refreshIndex.isPending || undefined}
                    disabled={
                      indexBuilding || indexSyncing || refreshIndex.isPending
                    }
                    onClick={() => refreshIndex.mutate()}
                  >
                    {refreshIndex.isPending ? (
                      <Spinner size={13} />
                    ) : (
                      <ArrowsClockwiseIcon />
                    )}
                  </IconButton>
                }
              >
                {index.data?.live_state === "out_of_sync"
                  ? t("search.indexOutOfSync")
                  : t("search.indexStale", {
                      age: formatRelative(indexTimestamp, i18n.language),
                    })}
              </Notice>
            ) : null}
          </>
        ) : null}

        {source === "scan" && !scanId && !history.isLoading ? (
          <EmptyState
            className="search-no-scan"
            size="large"
            illustration={<BrandIllustration kind="search-empty" />}
            title={t("search.noScanTitle")}
            body={t("search.noScanBody")}
            action={{
              label: t("search.searchIndexInstead"),
              primary: true,
              onClick: () => setSource("index"),
            }}
          />
        ) : null}

        {isCommandMode ? (
          <div
            id="search-results"
            className="search-commands"
            role="listbox"
            aria-label={t("search.quickActions")}
          >
            <div className="search-result-meta">
              <span>{t("search.quickActions")}</span>
            </div>
            {matchedCommands.length > 0 ? (
              matchedCommands.map((action, index) => {
                const ActionIcon = action.icon;
                const isSelected = index === activeCommandIndex;
                return (
                  <button
                    type="button"
                    key={action.id}
                    id={`search-cmd-${action.id}`}
                    role="option"
                    aria-selected={isSelected}
                    className={cn(
                      "search-command-row",
                      isSelected && "is-active",
                    )}
                    onMouseEnter={() => {
                      navByKeyboardRef.current = false;
                      setActive(index);
                    }}
                    onClick={action.run}
                  >
                    <RowMark className="search-result-icon" tile size="md">
                      <ActionIcon size={15} />
                    </RowMark>
                    <span className="search-command-label">{action.label}</span>
                    <Tag className="search-command-tag">
                      {t("search.actionBadge")}
                    </Tag>
                  </button>
                );
              })
            ) : (
              <EmptyState
                className="search-empty compact"
                illustration={<BrandIllustration kind="search-empty" />}
                title={t("search.noResults")}
              />
            )}
          </div>
        ) : null}

        {!isCommandMode && debounced.length === 0 && sourceAvailable ? (
          <>
            {host.panel ? null : (
              <section
                className="search-quick"
                aria-labelledby="search-quick-title"
              >
                <div className="search-recent-head">
                  <h4 id="search-quick-title">{t("search.quickActions")}</h4>
                  <span className="search-quick-hint">
                    {t("search.commandTip")}
                  </span>
                </div>
                <div className="search-quick-chips">
                  {paletteActions.slice(0, 6).map((action) => (
                    <ChipButton
                      key={action.id}
                      className="search-quick-chip"
                      onClick={action.run}
                    >
                      <span>{action.label}</span>
                    </ChipButton>
                  ))}
                </div>
              </section>
            )}
            {recent.length > 0 ? (
              <section
                className="search-recent"
                aria-labelledby="search-recent-title"
              >
                <div className="search-recent-head">
                  <h4 id="search-recent-title">{t("search.recentTitle")}</h4>
                  <TextButton type="button" onClick={clearRecent}>
                    {t("common.clear")}
                  </TextButton>
                </div>
                <div className="search-recent-list">
                  {recent.map((item) => (
                    <ChipButton
                      key={item.query}
                      className="search-recent-item"
                      onClick={() => applyRecent(item)}
                      dir="auto"
                    >
                      {item.query}
                    </ChipButton>
                  ))}
                </div>
              </section>
            ) : null}
            <div className="search-examples">
              <div>
                {examples.map((example) => (
                  <ChipButton
                    key={example}
                    className="search-example"
                    onClick={() => setQuery(example)}
                    dir="ltr"
                  >
                    {example}
                  </ChipButton>
                ))}
              </div>
              <p className="search-syntax">{t("search.syntax")}</p>
            </div>
          </>
        ) : null}

        {!isCommandMode && debounced.length > 0 && debounced.length < 2 ? (
          <div className="search-hint">{t("search.typeAtLeast")}</div>
        ) : null}

        {!isCommandMode && matchedCommands.length > 0 ? (
          <div className="search-command-strip">
            <span className="search-command-strip-label">
              {t("search.quickActions")}
            </span>
            <div className="search-quick-chips">
              {matchedCommands.map((action) => {
                const ActionIcon = action.icon;
                return (
                  <ChipButton
                    key={action.id}
                    className="search-quick-chip"
                    onClick={action.run}
                  >
                    <ActionIcon size={13} aria-hidden="true" />
                    <span>{action.label}</span>
                  </ChipButton>
                );
              })}
            </div>
          </div>
        ) : null}

        {queryActive && search.isLoading ? (
          <InlineLoading label={t("search.searching")} layout="row" />
        ) : null}

        {queryActive && searchError ? (
          <EmptyState
            className="search-empty compact"
            role="alert"
            illustration={<BrandIllustration kind="error" />}
            title={errorMessage(search.error)}
            action={{
              label: t("common.retry"),
              onClick: () => void search.refetch(),
            }}
          />
        ) : null}

        {queryActive && !searchError && search.data ? (
          <div
            id="search-results"
            className="search-results"
            role="listbox"
            aria-label={t("common.search")}
          >
            <div className="search-result-meta">
              <span>
                {search.data.total_matched === 1
                  ? t("search.matchOne")
                  : t("search.matches", {
                      count: formatCount(
                        search.data.total_matched,
                        i18n.language,
                      ),
                    })}{" "}
                · {search.data.took_ms} ms
              </span>
              {search.data.truncated ? (
                <span>{t("search.showingFirst", { shown: hits.length })}</span>
              ) : null}
            </div>
            {hits.map((hit, index) => {
              const Icon = hit.is_dir
                ? FolderIcon
                : hit.kind === "symlink"
                  ? LinkIcon
                  : FileIcon;
              const menuItems: ContextMenuEntry[] = [
                {
                  label: t("common.open"),
                  onSelect: () => void openHit(hit),
                },
                { label: revealLabel, onSelect: () => void reveal(hit) },
                {
                  label: t("shortcuts.copyPath"),
                  onSelect: () => void copyPath(hit.path),
                },
              ];
              return (
                <Fragment key={hit.node_id}>
                  <ContextMenu items={menuItems}>
                    <div
                      id={`search-hit-${hit.node_id}`}
                      className={cn(
                        "search-result",
                        index === active && "is-active",
                      )}
                      role="option"
                      aria-selected={index === active}
                      onMouseEnter={() => {
                        navByKeyboardRef.current = false;
                        setActive(index);
                      }}
                      onClick={() => void openHit(hit)}
                    >
                      <RowMark
                        className={cn(
                          "search-result-icon",
                          hit.is_dir && "folder",
                        )}
                        tile
                        size="md"
                      >
                        <Icon size={15} />
                      </RowMark>
                      <span className="search-result-copy">
                        <span className="search-result-name" dir="auto">
                          {hit.name}
                        </span>
                        <span className="search-result-path" dir="ltr">
                          {hit.path}
                        </span>
                      </span>
                      <SizeFigure
                        className="search-result-figures"
                        value={formatBytes(hit.allocated, i18n.language)}
                        caption={t(kindKey(hit))}
                      />
                    </div>
                  </ContextMenu>
                  <RowFeedback
                    feedback={rows.items.get(hit.node_id) ?? null}
                    onDismiss={() => rows.clear(hit.node_id)}
                  />
                </Fragment>
              );
            })}
            {hits.length === 0 && !search.isLoading ? (
              <EmptyState
                className="search-empty compact"
                illustration={<BrandIllustration kind="search-empty" />}
                title={t("search.noResults")}
                body={t("search.noResultsBody")}
                secondaryAction={
                  source === "scan" && indexReady
                    ? {
                        label: t("search.allIndexedInstead"),
                        onClick: () => setSource("index"),
                      }
                    : undefined
                }
              />
            ) : null}
          </div>
        ) : null}

        <div className="search-footer">
          <span>
            <Kbd>↑</Kbd>
            <Kbd>↓</Kbd> {t("shortcuts.navigateResults")}
          </span>
          <span>
            <Kbd>↵</Kbd> {t("shortcuts.openResult")}
          </span>
          <span>
            <Kbd>{mod}</Kbd>
            <Kbd>↵</Kbd> {revealLabel}
          </span>
          <button
            type="button"
            className="search-footer-close"
            onClick={() => setOpen(false)}
          >
            <Kbd>esc</Kbd> {t("common.close")}
          </button>
        </div>
      </DialogShell>
    </Dialog.Root>
  );
}
