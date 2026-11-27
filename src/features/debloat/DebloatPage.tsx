import { useEffect, useMemo, useRef, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  ArrowCounterClockwiseIcon,
  ArrowsClockwiseIcon,
  CaretDownIcon,
  CaretRightIcon,
  CheckIcon,
  ClockCounterClockwiseIcon,
  DownloadSimpleIcon,
  LaptopIcon,
  LockKeyIcon,
  MagnifyingGlassIcon,
  ShieldCheckIcon,
  UploadSimpleIcon,
  WarningIcon,
} from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import Page from "@/app/Page";
import SearchField from "@/components/SearchField";
import SelectionBar from "@/components/SelectionBar";
import Notice from "@/components/Notice";
import { api, isTauri, onDebloatProgress } from "@/lib/api";
import { confirmDestructive } from "@/lib/confirm";
import { isInBackground, signalBackgroundCompletion } from "@/lib/window";
import { errorMessage } from "@/lib/errors";
import { cn, formatCount } from "@/lib/format";
import { useAppStore } from "@/lib/store";
import {
  capabilityLabelKey,
  categoryLabelKey,
  debloatOverviewQuery,
  filterTweaks,
  isPostureEligible,
  isTweakApplied,
  matchesStatus,
  pendingCount,
  presetSelection,
  restartKey,
  sameSelection,
  selectionRequests,
  toggleTweak,
  type DebloatSelection,
  type DebloatStatusFilter,
} from "@/lib/debloat";
import type {
  DebloatHistoryRecord,
  DebloatPlan,
  DebloatPreset,
  DebloatProgressEvent,
  DebloatTweak,
} from "@/lib/types";
import Button from "@/components/Button";
import Collapse from "@/components/Collapse";
import EmptyState from "@/components/EmptyState";
import IconButton from "@/components/IconButton";
import PageFooter from "@/components/PageFooter";
import PageHeader from "@/components/PageHeader";
import Tag from "@/components/Tag";
import TextButton from "@/components/TextButton";
import Tooltip from "@/components/Tooltip";
import DebloatHistory from "./DebloatHistory";
import DebloatReviewDialog from "./DebloatReviewDialog";
import DebloatTweakRow from "./DebloatTweakRow";
import PlatformMark from "./PlatformMark";
import "./debloat.css";
import Rail, { RailHead } from "@/components/Rail";
import Toolbar from "@/components/Toolbar";

const ALL_CATEGORIES = "__all__";

function capabilityIcon(available: boolean, protectedState: boolean) {
  if (protectedState) return ShieldCheckIcon;
  return available ? CheckIcon : WarningIcon;
}

function recordCounts(record: DebloatHistoryRecord) {
  return {
    changed: record.items.filter((item) => item.status === "changed").length,
    failed: record.items.filter((item) => item.status === "failed").length,
  };
}

export default function DebloatPage() {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const queryClient = useQueryClient();
  const toast = useAppStore((state) => state.toast);
  const [selectedCategory, setSelectedCategory] = useState<string | null>(null);
  const [statusFilter, setStatusFilter] = useState<DebloatStatusFilter>("all");
  const [search, setSearch] = useState("");
  const [selection, setSelection] = useState<DebloatSelection>({});
  const [hoveredPreset, setHoveredPreset] = useState<DebloatPreset | null>(
    null,
  );
  const [showUnavailable, setShowUnavailable] = useState(false);
  const [historyOpen, setHistoryOpen] = useState(false);
  const ledgerScrollRef = useRef<HTMLDivElement>(null);
  const hoverClearTimer = useRef<number | null>(null);

  const enterPreset = (preset: DebloatPreset) => {
    if (hoverClearTimer.current !== null) {
      window.clearTimeout(hoverClearTimer.current);
      hoverClearTimer.current = null;
    }
    setHoveredPreset(preset);
  };
  const leavePreset = (presetId: string) => {
    if (hoverClearTimer.current !== null) {
      window.clearTimeout(hoverClearTimer.current);
    }
    hoverClearTimer.current = window.setTimeout(() => {
      hoverClearTimer.current = null;
      setHoveredPreset((current) =>
        current?.id === presetId ? null : current,
      );
    }, 120);
  };
  useEffect(
    () => () => {
      if (hoverClearTimer.current !== null) {
        window.clearTimeout(hoverClearTimer.current);
      }
    },
    [],
  );

  const [expanded, setExpanded] = useState<Set<string>>(new Set());
  const [plan, setPlan] = useState<DebloatPlan | null>(null);
  const [reviewOpen, setReviewOpen] = useState(false);
  const [consent, setConsent] = useState(false);
  const [createRestorePoint, setCreateRestorePoint] = useState(false);
  const [busy, setBusy] = useState(false);
  const [dryRunBusy, setDryRunBusy] = useState(false);
  const [dryRunResult, setDryRunResult] = useState<DebloatHistoryRecord | null>(
    null,
  );
  const [planBusy, setPlanBusy] = useState(false);
  const [applyError, setApplyError] = useState<string | null>(null);
  const [progress, setProgress] = useState<DebloatProgressEvent | null>(null);
  const importInputRef = useRef<HTMLInputElement>(null);

  const desktop = isTauri();
  const overviewQuery = useQuery({
    ...debloatOverviewQuery,
    queryFn: api.debloatOverview,
    enabled: desktop,
  });
  const data = overviewQuery.data;
  const tweaks = useMemo(() => data?.tweaks ?? [], [data?.tweaks]);
  const tweaksById = useMemo(
    () => new Map(tweaks.map((tweak) => [tweak.id, tweak])),
    [tweaks],
  );
  const categories = useMemo(() => data?.categories ?? [], [data?.categories]);
  const categoryById = useMemo(
    () => new Map(categories.map((item) => [item.id, item])),
    [categories],
  );
  const pending = pendingCount(selection);
  const effectiveStatus: DebloatStatusFilter =
    statusFilter === "pending" && pending === 0 ? "all" : statusFilter;

  const activeCategory = useMemo(() => {
    if (selectedCategory === ALL_CATEGORIES) return ALL_CATEGORIES;
    if (
      selectedCategory &&
      categories.some((item) => item.id === selectedCategory)
    ) {
      return selectedCategory;
    }
    return categories[0]?.id ?? ALL_CATEGORIES;
  }, [categories, selectedCategory]);

  const hasSearch = search.trim().length > 0;
  const crossCategory =
    hasSearch ||
    effectiveStatus === "pending" ||
    activeCategory === ALL_CATEGORIES;
  const filterCategoryId = crossCategory ? null : activeCategory;

  const visible = useMemo(
    () =>
      filterTweaks(tweaks, search, filterCategoryId).filter((item) =>
        matchesStatus(item, effectiveStatus, selection),
      ),
    [tweaks, search, filterCategoryId, effectiveStatus, selection],
  );

  const availableVisible = useMemo(
    () => visible.filter((item) => item.available && item.enabled !== null),
    [visible],
  );
  const unavailableVisible = useMemo(
    () => visible.filter((item) => !item.available || item.enabled === null),
    [visible],
  );
  const unavailableExpanded =
    showUnavailable || hasSearch || availableVisible.length === 0;

  const presetSelections = useMemo(() => {
    const map = new Map<string, DebloatSelection>();
    for (const preset of data?.presets ?? []) {
      map.set(preset.id, presetSelection(preset, tweaks));
    }
    return map;
  }, [data?.presets, tweaks]);

  const pendingByCategory = useMemo(() => {
    const counts = new Map<string, number>();
    for (const id of Object.keys(selection)) {
      const item = tweaksById.get(id);
      if (!item) continue;
      counts.set(item.category, (counts.get(item.category) ?? 0) + 1);
    }
    return counts;
  }, [selection, tweaksById]);

  const posture = useMemo(() => {
    const previewSelection = hoveredPreset
      ? (presetSelections.get(hoveredPreset.id) ??
        presetSelection(hoveredPreset, tweaks))
      : selection;
    const eligibleTweaks = tweaks.filter(isPostureEligible);
    const totalAvailable = eligibleTweaks.length;
    const byCategory = categories.map((cat) => {
      const catTweaks = tweaks.filter(
        (item) => item.category === cat.id && item.available,
      );
      let current = 0;
      let projected = 0;
      for (const item of catTweaks) {
        const applied = isTweakApplied(item);
        const target = previewSelection[item.id];
        const nextApplied =
          target !== undefined
            ? item.apply_enables
              ? target === true
              : target === false
            : applied;
        if (applied) current += 1;
        if (nextApplied) projected += 1;
      }
      return {
        id: cat.id,
        label: cat.label,
        total: catTweaks.length,
        current,
        projected,
      };
    });
    let currentHardened = 0;
    let projectedHardened = 0;
    for (const item of eligibleTweaks) {
      const applied = isTweakApplied(item);
      const target = previewSelection[item.id];
      const nextApplied =
        target !== undefined
          ? item.apply_enables
            ? target === true
            : target === false
          : applied;
      if (applied) currentHardened += 1;
      if (nextApplied) projectedHardened += 1;
    }
    const currentPct =
      totalAvailable > 0
        ? Math.round((currentHardened / totalAvailable) * 100)
        : 0;
    const projectedPct =
      totalAvailable > 0
        ? Math.round((projectedHardened / totalAvailable) * 100)
        : 0;
    const kept = Math.min(currentHardened, projectedHardened);
    const added = Math.max(0, projectedHardened - currentHardened);
    const reverted = Math.max(0, currentHardened - projectedHardened);
    return {
      totalAvailable,
      currentHardened,
      projectedHardened,
      currentPct,
      projectedPct,
      keptPct: totalAvailable > 0 ? (kept / totalAvailable) * 100 : 0,
      addedPct: totalAvailable > 0 ? (added / totalAvailable) * 100 : 0,
      revertedPct: totalAvailable > 0 ? (reverted / totalAvailable) * 100 : 0,
      previewing: Boolean(hoveredPreset) || pending > 0,
      byCategory: byCategory.filter((entry) => entry.total > 0),
    };
  }, [categories, hoveredPreset, pending, presetSelections, selection, tweaks]);

  useEffect(() => {
    if (!desktop) return;
    let disposed = false;
    let unlisten = () => {};
    void onDebloatProgress((event) => {
      if (!disposed) setProgress(event);
    }).then((cleanup) => {
      if (disposed) cleanup();
      else unlisten = cleanup;
    });
    return () => {
      disposed = true;
      unlisten();
    };
  }, [desktop]);

  useEffect(() => {
    if (!data) return;
    setSelection((current) => {
      const next: DebloatSelection = { ...current };
      let changed = false;
      for (const id of Object.keys(next)) {
        const tweak = tweaksById.get(id);
        if (!tweak || !tweak.available || tweak.enabled === null) {
          delete next[id];
          changed = true;
        }
      }
      return changed ? next : current;
    });
    setExpanded((current) => {
      const next = new Set([...current].filter((id) => tweaksById.has(id)));
      return next.size === current.size ? current : next;
    });
  }, [data, tweaksById]);

  const presetActive = (preset: DebloatPreset) => {
    const next =
      presetSelections.get(preset.id) ?? presetSelection(preset, tweaks);
    return pending > 0 && sameSelection(selection, next);
  };

  const activePreset = useMemo(() => {
    if (pending === 0) return null;
    return (
      (data?.presets ?? []).find((preset) => {
        const next =
          presetSelections.get(preset.id) ?? presetSelection(preset, tweaks);
        return sameSelection(selection, next);
      }) ?? null
    );
  }, [data?.presets, pending, presetSelections, selection, tweaks]);

  const selectCategory = (id: string) => {
    setSelectedCategory(id);
    if (statusFilter === "pending") setStatusFilter("all");
    setShowUnavailable(false);
    if (ledgerScrollRef.current) ledgerScrollRef.current.scrollTop = 0;
  };

  const toggleExpanded = (id: string) => {
    setExpanded((current) => {
      const next = new Set(current);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const toggle = (tweak: DebloatTweak) => {
    setSelection((current) => toggleTweak(current, tweak));
  };

  const driftedTweaks = useMemo(
    () =>
      tweaks.filter(
        (item) =>
          item.drifted &&
          item.available &&
          item.desired_enabled !== undefined &&
          item.desired_enabled !== null,
      ),
    [tweaks],
  );

  const openReviewFor = async (nextSelection: DebloatSelection) => {
    const requests = selectionRequests(nextSelection);
    if (requests.length === 0) return;
    setPlanBusy(true);
    setApplyError(null);
    setDryRunResult(null);
    try {
      const next = await api.debloatPlan(requests);
      setPlan(next);
      setConsent(false);
      setReviewOpen(true);
    } catch (error) {
      toast({
        title: t("debloat.planFailed"),
        message: errorMessage(error),
        tone: "danger",
      });
    } finally {
      setPlanBusy(false);
    }
  };

  const openReview = () => openReviewFor(selection);

  const reapplyDrifted = () => {
    const next: DebloatSelection = {};
    for (const item of driftedTweaks) {
      if (typeof item.desired_enabled === "boolean") {
        next[item.id] = item.desired_enabled;
      }
    }
    setSelection(next);
    void openReviewFor(next);
  };

  const runDryRun = async () => {
    if (!plan || dryRunBusy || busy) return;
    setDryRunBusy(true);
    setApplyError(null);
    try {
      const record = await api.debloatApply(plan.token, consent, true);
      setDryRunResult(record);
    } catch (error) {
      setApplyError(errorMessage(error));
    } finally {
      setDryRunBusy(false);
    }
  };

  const wasBusyRef = useRef(false);

  useEffect(() => {
    if (!busy && !wasBusyRef.current) return;
    wasBusyRef.current = busy;
    void api.setBusy(busy).catch(() => {});
  }, [busy]);

  useEffect(
    () => () => {
      if (wasBusyRef.current) {
        wasBusyRef.current = false;
        void api.setBusy(false).catch(() => {});
      }
    },
    [],
  );

  const applyPlan = async () => {
    if (!plan) return;
    setBusy(true);
    setApplyError(null);
    setProgress(null);
    try {
      const record = createRestorePoint
        ? await api.debloatApply(plan.token, consent, false, true)
        : await api.debloatApply(plan.token, consent, false);
      setReviewOpen(false);
      setPlan(null);
      setConsent(false);
      setCreateRestorePoint(false);
      setSelection({});
      if (isInBackground()) {
        void signalBackgroundCompletion(t("debloat.applyComplete"));
      }
      await queryClient.invalidateQueries({ queryKey: ["debloat"] });
      const tone =
        record.status === "failed"
          ? "danger"
          : record.status === "partial"
            ? "neutral"
            : "success";
      const counts = recordCounts(record);
      const summary = t("debloat.applySummary", {
        changed: counts.changed,
        failed: counts.failed,
      });
      const restartNote =
        record.requires_restart !== "none"
          ? ` · ${t(restartKey[record.requires_restart])}`
          : "";
      const canRelaunchShell =
        counts.changed > 0 &&
        record.requires_restart !== "none" &&
        (record.platform === "windows" || record.platform === "macos");
      toast({
        title:
          record.status === "failed"
            ? t("debloat.applyFailed")
            : record.status === "partial"
              ? t("debloat.applyPartial")
              : t("debloat.applyComplete"),
        message: `${summary}${restartNote}`,
        tone,
        action: canRelaunchShell
          ? {
              label: t(
                record.platform === "windows"
                  ? "debloat.relaunchExplorer"
                  : "debloat.relaunchFinderDock",
              ),
              onClick: () =>
                void api.debloatRelaunchShell().catch((err: unknown) =>
                  toast({
                    title: t("errors.generic"),
                    message: errorMessage(err),
                    tone: "danger",
                  }),
                ),
            }
          : undefined,
      });
    } catch (error) {
      setApplyError(errorMessage(error));
    } finally {
      setBusy(false);
      setProgress(null);
    }
  };

  const closeReview = () => {
    setReviewOpen(false);
    setPlan(null);
    setApplyError(null);
    setDryRunResult(null);
    setConsent(false);
  };

  const exportProfile = async () => {
    const reqs =
      pending > 0
        ? selectionRequests(selection)
        : tweaks
            .filter((item) => item.available && isTweakApplied(item))
            .map((item) => ({
              id: item.id,
              enabled: Boolean(item.apply_enables),
            }));
    if (reqs.length === 0) return;
    try {
      const destPath = await api.pickSaveFile(
        t("debloat.exportProfile"),
        "dustbunny-debloat-profile.json",
        "json",
      );
      if (!destPath) return;
      const count = await api.debloatExportProfile(destPath, reqs);
      toast({
        title: t("debloat.exportProfileDone"),
        message: t("debloat.profileCount", {
          count: formatCount(count, locale),
        }),
        tone: "success",
      });
    } catch (error) {
      toast({
        title: t("errors.generic"),
        message: errorMessage(error),
        tone: "danger",
      });
    }
  };

  const importProfileFile = async (file: File) => {
    try {
      const text = await file.text();
      const requests = await api.debloatImportProfile(text);
      const next: DebloatSelection = {};
      for (const req of requests) {
        const tweak = tweaksById.get(req.id);
        if (!tweak || !tweak.available || tweak.enabled === null) continue;
        if (tweak.enabled !== req.enabled) next[req.id] = req.enabled;
      }
      setSelection(next);
      toast({
        title: t("debloat.importProfileDone"),
        message: t("debloat.profileCount", {
          count: formatCount(Object.keys(next).length, locale),
        }),
        tone: "success",
      });
    } catch (error) {
      toast({
        title: t("errors.generic"),
        message: errorMessage(error),
        tone: "danger",
      });
    }
  };

  const restoreAll = async () => {
    const count = data?.baseline.length ?? 0;
    if (count === 0) return;
    const confirmed = await confirmDestructive({
      title: t("debloat.restoreAllConfirmTitle"),
      message: t("debloat.restoreAllConfirmBody", { count }),
      okLabel: t("debloat.restoreAll"),
      cancelLabel: t("common.cancel"),
      tone: "primary",
    });
    if (!confirmed) return;
    setBusy(true);
    try {
      const record = await api.debloatRestoreAll(true);
      const counts = recordCounts(record);
      await queryClient.invalidateQueries({ queryKey: ["debloat"] });
      toast({
        title: t("debloat.restoreComplete"),
        message: t("debloat.restoreSummary", {
          changed: counts.changed,
          failed: counts.failed,
        }),
        tone: counts.failed > 0 ? "neutral" : "success",
      });
    } catch (error) {
      toast({
        title: t("debloat.restoreFailed"),
        message: errorMessage(error),
        tone: "danger",
      });
    } finally {
      setBusy(false);
      setProgress(null);
    }
  };

  const restoreRecord = async (
    record: DebloatHistoryRecord,
    tweakIds: string[],
  ) => {
    const count = tweakIds.length || record.items.length;
    const confirmed = await confirmDestructive({
      title: t("debloat.restoreConfirmTitle"),
      message: t("debloat.restoreConfirmBody", { count }),
      okLabel: t("debloat.restoreThisRun"),
      cancelLabel: t("common.cancel"),
      tone: "primary",
    });
    if (!confirmed) return;
    setBusy(true);
    try {
      const restored = await api.debloatRestore(record.id, tweakIds, true);
      const counts = recordCounts(restored);
      await queryClient.invalidateQueries({ queryKey: ["debloat"] });
      toast({
        title: t("debloat.restoreComplete"),
        message: t("debloat.restoreSummary", {
          changed: counts.changed,
          failed: counts.failed,
        }),
        tone: counts.failed > 0 ? "neutral" : "success",
      });
    } catch (error) {
      toast({
        title: t("debloat.restoreFailed"),
        message: errorMessage(error),
        tone: "danger",
      });
    } finally {
      setBusy(false);
      setProgress(null);
    }
  };

  const restoreItem = async (record: DebloatHistoryRecord, tweakId: string) => {
    const item = record.items.find((entry) => entry.tweak_id === tweakId);
    const confirmed = await confirmDestructive({
      title: t("debloat.restoreItemConfirmTitle"),
      message: t("debloat.restoreItemConfirmBody", {
        name: item?.name ?? tweakId,
      }),
      okLabel: t("debloat.restore"),
      cancelLabel: t("common.cancel"),
      tone: "primary",
    });
    if (!confirmed) return;
    setBusy(true);
    try {
      const restored = await api.debloatRestore(record.id, [tweakId], true);
      const counts = recordCounts(restored);
      await queryClient.invalidateQueries({ queryKey: ["debloat"] });
      toast({
        title: t("debloat.restoreComplete"),
        message: t("debloat.restoreSummary", {
          changed: counts.changed,
          failed: counts.failed,
        }),
        tone: counts.failed > 0 ? "neutral" : "success",
      });
    } catch (error) {
      toast({
        title: t("debloat.restoreFailed"),
        message: errorMessage(error),
        tone: "danger",
      });
    } finally {
      setBusy(false);
      setProgress(null);
    }
  };

  const supported = Boolean(desktop && data?.os.supported);

  const headerActions = data ? (
    <>
      {data.os.supported ? (
        <IconButton
          type="button"
          label={
            data.history.length > 0
              ? t("debloat.historyActionCount", { count: data.history.length })
              : t("debloat.historyAction")
          }
          onClick={() => setHistoryOpen(true)}
        >
          <ClockCounterClockwiseIcon />
        </IconButton>
      ) : null}
      {data.baseline.length > 0 ? (
        <IconButton
          type="button"
          label={t("debloat.restoreAllCount", {
            count: data.baseline.length,
          })}
          disabled={busy}
          onClick={restoreAll}
        >
          <ArrowCounterClockwiseIcon />
        </IconButton>
      ) : null}
      {data.os.supported ? (
        <>
          <IconButton
            type="button"
            label={t("debloat.exportProfile")}
            disabled={busy}
            onClick={() => void exportProfile()}
          >
            <DownloadSimpleIcon size={15} />
          </IconButton>
          <IconButton
            type="button"
            label={t("debloat.importProfile")}
            disabled={busy}
            onClick={() => importInputRef.current?.click()}
          >
            <UploadSimpleIcon size={15} />
          </IconButton>
          <input
            ref={importInputRef}
            type="file"
            accept=".json,application/json"
            hidden
            onChange={(event) => {
              const file = event.target.files?.[0];
              event.target.value = "";
              if (file) void importProfileFile(file);
            }}
          />
        </>
      ) : null}
      <IconButton
        type="button"
        label={t("debloat.refresh")}
        disabled={busy || overviewQuery.isFetching}
        onClick={() => void overviewQuery.refetch()}
      >
        <ArrowsClockwiseIcon
          size={15}
          className={cn(overviewQuery.isFetching && "is-spinning")}
        />
      </IconButton>
    </>
  ) : null;

  const ledgerTitle = hasSearch
    ? t("debloat.searchResultsTitle")
    : effectiveStatus === "pending"
      ? t("debloat.filterPending")
      : activeCategory === ALL_CATEGORIES
        ? t("debloat.allCategories")
        : t(categoryLabelKey(activeCategory), {
            defaultValue: categoryById.get(activeCategory)?.label ?? "",
          });

  const ledgerMeta = hasSearch
    ? t("debloat.matchCount", {
        count: visible.length,
        formatted: formatCount(visible.length, locale),
      })
    : null;

  const presetHintTarget = hoveredPreset ?? activePreset;
  const presetHint = presetHintTarget
    ? t(
        `debloat.preset${presetHintTarget.id.charAt(0).toUpperCase()}${presetHintTarget.id.slice(1)}Body`,
      )
    : t("debloat.presetsBody");

  const renderTweakRow = (tweak: DebloatTweak, inUnavailableGroup = false) => {
    const desired = selection[tweak.id] ?? tweak.enabled ?? false;
    const itemCategory = categoryById.get(tweak.category);
    return (
      <DebloatTweakRow
        key={tweak.id}
        tweak={tweak}
        categoryLabel={t(categoryLabelKey(tweak.category), {
          defaultValue: itemCategory?.label ?? tweak.category,
        })}
        showCategory={crossCategory}
        inUnavailableGroup={inUnavailableGroup}
        desired={desired}
        pending={tweak.id in selection}
        expanded={expanded.has(tweak.id)}
        onToggle={() => toggle(tweak)}
        onExpand={() => toggleExpanded(tweak.id)}
      />
    );
  };

  return (
    <Page
      className="debloat-page"
      mode={supported ? "fill" : "scroll"}
      header={
        <PageHeader
          title={t("debloat.title")}
          subtitle={t("debloat.subtitle")}
          actions={headerActions}
        />
      }
      footer={
        desktop && data ? (
          <PageFooter
            note={t("debloat.footer")}
            trust={t("debloat.footerTrust")}
          />
        ) : undefined
      }
    >
      {!desktop ? (
        <EmptyState
          icon={LaptopIcon}
          size="large"
          title={t("errors.notTauri")}
          body={t("errors.notTauriBody")}
        />
      ) : null}

      {desktop && overviewQuery.isPending ? (
        <span className="sr-only" role="status">
          {t("debloat.loading")}
        </span>
      ) : null}

      {desktop && overviewQuery.isError ? (
        <EmptyState
          size="large"
          icon={WarningIcon}
          title={t("debloat.errorTitle")}
          body={t("debloat.errorBody")}
          detail={errorMessage(overviewQuery.error)}
          action={{
            label: t("common.retry"),
            primary: true,
            onClick: () => void overviewQuery.refetch(),
          }}
        />
      ) : null}

      {desktop && data ? (
        <>
          {data.os.supported ? (
            <div
              className="debloat-meta-bar"
              aria-label={t("debloat.detected")}
            >
              <span className="debloat-meta-os">
                <PlatformMark platform={data.os.platform} size={15} />
                <strong>{data.os.name}</strong>
              </span>
              <span className="debloat-meta-sep" aria-hidden="true">
                ·
              </span>
              <span className="debloat-meta-version">
                {t("debloat.osMeta", {
                  version: data.os.version || "—",
                  build: data.os.build || "—",
                  arch: data.os.arch || "—",
                })}
              </span>
              <div className="debloat-capabilities">
                {data.os.capabilities.map((capability) => {
                  const Icon =
                    capability.id === "admin"
                      ? LockKeyIcon
                      : capabilityIcon(
                          capability.available,
                          capability.protected,
                        );
                  const capabilityKey = capabilityLabelKey[capability.id];
                  return (
                    <Tooltip key={capability.id} hint={capability.detail}>
                      <span
                        tabIndex={0}
                        className={cn(
                          "debloat-capability",
                          !capability.available &&
                            capability.id !== "admin" &&
                            "is-off",
                          capability.protected && "is-protected",
                        )}
                      >
                        <Icon size={12} aria-hidden="true" />
                        {capabilityKey ? t(capabilityKey) : capability.label}
                      </span>
                    </Tooltip>
                  );
                })}
              </div>
            </div>
          ) : (
            <section
              className="debloat-os is-unsupported"
              aria-labelledby="debloat-os-title"
            >
              <div className="debloat-os-mark" aria-hidden="true">
                <PlatformMark platform={data.os.platform} size={32} />
              </div>
              <div className="debloat-os-copy">
                <h2 id="debloat-os-title">{data.os.name}</h2>
                <p className="debloat-os-meta">
                  {t("debloat.osMeta", {
                    version: data.os.version || "—",
                    build: data.os.build || "—",
                    arch: data.os.arch || "—",
                  })}
                </p>
              </div>
              <div className="debloat-os-side">
                <Tag tone="danger">{t("debloat.unsupported")}</Tag>
              </div>
            </section>
          )}

          {data.os.supported && data.os.note ? (
            <Notice tone="neutral" icon={WarningIcon}>
              {data.os.note}
            </Notice>
          ) : null}

          {data.os.supported ? (
            <div className="debloat-workspace">
              <div className="debloat-layout">
                <Rail
                  className={cn("debloat-rail", hoveredPreset && "is-hovering")}
                  label={t("debloat.postureTitle")}
                >
                  <RailHead
                    className="debloat-rail-head"
                    inline
                    eyebrow={t("debloat.postureTitle")}
                    value={
                      <span
                        className={cn(
                          "debloat-posture-figure",
                          posture.previewing &&
                            posture.projectedPct !== posture.currentPct &&
                            "is-preview",
                          !posture.previewing &&
                            posture.currentPct === 100 &&
                            "is-complete",
                        )}
                      >
                        {posture.projectedPct}%
                      </span>
                    }
                  >
                    <span className="debloat-posture-track" aria-hidden="true">
                      <span
                        className="debloat-posture-fill is-current"
                        style={{ inlineSize: `${posture.keptPct}%` }}
                      />
                      <span
                        className="debloat-posture-fill is-preview"
                        style={{ inlineSize: `${posture.addedPct}%` }}
                      />
                      <span
                        className="debloat-posture-fill is-revert"
                        style={{ inlineSize: `${posture.revertedPct}%` }}
                      />
                    </span>
                    <p className="debloat-posture-sub">
                      {posture.previewing &&
                      posture.projectedPct !== posture.currentPct
                        ? t("debloat.postureProjected", {
                            from: posture.currentPct,
                            to: posture.projectedPct,
                          })
                        : t("debloat.postureCurrent", {
                            done: posture.currentHardened,
                            total: posture.totalAvailable,
                          })}
                    </p>
                    <p className="debloat-posture-hint">
                      {data.counts.disabled === 0
                        ? t("debloat.disabledNone")
                        : t("debloat.disabledHint", {
                            managed: data.counts.disabled_managed,
                            preexisting: data.counts.disabled_preexisting,
                          })}
                    </p>
                  </RailHead>

                  <div
                    className="debloat-rail-list"
                    role="group"
                    aria-label={t("debloat.categoriesLabel")}
                  >
                    {posture.byCategory.map((item) => {
                      const catKey = categoryLabelKey(item.id);
                      const label = t(catKey, { defaultValue: item.label });
                      const changed = item.projected !== item.current;
                      const active =
                        !hasSearch &&
                        effectiveStatus !== "pending" &&
                        activeCategory === item.id;
                      const catPending = pendingByCategory.get(item.id) ?? 0;
                      const kept = Math.min(item.current, item.projected);
                      const added = Math.max(0, item.projected - item.current);
                      const reverted = Math.max(
                        0,
                        item.current - item.projected,
                      );
                      const keptPct = (kept / item.total) * 100;
                      const addedPct = (added / item.total) * 100;
                      const revertedPct = (reverted / item.total) * 100;
                      return (
                        <button
                          key={item.id}
                          type="button"
                          className={cn(
                            "debloat-posture-item",
                            changed && "is-changed",
                            active && "is-active",
                            !changed &&
                              item.current === item.total &&
                              "is-complete",
                          )}
                          aria-pressed={active}
                          onClick={() => selectCategory(item.id)}
                        >
                          <span className="debloat-posture-item-head">
                            <Tooltip value={label}>
                              <span className="debloat-posture-label">
                                {label}
                              </span>
                            </Tooltip>
                            <span className="debloat-posture-nums">
                              {catPending > 0 ? (
                                <span
                                  className="debloat-rail-pending"
                                  aria-label={t("debloat.pendingSummary", {
                                    count: catPending,
                                  })}
                                >
                                  {catPending}
                                </span>
                              ) : null}
                              <strong className="debloat-posture-count">
                                {item.projected}/{item.total}
                              </strong>
                            </span>
                          </span>
                          <span
                            className="debloat-posture-track"
                            aria-hidden="true"
                          >
                            <span
                              className="debloat-posture-fill is-current"
                              style={{ inlineSize: `${keptPct}%` }}
                            />
                            <span
                              className="debloat-posture-fill is-preview"
                              style={{ inlineSize: `${addedPct}%` }}
                            />
                            <span
                              className="debloat-posture-fill is-revert"
                              style={{ inlineSize: `${revertedPct}%` }}
                            />
                          </span>
                        </button>
                      );
                    })}

                    <div className="debloat-rail-divider" aria-hidden="true" />
                    <button
                      type="button"
                      className={cn(
                        "debloat-posture-item debloat-rail-all",
                        !hasSearch &&
                          effectiveStatus !== "pending" &&
                          activeCategory === ALL_CATEGORIES &&
                          "is-active",
                      )}
                      aria-pressed={
                        !hasSearch &&
                        effectiveStatus !== "pending" &&
                        activeCategory === ALL_CATEGORIES
                      }
                      onClick={() => selectCategory(ALL_CATEGORIES)}
                    >
                      <span className="debloat-posture-item-head">
                        <span className="debloat-posture-label">
                          {t("debloat.allCategories")}
                        </span>
                        <strong className="debloat-posture-count">
                          {posture.projectedHardened}/{posture.totalAvailable}
                        </strong>
                      </span>
                    </button>
                  </div>
                </Rail>

                <section className="debloat-ledger">
                  {driftedTweaks.length > 0 ? (
                    <Notice
                      tone="warning"
                      actions={
                        <Button
                          type="button"
                          size="sm"
                          loading={planBusy}
                          onClick={reapplyDrifted}
                        >
                          {t("debloat.reapplyDrifted")}
                        </Button>
                      }
                    >
                      {t("debloat.driftNotice", {
                        count: driftedTweaks.length,
                        formatted: formatCount(driftedTweaks.length, locale),
                      })}
                    </Notice>
                  ) : null}
                  <div className="debloat-preset-strip">
                    <div className="debloat-preset-row">
                      <span className="debloat-preset-label">
                        {t("debloat.presetsTitle")}
                      </span>
                      <div
                        className="debloat-preset-group"
                        role="group"
                        aria-label={t("debloat.presetsTitle")}
                      >
                        {data.presets.map((preset) => {
                          const active = presetActive(preset);
                          const capitalization =
                            preset.id.charAt(0).toUpperCase() +
                            preset.id.slice(1);
                          return (
                            <button
                              key={preset.id}
                              type="button"
                              className={cn(
                                "debloat-preset-chip",
                                active && "is-active",
                              )}
                              aria-pressed={active}
                              onPointerEnter={() => enterPreset(preset)}
                              onPointerLeave={() => leavePreset(preset.id)}
                              onFocus={() => enterPreset(preset)}
                              onBlur={() => leavePreset(preset.id)}
                              onClick={() => {
                                if (active) {
                                  setSelection({});
                                } else {
                                  setSelection(
                                    presetSelections.get(preset.id) ??
                                      presetSelection(preset, tweaks),
                                  );
                                }
                              }}
                            >
                              {active ? (
                                <CheckIcon size={12} aria-hidden="true" />
                              ) : null}
                              <span>
                                {t(`debloat.preset${capitalization}`)}
                              </span>
                              <span className="debloat-preset-count">
                                {t("debloat.changeCount", {
                                  count: preset.available_count,
                                })}
                              </span>
                            </button>
                          );
                        })}
                      </div>
                    </div>
                    <p className="debloat-preset-hint">{presetHint}</p>
                  </div>

                  <div className="debloat-ledger-head">
                    <div className="debloat-ledger-title-row">
                      <h2>{ledgerTitle}</h2>
                      {ledgerMeta ? (
                        <span className="debloat-ledger-count">
                          {ledgerMeta}
                        </span>
                      ) : null}
                    </div>
                    <Toolbar variant="inline" className="debloat-toolbar">
                      <SearchField
                        containerClassName="debloat-search"
                        value={search}
                        onChange={setSearch}
                        placeholder={t("debloat.searchPlaceholder")}
                        label={t("debloat.searchPlaceholder")}
                        clearLabel={t("common.clear")}
                      />
                      <div
                        className="debloat-status-filters"
                        role="group"
                        aria-label={t("debloat.filterLabel")}
                      >
                        {(
                          [
                            ["all", t("debloat.filterAll")],
                            ["enabled", t("debloat.filterEnabled")],
                            ["optimized", t("debloat.filterOptimized")],
                          ] as const
                        ).map(([value, label]) => (
                          <button
                            key={value}
                            type="button"
                            className={cn(
                              "debloat-filter-pill",
                              effectiveStatus === value && "is-active",
                            )}
                            aria-pressed={effectiveStatus === value}
                            onClick={() => setStatusFilter(value)}
                          >
                            {label}
                          </button>
                        ))}
                        {pending > 0 ? (
                          <button
                            type="button"
                            className={cn(
                              "debloat-filter-pill",
                              effectiveStatus === "pending" && "is-active",
                            )}
                            aria-pressed={effectiveStatus === "pending"}
                            onClick={() =>
                              setStatusFilter((current) =>
                                current === "pending" ? "all" : "pending",
                              )
                            }
                          >
                            {t("debloat.filterPendingCount", {
                              count: pending,
                            })}
                          </button>
                        ) : null}
                      </div>
                      {pending > 0 ? (
                        <TextButton
                          type="button"
                          className="debloat-clear-btn"
                          onClick={() => setSelection({})}
                        >
                          {t("debloat.clearSelection")}
                        </TextButton>
                      ) : null}
                    </Toolbar>
                  </div>

                  <div className="debloat-ledger-scroll" ref={ledgerScrollRef}>
                    {visible.length === 0 ? (
                      <EmptyState
                        icon={MagnifyingGlassIcon}
                        title={t("debloat.noMatchesTitle")}
                        body={t("debloat.noMatchesBody")}
                        action={
                          hasSearch || effectiveStatus !== "all"
                            ? {
                                label: t("debloat.resetFilters"),
                                onClick: () => {
                                  setSearch("");
                                  setStatusFilter("all");
                                },
                              }
                            : undefined
                        }
                      />
                    ) : (
                      <>
                        {availableVisible.length > 0 ? (
                          <ul className="debloat-list">
                            {availableVisible.map((item) =>
                              renderTweakRow(item),
                            )}
                          </ul>
                        ) : null}

                        {unavailableVisible.length > 0 ? (
                          <div className="debloat-unavailable-group">
                            <button
                              type="button"
                              className="debloat-unavailable-toggle"
                              aria-expanded={unavailableExpanded}
                              onClick={() =>
                                setShowUnavailable((current) => !current)
                              }
                            >
                              {unavailableExpanded ? (
                                <CaretDownIcon size={14} aria-hidden="true" />
                              ) : (
                                <CaretRightIcon size={14} aria-hidden="true" />
                              )}
                              <span>
                                {t("debloat.unavailableGroup", {
                                  count: unavailableVisible.length,
                                })}
                              </span>
                            </button>
                            <Collapse open={unavailableExpanded}>
                              <ul className="debloat-list is-unavailable-list">
                                {unavailableVisible.map((item) =>
                                  renderTweakRow(item, true),
                                )}
                              </ul>
                            </Collapse>
                          </div>
                        ) : null}
                      </>
                    )}
                  </div>

                  {busy || progress ? (
                    <section
                      className="debloat-progress"
                      role="status"
                      aria-live="polite"
                      aria-busy={busy}
                    >
                      <div className="debloat-progress-copy">
                        <strong>
                          {progress ? progress.name : t("debloat.applying")}
                        </strong>
                        <span>
                          {progress
                            ? t("debloat.progressCount", {
                                done: Math.min(
                                  progress.index + 1,
                                  progress.total,
                                ),
                                total: progress.total,
                              })
                            : t("debloat.preparing")}
                        </span>
                      </div>
                      <div
                        className="debloat-progress-track"
                        aria-hidden="true"
                      >
                        <span
                          style={{
                            inlineSize: progress
                              ? `${Math.round(((progress.index + 1) / Math.max(progress.total, 1)) * 100)}%`
                              : "8%",
                          }}
                        />
                      </div>
                      {progress?.message ? (
                        <p className="debloat-progress-message">
                          {progress.message}
                        </p>
                      ) : null}
                    </section>
                  ) : null}

                  {pending > 0 ? (
                    <SelectionBar
                      className="debloat-selection-bar"
                      label={t("debloat.pendingSummary", { count: pending })}
                    >
                      {effectiveStatus !== "pending" ? (
                        <TextButton
                          type="button"
                          onClick={() => setStatusFilter("pending")}
                        >
                          {t("debloat.viewPending")}
                        </TextButton>
                      ) : null}
                      <Button
                        type="button"
                        variant="primary"
                        loading={planBusy}
                        disabled={busy}
                        onClick={() => void openReview()}
                      >
                        {t("debloat.review")}
                      </Button>
                    </SelectionBar>
                  ) : null}
                </section>
              </div>
            </div>
          ) : (
            <section className="debloat-unsupported">
              <WarningIcon size={22} aria-hidden="true" />
              <h2>{t("debloat.unsupportedTitle")}</h2>
              <p>{data.os.note ?? t("debloat.unsupportedBody")}</p>
            </section>
          )}
        </>
      ) : null}

      {desktop && data ? (
        <DebloatHistory
          open={historyOpen}
          onOpenChange={setHistoryOpen}
          history={data.history}
          baseline={data.baseline}
          busy={busy}
          locale={locale}
          onRestoreAll={() => void restoreAll()}
          onRestoreRecord={(record, tweakIds) =>
            void restoreRecord(record, tweakIds)
          }
          onRestoreItem={(record, tweakId) => void restoreItem(record, tweakId)}
        />
      ) : null}

      <DebloatReviewDialog
        open={reviewOpen}
        plan={plan}
        consent={consent}
        createRestorePoint={createRestorePoint}
        busy={busy}
        dryRunBusy={dryRunBusy}
        dryRunResult={dryRunResult}
        error={applyError}
        onConsentChange={setConsent}
        onCreateRestorePointChange={setCreateRestorePoint}
        onClose={closeReview}
        onDryRun={() => void runDryRun()}
        onApply={() => void applyPlan()}
      />
    </Page>
  );
}
