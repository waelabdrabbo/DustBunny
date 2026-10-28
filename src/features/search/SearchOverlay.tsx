import { useEffect, useMemo, useRef, useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  ArrowUpRight,
  Database,
  File,
  Folder,
  Link2,
  Loader2,
  Search,
  Sparkles,
  X,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router-dom";
import { api } from "@/lib/api";
import { cn, formatBytes, formatCount, formatRelative } from "@/lib/format";
import { useAppStore } from "@/lib/store";
import type { SearchHit } from "@/lib/types";

type Source = "scan" | "index";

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
  const open = useAppStore((state) => state.searchOpen);
  const setOpen = useAppStore((state) => state.setSearchOpen);
  const activeScanId = useAppStore((state) => state.activeScanId);
  const searchSeed = useAppStore((state) => state.searchSeed);
  const setSearchSeed = useAppStore((state) => state.setSearchSeed);
  const toast = useAppStore((state) => state.toast);
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  const [source, setSource] = useState<Source>("scan");
  const inputRef = useRef<HTMLInputElement>(null);
  const debounced = useDebounced(query.trim(), 180);

  const index = useQuery({
    queryKey: ["indexStatus"],
    queryFn: api.indexStatus,
    enabled: open,
    staleTime: 5_000,
  });
  const indexReady = index.data?.state === "ready";
  const indexBuilding = index.data?.state === "building";

  useEffect(() => {
    if (open) {
      setActive(0);
      window.setTimeout(() => inputRef.current?.focus(), 30);
      if (searchSeed) {
        setQuery(searchSeed);
        setSearchSeed("");
      }
      if (!activeScanId && indexReady) setSource("index");
    }
  }, [open, activeScanId, indexReady, searchSeed, setSearchSeed]);

  const enabled =
    open &&
    debounced.length >= 2 &&
    (source === "scan" ? Boolean(activeScanId) : indexReady);

  const search = useQuery({
    queryKey: ["search", source, source === "scan" ? activeScanId : "index", debounced],
    queryFn: () =>
      source === "scan"
        ? api.searchScan(activeScanId!, debounced, 80)
        : api.indexSearch(debounced, 80),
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
      toast({ title: t("errors.generic"), message: String(error), tone: "danger" }),
  });

  const hits = search.data?.hits ?? [];
  const activeHit = hits[Math.min(active, hits.length - 1)];

  useEffect(() => setActive(0), [debounced, source]);

  const openHit = async (hit: SearchHit) => {
    if (source === "scan" && activeScanId) {
      setOpen(false);
      navigate(`/scan/${activeScanId}?focus=${hit.is_dir ? hit.node_id : hit.parent_id}`);
      return;
    }
    try {
      await api.openPath(hit.path);
    } catch (error) {
      toast({ title: t("errors.pathMissing"), message: String(error), tone: "danger" });
    }
  };

  const reveal = async (hit: SearchHit) => {
    try {
      await api.revealPath(hit.path);
    } catch (error) {
      toast({ title: t("errors.pathMissing"), message: String(error), tone: "danger" });
    }
  };

  const onKeyDown = (event: React.KeyboardEvent) => {
    if (event.key === "ArrowDown") {
      event.preventDefault();
      setActive((value) => Math.min(hits.length - 1, value + 1));
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      setActive((value) => Math.max(0, value - 1));
    } else if (event.key === "Enter" && activeHit) {
      event.preventDefault();
      void openHit(activeHit);
    } else if (event.key === "Escape") {
      setOpen(false);
    }
  };

  const examples = useMemo(
    () => ["report ext:pdf", "type:image size:>5mb", "in:/Users node_modules", "mtime:<7d log"],
    [],
  );

  return (
    <Dialog.Root open={open} onOpenChange={setOpen}>
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay search-overlay" />
        <Dialog.Content
          className="dialog-content search-dialog"
          onKeyDown={onKeyDown}
          aria-describedby="search-desc"
        >
          <div className="search-bar">
            <Search size={19} className="search-bar-icon" />
            <input
              ref={inputRef}
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              placeholder={
                source === "scan"
                  ? activeScanId
                    ? "Search every file in this scan…"
                    : "Open a scan to search its files…"
                  : indexReady
                    ? "Search every indexed file on this computer…"
                    : "Build the Dust Index to search this computer…"
              }
              aria-label={t("common.search")}
              autoComplete="off"
              spellCheck={false}
            />
            {search.isFetching ? <Loader2 size={16} className="spin muted" /> : null}
            <button type="button" className="icon-button tiny" onClick={() => setOpen(false)} aria-label={t("common.close")}>
              <X size={16} />
            </button>
          </div>

          <div className="search-sources">
            <button
              type="button"
              className={cn("search-source", source === "scan" && "is-active")}
              onClick={() => {
                setSource("scan");
                inputRef.current?.focus();
              }}
            >
              <Sparkles size={13} /> This scan
            </button>
            <button
              type="button"
              className={cn("search-source", source === "index" && "is-active")}
              onClick={() => {
                setSource("index");
                inputRef.current?.focus();
              }}
            >
              <Database size={13} /> All indexed files
              {indexReady ? <span className="search-source-dot" /> : null}
            </button>
            <span className="search-source is-disabled">Contents</span>
            <span className="search-syntax-hint">
              <kbd className="kbd">ext:</kbd>
              <kbd className="kbd">type:</kbd>
              <kbd className="kbd">size:</kbd>
              <kbd className="kbd">in:</kbd>
            </span>
          </div>

          <Dialog.Description id="search-desc" className="sr-only">
            Search files and folders by name, extension, type, size, or modified date.
          </Dialog.Description>

          {source === "index" && !indexReady ? (
            <div className="index-cta">
              <div className="index-cta-icon">
                <Database size={21} />
              </div>
              <div>
                <h3>{indexBuilding ? "Building the Dust Index" : "Search beyond the current scan"}</h3>
                <p>
                  The Dust Index is a local name-and-metadata index of the locations you choose.
                  It never leaves this computer.
                </p>
                {indexBuilding && index.data?.progress ? (
                  <div className="index-build-progress">
                    <div className="progress-sweep" />
                    <span>
                      {formatCount(index.data.progress.total_files, i18n.language)} files ·{" "}
                      {formatBytes(index.data.progress.allocated, i18n.language)}
                    </span>
                  </div>
                ) : null}
                {index.data?.state === "error" ? (
                  <p className="form-error">{index.data.error}</p>
                ) : null}
              </div>
              <button
                type="button"
                className="button primary small"
                onClick={() => buildIndex.mutate()}
                disabled={indexBuilding || buildIndex.isPending}
              >
                {indexBuilding || buildIndex.isPending ? <Loader2 size={14} className="spin" /> : <Database size={14} />}
                {indexBuilding ? "Indexing…" : "Build index"}
              </button>
            </div>
          ) : null}

          {source === "index" && indexReady ? (
            <div className="search-index-note">
              <Database size={12} />
              <span>
                {formatCount(index.data?.totals?.files ?? 0, i18n.language)} files indexed
                {index.data?.built_at
                  ? ` · built ${formatRelative(index.data.built_at, i18n.language)}`
                  : ""}
              </span>
              <button
                type="button"
                className="text-button"
                onClick={() => {
                  setOpen(false);
                  navigate("/settings#index");
                }}
              >
                Manage
              </button>
            </div>
          ) : null}

          {source === "scan" && !activeScanId ? (
            <div className="search-empty">
              <Search size={22} />
              <h3>No scan is open</h3>
              <p>Open a saved scan or start a new one, then search every file in it from here.</p>
              <button
                type="button"
                className="button subtle small"
                onClick={() => {
                  setSource("index");
                }}
              >
                Search the Dust Index instead
              </button>
            </div>
          ) : null}

          {debounced.length === 0 && (source === "scan" ? activeScanId : indexReady) ? (
            <div className="search-examples">
              <span className="micro-label">Try a query</span>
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
            </div>
          ) : null}

          {debounced.length > 0 && debounced.length < 2 ? (
            <div className="search-hint">Type at least two characters.</div>
          ) : null}

          {enabled && search.isLoading ? (
            <div className="search-loading">
              <Loader2 size={16} className="spin" /> Searching…
            </div>
          ) : null}

          {enabled && search.data ? (
            <div className="search-results" role="listbox" aria-label="Search results">
              <div className="search-result-meta">
                <span>
                  {formatCount(search.data.total_matched, i18n.language)}{" "}
                  {search.data.total_matched === 1 ? "match" : "matches"} · {search.data.took_ms} ms
                </span>
                {search.data.truncated ? <span>showing the first {hits.length}</span> : null}
              </div>
              {hits.map((hit, index) => {
                const Icon = hit.is_dir ? Folder : hit.kind === "symlink" ? Link2 : File;
                return (
                  <div
                    key={hit.node_id}
                    className={cn("search-result", index === active && "is-active")}
                    role="option"
                    aria-selected={index === active}
                    onMouseEnter={() => setActive(index)}
                    onClick={() => void openHit(hit)}
                  >
                    <span className={cn("search-result-icon", hit.is_dir && "folder")}>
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
                      <strong>{formatBytes(hit.allocated, i18n.language)}</strong>
                      <small>{hit.kind}</small>
                    </span>
                    <button
                      type="button"
                      className="icon-button tiny search-reveal"
                      onClick={(event) => {
                        event.stopPropagation();
                        void reveal(hit);
                      }}
                      aria-label={t("common.reveal")}
                      title={t("common.reveal")}
                    >
                      <ArrowUpRight size={13} />
                    </button>
                  </div>
                );
              })}
              {hits.length === 0 && !search.isLoading ? (
                <div className="search-empty compact">
                  <p>No files match that query.</p>
                  <span className="muted">Try fewer words or remove a filter.</span>
                </div>
              ) : null}
              <div className="search-footer">
                <span><kbd className="kbd">↑</kbd><kbd className="kbd">↓</kbd> navigate</span>
                <span><kbd className="kbd">↵</kbd> {source === "scan" ? "open in chart" : "open file"}</span>
                <span><kbd className="kbd">esc</kbd> close</span>
              </div>
            </div>
          ) : null}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
