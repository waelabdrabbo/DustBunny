import { useEffect, useState, type CSSProperties } from "react";
import { useMutation, useQuery } from "@tanstack/react-query";
import {
  ArrowLeft,
  ArrowUpRight,
  CircleAlert,
  FolderOpen,
  Loader2,
  RefreshCw,
  Sparkles,
  Square,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { useNavigate, useParams, useSearchParams } from "react-router-dom";
import SunburstCanvas from "@/charts/SunburstCanvas";
import TreemapCanvas from "@/charts/TreemapCanvas";
import { api } from "@/lib/api";
import {
  cn,
  folderName,
  formatBytes,
  formatCount,
  formatDuration,
  formatPercent,
  formatRelative,
  formatSpeed,
  shortName,
  percentOf,
} from "@/lib/format";
import { useAppStore } from "@/lib/store";
import { useResolvedTheme } from "@/lib/useResolvedTheme";
import { isEditableTarget, isModalOpen, matchesModifier } from "@/lib/platform";
import type { ChartMetric } from "@/lib/types";
import CoveragePanel from "./CoveragePanel";
import HistoryPanel from "./HistoryPanel";
import Inspector from "./Inspector";
import SplitResizer from "@/components/SplitResizer";
import CleanupPanel from "@/features/cleanup/CleanupPanel";
import Page from "@/app/Page";
import "./scan.css";

type Tab = "results" | "coverage" | "history" | "cleanup";

export default function ScanPage() {
  const { scanId } = useParams<{ scanId: string }>();
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const navigate = useNavigate();
  const theme = useResolvedTheme();
  const chart = useAppStore((state) => state.chart);
  const setChart = useAppStore((state) => state.setChart);
  const chartDepth = useAppStore((state) => state.chartDepth);
  const setChartDepth = useAppStore((state) => state.setChartDepth);
  const maxChildren = useAppStore((state) => state.chartMaxChildren);
  const chartMetric = useAppStore((state) => state.chartMetric);
  const setChartMetric = useAppStore((state) => state.setChartMetric);
  const toast = useAppStore((state) => state.toast);
  const platform = useAppStore((state) => state.platform);
  const [tab, setTab] = useState<Tab>("results");
  const [focusId, setFocusId] = useState<number | null>(null);
  const [searchParams, setSearchParams] = useSearchParams();
  const setActiveScanId = useAppStore((state) => state.setActiveScanId);
  const [inspectorWidth, setInspectorWidth] = useState(() => {
    const stored = Number(localStorage.getItem("dustbunny.inspectorWidth"));
    return Number.isFinite(stored) && stored >= 280 ? Math.min(520, stored) : 340;
  });

  useEffect(() => {
    localStorage.setItem("dustbunny.inspectorWidth", String(inspectorWidth));
  }, [inspectorWidth]);

  useEffect(() => {
    setActiveScanId(scanId ?? null);
    return () => setActiveScanId(null);
  }, [scanId, setActiveScanId]);

  useEffect(() => {
    setFocusId(null);
    setTab("results");
  }, [scanId]);

  useEffect(() => {
    const focus = Number(searchParams.get("focus"));
    const nextTab = searchParams.get("tab");
    if (nextTab && ["results", "coverage", "history", "cleanup"].includes(nextTab)) {
      setTab(nextTab as Tab);
    }
    if (Number.isFinite(focus) && focus > 0) {
      setFocusId(focus);
      const next = new URLSearchParams(searchParams);
      next.delete("focus");
      next.delete("tab");
      setSearchParams(next, { replace: true });
    } else if (nextTab) {
      const next = new URLSearchParams(searchParams);
      next.delete("tab");
      setSearchParams(next, { replace: true });
    }
  }, [searchParams, setSearchParams]);

  const summary = useQuery({
    queryKey: ["scan", scanId],
    queryFn: () => api.scanGet(scanId!),
    enabled: Boolean(scanId),
    refetchInterval: (query) => {
      const data = query.state.data;
      if (!data) return false;
      if (data.status === "scanning") return 1200;
      if (!data.saved && !data.error) return 1200;
      if (data.live.enabled && data.live.state === "pending") return 1500;
      return false;
    },
  });

  const layout = useQuery({
    queryKey: ["layout", scanId, focusId, chartDepth, maxChildren, chartMetric],
    queryFn: () =>
      api.scanLayout(scanId!, focusId, chartDepth, maxChildren, chartMetric),
    enabled: Boolean(scanId) && summary.isSuccess,
    refetchInterval: summary.data?.status === "scanning" ? 1000 : false,
  });

  useEffect(() => {
    if (!layout.data) return;
    if (focusId !== null && layout.data.focus.id !== focusId) {
      setFocusId(layout.data.focus.id);
    }
  }, [layout.data, focusId]);

  const rescan = useMutation({
    mutationFn: async () => {
      const roots = summary.data?.roots.map((root) => root.display_path) ?? [];
      return api.startScan({ roots, save: true });
    },
    onSuccess: (next) => navigate(`/scan/${next.id}`),
    onError: (error) => toast({ title: t("errors.scanStart"), message: String(error), tone: "danger" }),
  });

  const cancel = useMutation({
    mutationFn: () => api.scanCancel(scanId!),
  });

  const toggleLive = useMutation({
    mutationFn: (enabled: boolean) => api.scanSetLive(scanId!, enabled),
    onSuccess: (next) => {
      summary.refetch();
      toast({
        title: next.live.enabled ? t("scan.liveOn") : t("scan.liveOff"),
        message: next.live.state,
        tone: "neutral",
      });
    },
    onError: (error) =>
      toast({ title: t("errors.generic"), message: String(error), tone: "danger" }),
  });

  const data = summary.data;
  useEffect(() => {
    document.querySelector(".scan-page .page-scroll")?.scrollTo({ top: 0, left: 0 });
  }, [tab]);

  const scanning = data?.status === "scanning";
  const progress = data?.progress;
  const focus = layout.data?.focus;
  const ancestors = layout.data?.ancestors ?? [];
  const parentId = ancestors.length > 0 ? ancestors[ancestors.length - 1]!.id : null;

  useEffect(() => {
    const handler = (event: KeyboardEvent) => {
      if (isModalOpen()) return;
      const typing = isEditableTarget(event.target);
      if (
        matchesModifier(event, platform) &&
        event.shiftKey &&
        event.key.toLowerCase() === "c" &&
        !typing &&
        focus
      ) {
        event.preventDefault();
        void api
          .scanNode(scanId!, focus.id)
          .then((node) => navigator.clipboard.writeText(node.path))
          .then(() => toast({ title: t("common.pathCopied"), message: focus.name, tone: "success" }))
          .catch((err) => toast({ title: t("errors.generic"), message: String(err), tone: "danger" }));
        return;
      }
      if (
        typing ||
        event.metaKey ||
        event.ctrlKey ||
        event.altKey
      ) {
        return;
      }
      if (event.key.toLowerCase() === "s") {
        setChart("sunburst");
      } else if (event.key.toLowerCase() === "t") {
        setChart("treemap");
      } else if (event.key.toLowerCase() === "l" && summary.data && !scanning) {
        event.preventDefault();
        toggleLive.mutate(summary.data.live.state === "paused" || !summary.data.live.enabled);
      } else if (event.key === "Backspace") {
        event.preventDefault();
        setFocusId(parentId);
      }
    };
    window.addEventListener("keydown", handler);
    return () => window.removeEventListener("keydown", handler);
  }, [focus, parentId, platform, scanId, scanning, setChart, summary.data, t, toast, toggleLive]);

  const statusLabel = scanning
    ? t("scan.scanning")
    : data?.status === "canceled"
      ? t("scan.canceled")
      : data?.status === "failed"
        ? t("scan.failed")
        : t("scan.complete");

  const reveal = async (path: string) => {
    try {
      await api.revealPath(path);
    } catch (error) {
      toast({ title: t("errors.pathMissing"), message: String(error), tone: "danger" });
    }
  };

  if (!scanId) return null;

  if (summary.isLoading) {
    return (
      <div className="page loading-page">
        <Loader2 size={24} className="spin" />
        <span>{t("common.loading")}</span>
      </div>
    );
  }

  if (summary.isError || !data) {
    return (
      <div className="page centered-state">
        <CircleAlert size={28} />
        <h1>{t("scan.notFound")}</h1>
        <p>{String(summary.error ?? "")}</p>
        <div className="state-actions">
          <button type="button" className="button primary" onClick={() => navigate("/")}>
            {t("scan.backHome")}
          </button>
          <button type="button" className="button ghost" onClick={() => summary.refetch()}>
            {t("common.retry")}
          </button>
        </div>
      </div>
    );
  }

  const rootLabel =
    data.roots.length === 1 ? folderName(data.roots[0]!.display_path) : `${data.roots.length} locations`;
  const rootPath = data.roots.map((root) => root.display_path).join(" · ");
  const coverageFraction = data.coverage_summary?.scope_completeness ?? 1;
  const showSaving = !scanning && data.saved === false && !data.error && data.status === "complete";
  const tabValues = ["results", "coverage", "history", "cleanup"] as const;
  const onTabKeyDown = (event: React.KeyboardEvent<HTMLDivElement>) => {
    const rtl = document.documentElement.dir === "rtl";
    const current = tabValues.indexOf(tab);
    let next = current;
    if (event.key === (rtl ? "ArrowLeft" : "ArrowRight")) {
      next = (current + 1) % tabValues.length;
    } else if (event.key === (rtl ? "ArrowRight" : "ArrowLeft")) {
      next = (current - 1 + tabValues.length) % tabValues.length;
    } else if (event.key === "Home") {
      next = 0;
    } else if (event.key === "End") {
      next = tabValues.length - 1;
    } else {
      return;
    }
    event.preventDefault();
    setTab(tabValues[next]!);
    event.currentTarget.querySelectorAll<HTMLElement>('[role="tab"]')[next]?.focus();
  };

  return (
    <Page
      mode="fill"
      className="scan-page"
      header={
        <header className="scan-head">
        <div className="scan-head-main">
          <div className="scan-crumbs">
            <button type="button" className="icon-button" onClick={() => navigate("/")} aria-label={t("scan.backHome")}>
              <ArrowLeft size={17} className="rtl-flip" />
            </button>
            <span className="scan-root-name">{rootLabel}</span>
            <span className="scan-status" data-tone={data.status}>
              <span className="status-dot" />
              {statusLabel}
            </span>
            {showSaving ? (
              <span className="scan-status saving">
                <Loader2 size={12} className="spin" />
                {t("scan.saving")}
              </span>
            ) : null}
            {data.live.enabled ? (
              <button
                type="button"
                className={cn(
                  "live-chip",
                  (scanning || data.live.state === "pending") && "pending",
                  data.live.state === "paused" && "paused",
                  data.live.state === "out_of_sync" && "out-of-sync",
                )}
                title={scanning ? t("scan.livePending") : data.live.state === "paused" ? t("scan.resumeLive") : t("scan.pauseLive")}
                onClick={() => {
                  if (scanning) return;
                  toggleLive.mutate(data.live.state === "paused" || !data.live.enabled ? true : false);
                }}
                disabled={scanning || toggleLive.isPending}
              >
                <span className="live-dot" />
                {data.live.state === "paused" ? t("common.paused") : t("scan.live")}
              </button>
            ) : null}
            {data.live.updated_at && !scanning ? (
              <span className="live-updated">
                {t("scan.lastUpdated", { time: formatRelative(data.live.updated_at, locale) })}
              </span>
            ) : null}
          </div>
          <div className="scan-title-row">
            <div>
              <h1 dir="auto">{rootLabel}</h1>
              <p className="scan-root-path" dir="ltr" title={rootPath}>
                {rootPath}
              </p>
            </div>
            <div className="scan-actions">
              <button type="button" className="button ghost" onClick={() => reveal(data.roots[0]?.display_path ?? "")}>
                <FolderOpen size={15} />
                {t("scan.openRoot")}
              </button>
              {scanning ? (
                <button
                  type="button"
                  className="button danger-ghost"
                  onClick={() => cancel.mutate()}
                  disabled={cancel.isPending}
                >
                  <Square size={14} />
                  {t("scan.stop")}
                </button>
              ) : (
                <button
                  type="button"
                  className="button subtle"
                  onClick={() => rescan.mutate()}
                  disabled={rescan.isPending}
                >
                  {rescan.isPending ? <Loader2 size={15} className="spin" /> : <RefreshCw size={15} />}
                  {t("scan.rescan")}
                </button>
              )}
            </div>
          </div>
        </div>

        {scanning && progress ? (
          <div className="scan-progress">
            <div className="scan-progress-top">
              <span className="progress-pulse" />
              <span>{t("scan.currentPath", { path: progress.current_path || "…" })}</span>
              <span className="progress-meta">
                {formatDuration(progress.elapsed_ms)} · {formatSpeed(progress.files_per_sec, locale)}
              </span>
            </div>
            <div className="progress-sweep" />
            <div className="scan-progress-figures">
              <span>{t("scan.filesScanned", { count: formatCount(progress.total_files, locale) })}</span>
              <span>{formatBytes(progress.allocated, locale)}</span>
              <span>{t("scan.dirsScanned", { count: formatCount(progress.dirs_visited, locale) })}</span>
              {progress.errors > 0 ? <span className="warn">{t("scan.errors", { count: progress.errors })}</span> : null}
            </div>
          </div>
        ) : null}
        {data.error ? (
          <div className="scan-progress error-banner">
            <CircleAlert size={16} />
            <span>{data.error}</span>
          </div>
        ) : null}
        </header>
      }
    >
      <div className="scan-tabs" role="tablist" aria-label={t("scan.results")} onKeyDown={onTabKeyDown}>
        {tabValues.map((value) => (
          <button
            key={value}
            id={`scan-tab-${value}`}
            role="tab"
            aria-selected={tab === value}
            aria-controls={`scan-panel-${value}`}
            tabIndex={tab === value ? 0 : -1}
            className={cn("scan-tab", tab === value && "is-active")}
            onClick={() => setTab(value)}
          >
            {t(`scan.${value}`)}
            {value === "coverage" && data.coverage_summary && data.coverage_summary.issue_count > 0 ? (
              <span className="tab-badge">{data.coverage_summary.issue_count}</span>
            ) : null}
          </button>
        ))}
      </div>

      {tab !== "results" ? (
        <div id="scan-panel-results" role="tabpanel" aria-labelledby="scan-tab-results" hidden />
      ) : null}

      {tab === "results" ? (
        <div
          className="results-tab"
          id="scan-panel-results"
          role="tabpanel"
          aria-labelledby="scan-tab-results"
          tabIndex={0}
        >
          <div className="explorer-toolbar">
            <nav className="breadcrumb" aria-label={t("scan.scope")}>
              {ancestors.map((ancestor) => (
                <span className="crumb-wrap" key={ancestor.id}>
                  <button type="button" className="crumb" onClick={() => setFocusId(ancestor.id)} dir="auto">
                    {ancestor.name}
                  </button>
                  <span className="crumb-sep">/</span>
                </span>
              ))}
              <button type="button" className={cn("crumb current")} onClick={() => setFocusId(focus?.id ?? null)} dir="auto">
                {focus?.name || rootLabel}
              </button>
            </nav>
            <div className="explorer-controls">
              <button
                type="button"
                className="icon-button"
                onClick={() => setFocusId(parentId)}
                disabled={!parentId}
                aria-label={t("chart.backToParent")}
                title={t("chart.backToParent")}
              >
                <ArrowUpRight size={16} className="back-up-icon" />
              </button>
              <div className="segmented" role="group" aria-label={t("chart.chartType")}>
                <button
                  type="button"
                  className={chart === "sunburst" ? "is-active" : ""}
                  onClick={() => setChart("sunburst")}
                >
                  {t("chart.sunburst")}
                </button>
                <button
                  type="button"
                  className={chart === "treemap" ? "is-active" : ""}
                  onClick={() => setChart("treemap")}
                >
                  {t("chart.treemap")}
                </button>
              </div>
              <select
                className="select compact"
                value={chartDepth}
                onChange={(event) => setChartDepth(Number(event.target.value))}
                aria-label={t("chart.depth")}
              >
                {[2, 3, 4, 5, 6, 7].map((depth) => (
                  <option key={depth} value={depth}>
                    {t("chart.depth")} {depth}
                  </option>
                ))}
              </select>
              <select
                className="select compact"
                value={chartMetric}
                onChange={(event) => setChartMetric(event.target.value as ChartMetric)}
                aria-label={t("chart.metric")}
              >
                <option value="allocated">{t("chart.allocated")}</option>
                <option value="logical">{t("chart.logical")}</option>
              </select>
            </div>
          </div>

          <div
            className="explorer-body"
            style={{ "--inspector-width": `${inspectorWidth}px` } as CSSProperties}
          >
            <section className="chart-stage">
              <div className="chart-stage-head">
                <div>
                  <span className="micro-label">{t("chart.chartType")}</span>
                  <h2 dir="auto">{shortName(focus?.name ?? "") || rootLabel}</h2>
                </div>
                <div className="chart-stage-figures">
                  <span>{formatPercent(percentOf(focus?.allocated ?? 0, data.totals.allocated || 1), locale)}</span>
                  <small>{t("coverage.allocated")}</small>
                </div>
              </div>
              <div className="chart-stage-canvas">
                {layout.isLoading ? (
                  <div className="chart-loading">
                    <Loader2 size={18} className="spin" />
                    {t("chart.loading")}
                  </div>
                ) : null}
                {layout.isError ? (
                  <div className="chart-loading error">
                    <CircleAlert size={18} />
                    {t("errors.layout")}
                    <button type="button" className="button subtle small" onClick={() => layout.refetch()}>
                      {t("common.retry")}
                    </button>
                  </div>
                ) : null}
                {layout.data && focus ? (
                  layout.data.focus.children.length === 0 ? (
                    <div className="chart-empty">
                      <Sparkles size={22} />
                      <h3>{t("chart.empty")}</h3>
                      <p>{t("inspector.noChildren")}</p>
                    </div>
                  ) : chart === "sunburst" ? (
                    <SunburstCanvas
                      focus={layout.data.focus}
                      metric={chartMetric}
                      locale={locale}
                      theme={theme}
                      onFocus={setFocusId}
                    />
                  ) : (
                    <TreemapCanvas
                      focus={layout.data.focus}
                      metric={chartMetric}
                      locale={locale}
                      theme={theme}
                      onFocus={setFocusId}
                    />
                  )
                ) : null}
              </div>
              {layout.data?.truncated ? <p className="chart-note">{t("chart.truncated")}</p> : null}
              <footer className="chart-stage-totals">
                <Total label={t("inspector.allocated")} value={formatBytes(data.totals.allocated, locale)} />
                <Total label={t("inspector.logical")} value={formatBytes(data.totals.logical, locale)} />
                <Total label={t("inspector.files")} value={formatCount(data.totals.files, locale)} />
                <Total label={t("inspector.folders")} value={formatCount(data.totals.dirs, locale)} />
                <Total
                  label={t("coverage.scopeCompleteness")}
                  value={data.coverage_summary ? formatPercent(coverageFraction, locale) : "—"}
                  tone={data.coverage_summary && coverageFraction < 0.95 ? "warn" : "ok"}
                />
              </footer>
            </section>
            {focus ? (
              <>
                <SplitResizer
                  width={inspectorWidth}
                  label={t("inspector.resize")}
                  onChange={setInspectorWidth}
                  onReset={() => setInspectorWidth(340)}
                />
                <Inspector
                  scanId={scanId}
                  focus={focus}
                  locale={locale}
                  onFocus={setFocusId}
                  onReveal={reveal}
                />
              </>
            ) : null}
          </div>
        </div>
      ) : null}

      {tab !== "coverage" ? (
        <div id="scan-panel-coverage" role="tabpanel" aria-labelledby="scan-tab-coverage" hidden />
      ) : null}

      {tab === "coverage" ? (
        <div
          className="scan-tabpanel"
          id="scan-panel-coverage"
          role="tabpanel"
          aria-labelledby="scan-tab-coverage"
          tabIndex={0}
        >
          <CoveragePanel scanId={scanId} locale={locale} scanning={Boolean(scanning)} />
        </div>
      ) : null}
      {tab !== "history" ? (
        <div id="scan-panel-history" role="tabpanel" aria-labelledby="scan-tab-history" hidden />
      ) : null}

      {tab === "history" ? (
        <div
          className="scan-tabpanel"
          id="scan-panel-history"
          role="tabpanel"
          aria-labelledby="scan-tab-history"
          tabIndex={0}
        >
          <HistoryPanel currentId={scanId} locale={locale} />
        </div>
      ) : null}
      {tab !== "cleanup" ? (
        <div id="scan-panel-cleanup" role="tabpanel" aria-labelledby="scan-tab-cleanup" hidden />
      ) : null}

      {tab === "cleanup" ? (
        <div
          className="scan-tabpanel"
          id="scan-panel-cleanup"
          role="tabpanel"
          aria-labelledby="scan-tab-cleanup"
          tabIndex={0}
        >
          <CleanupPanel scanId={scanId} embedded />
        </div>
      ) : null}
    </Page>
  );
}

function Total({ label, value, tone }: { label: string; value: string; tone?: "ok" | "warn" }) {
  return (
    <div className={cn("chart-total", tone && `tone-${tone}`)}>
      <span>{label}</span>
      <strong>{value}</strong>
    </div>
  );
}
