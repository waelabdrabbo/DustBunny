import { useEffect, useMemo, useRef, useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  AlertTriangle,
  Database,
  File,
  Folder,
  Link2,
  RefreshCw,
  ScanSearch,
  Search,
  X,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router-dom";
import { api } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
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
import { isIndexStale } from "@/lib/indexFreshness";
import { useAppStore } from "@/lib/store";
import { useReturnFocus } from "@/lib/useReturnFocus";
import SearchField from "@/components/SearchField";
import RetryAction from "@/components/RetryAction";
import {
  clearRecentSearches,
  readRecentSearches,
  recordRecentSearch,
  type RecentSearch,
} from "@/lib/recentSearches";
import ContextMenu, { type ContextMenuEntry } from "@/components/ContextMenu";
import EmptyState from "@/components/EmptyState";
import type { SearchHit, SearchSource } from "@/lib/types";

import Button from "@/components/Button";
import IconButton from "@/components/IconButton";
import TextButton from "@/components/TextButton";
import Spinner from "@/components/Spinner";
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
  const { t, i18n } = useTranslation();
  const returnFocus = useReturnFocus();
  const open = useAppStore((state) => state.searchOpen);
  const setOpen = useAppStore((state) => state.setSearchOpen);
  const entry = useAppStore((state) => state.searchEntry);
  const activeScanId = useAppStore((state) => state.activeScanId);
  const searchSeed = useAppStore((state) => state.searchSeed);
  const searchSourceHint = useAppStore((state) => state.searchSourceHint);
  const searchFolder = useAppStore((state) => state.searchFolder);
  const setSearchSeed = useAppStore((state) => state.setSearchSeed);
  const toast = useAppStore((state) => state.toast);
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const [query, setQuery] = useState("");
  const [scope, setScope] = useState<string | null>(null);
  const [active, setActive] = useState(0);
  const [source, setSource] = useState<SearchSource>("scan");
  const [recent, setRecent] = useState<RecentSearch[]>([]);
  const inputRef = useRef<HTMLInputElement>(null);
  /** Whether the last source choice was the user's, so the default leaves it be. */
  const pickedSource = useRef(false);
  const mod = useModifierLabel();
  const revealLabel = useRevealLabel();
  const platform = useAppStore((state) => state.platform);
  const typedQuery = query.trim();
  const settledQuery = useDebounced(typedQuery, 180);
  const debounced = typedQuery === "" ? "" : settledQuery;

  const index = useQuery({
    queryKey: ["indexStatus"],
    queryFn: api.indexStatus,
    enabled: open,
    staleTime: 5_000,
  });
  const indexReady = index.data?.state === "ready";
  const indexBuilding = index.data?.state === "building";

  const history = useQuery({
    queryKey: ["history"],
    queryFn: api.historyList,
    enabled: open && !activeScanId,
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
  const queryActive = debounced.length >= 2 && sourceAvailable;
  const enabled = open && queryActive;

  const search = useQuery({
    queryKey: [
      "search",
      source,
      source === "scan" ? scanId : "index",
      searchQuery,
    ],
    queryFn: () =>
      source === "scan"
        ? api.searchScan(scanId!, searchQuery, 80)
        : api.indexSearch(searchQuery, 80),
    enabled,
    staleTime: 10_000,
  });

  const buildIndex = useMutation({
    mutationFn: () => api.indexBuild(),
    onSuccess: (status) => {
      queryClient.setQueryData(["indexStatus"], status);
      setSource("index");
    },
    onError: (error) =>
      toast({
        title: t("errors.generic"),
        message: errorMessage(error),
        tone: "danger",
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
      toast({
        title: t("errors.generic"),
        message: errorMessage(error),
        tone: "danger",
      }),
  });

  const hits = queryActive ? (search.data?.hits ?? []) : [];
  const activeHit = hits[Math.min(active, hits.length - 1)];
  const activeHitId = activeHit ? `search-hit-${activeHit.node_id}` : undefined;

  useEffect(() => setActive(0), [debounced, source]);

  useEffect(() => {
    if (!open || !activeHitId) return;
    document.getElementById(activeHitId)?.scrollIntoView({ block: "nearest" });
  }, [activeHitId, open]);

  const remember = () => setRecent(recordRecentSearch(debounced, source));

  const openHit = async (hit: SearchHit) => {
    remember();
    if (source === "scan" && scanId) {
      setOpen(false);
      navigate(
        `/scan/${scanId}?focus=${hit.is_dir ? hit.node_id : hit.parent_id}`,
      );
      return;
    }
    try {
      await api.openPath(hit.path);
    } catch (error) {
      toast({
        title: t("errors.pathMissing"),
        message: errorMessage(error),
        tone: "danger",
      });
    }
  };

  const reveal = async (hit: SearchHit) => {
    remember();
    try {
      await api.revealPath(hit.path);
    } catch (error) {
      toast({
        title: t("errors.pathMissing"),
        message: errorMessage(error),
        tone: "danger",
      });
    }
  };

  const applyRecent = (item: RecentSearch) => {
    const next =
      item.source === "scan" && !scanId && indexReady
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
    if (event.key === "ArrowDown") {
      event.preventDefault();
      setActive((value) => Math.min(hits.length - 1, value + 1));
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      setActive((value) => Math.max(0, value - 1));
    } else if (event.key === "Home") {
      event.preventDefault();
      setActive(0);
    } else if (event.key === "End") {
      event.preventDefault();
      setActive(Math.max(0, hits.length - 1));
    } else if (event.key === "PageDown") {
      event.preventDefault();
      setActive((value) => Math.min(hits.length - 1, value + 5));
    } else if (event.key === "PageUp") {
      event.preventDefault();
      setActive((value) => Math.max(0, value - 5));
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
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content
          className="dialog-content search-dialog"
          onKeyDown={onKeyDown}
          {...returnFocus}
        >
          <Dialog.Title className="sr-only">
            {t("search.launcher")}
          </Dialog.Title>
          <div
            className={cn("search-bar", entry === "keyboard" && "is-keyboard")}
          >
            <SearchField
              variant="bar"
              inputRef={inputRef}
              value={query}
              onChange={setQuery}
              placeholder={
                source === "scan"
                  ? scanId
                    ? t("search.placeholderScan")
                    : t("search.placeholderNoScan")
                  : indexReady
                    ? t("search.placeholderIndex")
                    : t("search.placeholderNoIndex")
              }
              label={t("common.search")}
              clearLabel={t("common.clear")}
              role="combobox"
              aria-expanded={hits.length > 0}
              aria-controls="search-results"
              aria-autocomplete="list"
              aria-activedescendant={activeHitId}
              trailing={
                <>
                  {search.isFetching ? (
                    <Spinner size={16} className="muted" />
                  ) : null}
                  <IconButton
                    type="button"
                    size="sm"
                    onClick={() => setOpen(false)}
                    label={t("common.close")}
                  >
                    <X size={16} />
                  </IconButton>
                </>
              }
            />
          </div>

          <div className="search-sources">
            <button
              type="button"
              className={cn("search-source", source === "scan" && "is-active")}
              aria-pressed={source === "scan"}
              onClick={() => {
                pickedSource.current = true;
                setSource("scan");
                inputRef.current?.focus();
              }}
            >
              <ScanSearch size={13} /> {scanLabel}
            </button>
            <button
              type="button"
              className={cn("search-source", source === "index" && "is-active")}
              aria-pressed={source === "index"}
              onClick={() => {
                pickedSource.current = true;
                setSource("index");
                setScope(null);
                inputRef.current?.focus();
              }}
            >
              <Database size={13} /> {t("search.allIndexed")}
              {indexReady ? <span className="search-source-dot" /> : null}
            </button>
          </div>

          {scope && source === "scan" ? (
            <div className="search-scope">
              <Folder size={13} aria-hidden="true" />
              <span>{t("search.scopeIn")}</span>
              <strong dir="auto">{shortName(scope)}</strong>
              <IconButton
                size="sm"
                onClick={() => setScope(null)}
                label={t("search.scopeClear")}
              >
                <X size={12} />
              </IconButton>
            </div>
          ) : null}

          <Dialog.Description className="sr-only">
            {t("search.description")}
          </Dialog.Description>

          {source === "index" && !indexReady ? (
            <div className="index-cta">
              <div className="index-cta-icon">
                <Database size={21} />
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
                    <div className="progress-sweep" />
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
                icon={<Database size={14} />}
              >
                {t(indexBuilding ? "search.indexing" : "search.buildIndex")}
              </Button>
            </div>
          ) : null}

          {source === "index" && indexReady ? (
            <>
              <div className="search-index-note">
                <Database size={12} />
                <span>
                  {t("search.indexedCount", {
                    files: formatCount(
                      index.data?.totals?.files ?? 0,
                      i18n.language,
                    ),
                  })}
                  {index.data?.built_at
                    ? ` · ${t("search.builtAt", {
                        when: formatRelative(
                          index.data.built_at,
                          i18n.language,
                        ),
                      })}`
                    : ""}
                </span>
                <TextButton
                  type="button"
                  onClick={() => {
                    setOpen(false);
                    navigate("/settings#index");
                  }}
                >
                  {t("search.manage")}
                </TextButton>
              </div>
              {isIndexStale(index.data?.built_at) ? (
                <div className="search-index-stale" role="status">
                  <AlertTriangle size={13} aria-hidden="true" />
                  <span>
                    {t("search.indexStale", {
                      age: formatRelative(index.data?.built_at, i18n.language),
                    })}
                  </span>
                  <Button
                    type="button"
                    variant="subtle"
                    size="sm"
                    icon={<RefreshCw size={13} />}
                    loading={refreshIndex.isPending}
                    disabled={indexBuilding || refreshIndex.isPending}
                    onClick={() => refreshIndex.mutate()}
                  >
                    {t("search.refreshIndex")}
                  </Button>
                </div>
              ) : null}
            </>
          ) : null}

          {source === "scan" && !scanId && !history.isLoading ? (
            <EmptyState
              className="search-no-scan"
              size="large"
              icon={Search}
              title={t("search.noScanTitle")}
              body={t("search.noScanBody")}
              action={{
                label: t("search.searchIndexInstead"),
                primary: true,
                onClick: () => setSource("index"),
              }}
            />
          ) : null}

          {debounced.length === 0 && sourceAvailable ? (
            <>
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
                      <button
                        type="button"
                        key={item.query}
                        className="search-recent-item"
                        onClick={() => applyRecent(item)}
                        dir="auto"
                      >
                        {item.query}
                      </button>
                    ))}
                  </div>
                </section>
              ) : null}
              <div className="search-examples">
                <div>
                  {examples.map((example) => (
                    <button
                      type="button"
                      key={example}
                      className="search-example"
                      onClick={() => setQuery(example)}
                      dir="ltr"
                    >
                      {example}
                    </button>
                  ))}
                </div>
                <p className="search-syntax">{t("search.syntax")}</p>
              </div>
            </>
          ) : null}

          {debounced.length > 0 && debounced.length < 2 ? (
            <div className="search-hint">{t("search.typeAtLeast")}</div>
          ) : null}

          {queryActive && search.isLoading ? (
            <div className="search-loading">
              <Spinner size={16} /> {t("search.searching")}
            </div>
          ) : null}

          {queryActive && search.isError ? (
            <div className="search-empty compact" role="alert">
              <p className="form-error">{errorMessage(search.error)}</p>
              <RetryAction
                label={t("common.retry")}
                onClick={() => void search.refetch()}
              />
            </div>
          ) : null}

          {queryActive && search.data ? (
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
                  <span>
                    {t("search.showingFirst", { shown: hits.length })}
                  </span>
                ) : null}
              </div>
              {hits.map((hit, index) => {
                const Icon = hit.is_dir
                  ? Folder
                  : hit.kind === "symlink"
                    ? Link2
                    : File;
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
                  <ContextMenu key={hit.node_id} items={menuItems}>
                    <div
                      id={`search-hit-${hit.node_id}`}
                      className={cn(
                        "search-result",
                        index === active && "is-active",
                      )}
                      role="option"
                      aria-selected={index === active}
                      onMouseEnter={() => setActive(index)}
                      onClick={() => void openHit(hit)}
                    >
                      <span
                        className={cn(
                          "search-result-icon",
                          hit.is_dir && "folder",
                        )}
                      >
                        <Icon size={15} />
                      </span>
                      <span className="search-result-copy">
                        <span className="search-result-name" dir="auto">
                          {hit.name}
                        </span>
                        <span className="search-result-path" dir="ltr">
                          {hit.path}
                        </span>
                      </span>
                      <span className="search-result-figures">
                        <strong>
                          {formatBytes(hit.allocated, i18n.language)}
                        </strong>
                        <small>{t(kindKey(hit))}</small>
                      </span>
                    </div>
                  </ContextMenu>
                );
              })}
              {hits.length === 0 && !search.isLoading ? (
                <div className="search-empty compact">
                  <p>{t("search.noResults")}</p>
                  <span className="muted">{t("search.noResultsBody")}</span>
                  {source === "scan" && indexReady ? (
                    <TextButton
                      type="button"
                      onClick={() => setSource("index")}
                    >
                      {t("search.allIndexedInstead")}
                    </TextButton>
                  ) : null}
                </div>
              ) : null}
            </div>
          ) : null}

          <div className="search-footer">
            <span>
              <kbd className="kbd">↑</kbd>
              <kbd className="kbd">↓</kbd> {t("shortcuts.navigateResults")}
            </span>
            <span>
              <kbd className="kbd">↵</kbd> {t("shortcuts.openResult")}
            </span>
            <span>
              <kbd className="kbd">{mod}</kbd>
              <kbd className="kbd">↵</kbd> {revealLabel}
            </span>
            <span>
              <kbd className="kbd">esc</kbd> {t("common.close")}
            </span>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
