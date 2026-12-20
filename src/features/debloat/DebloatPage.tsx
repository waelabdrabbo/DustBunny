import { useEffect, useMemo, useRef, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  ArrowCounterClockwiseIcon,
  ArrowsClockwiseIcon,
  CheckIcon,
  ClockCounterClockwiseIcon,
  DesktopIcon,
  DownloadSimpleIcon,
  GearSixIcon,
  InfoIcon,
  KeyIcon,
  LockSimpleIcon,
  MagnifyingGlassIcon,
  PackageIcon,
  ShieldCheckIcon,
  ShieldIcon,
  TerminalIcon,
  UploadSimpleIcon,
  UserCheckIcon,
  WarningIcon,
} from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import * as Popover from "@radix-ui/react-popover";
import Page from "@/app/Page";
import SearchField from "@/components/SearchField";
import SelectionBar from "@/components/SelectionBar";
import Notice from "@/components/Notice";
import { api, isTauri, onDebloatProgress } from "@/lib/api";
import { confirmDestructive } from "@/lib/confirm";
import { signalIfInBackground } from "@/lib/window";
import { errorMessage } from "@/lib/errors";
import { useFeedbackState, type FeedbackNotice } from "@/lib/feedback";
import { cn, formatCount } from "@/lib/format";
import {
  capabilityLabelKey,
  categoryLabelKey,
  debloatOverviewQuery,
  filterTweaks,
  groupByCategory,
  isPostureEligible,
  isTweakApplied,
  localizedState,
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
import BrandIllustration from "@/components/BrandIllustration";
import Button from "@/components/Button";
import { ChipButton } from "@/components/Chip";
import Collapse from "@/components/Collapse";
import { DisclosureChevron } from "@/components/Disclosure";
import EmptyState from "@/components/EmptyState";
import IconButton from "@/components/IconButton";
import PageHeader from "@/components/PageHeader";
import SectionFeedback from "@/components/SectionFeedback";
import { useRowFeedback } from "@/lib/useRowFeedback";
import Tag from "@/components/Tag";
import Tooltip from "@/components/Tooltip";
import DebloatHistory from "./DebloatHistory";
import DebloatProgress from "./DebloatProgress";
import CleanupResultDialog, {
  type CleanupResultSummary,
} from "@/components/CleanupResultDialog";
import DebloatReviewDialog from "./DebloatReviewDialog";
import DebloatSkeleton from "./DebloatSkeleton";
import DebloatTweakRow from "./DebloatTweakRow";
import PlatformMark from "./PlatformMark";
import StartupItemsView from "./StartupItemsView";
import "./debloat.css";
import Rail, { RailFooter, RailHead } from "@/components/Rail";
import SegmentedControl from "@/components/SegmentedControl";
import Toolbar from "@/components/Toolbar";

const ALL_CATEGORIES = "__all__";

function capabilityIcon(
  id: string,
  available: boolean,
  protectedState: boolean,
) {
  if (!available && id !== "admin") return WarningIcon;
  switch (id) {
    case "launchd":
    case "systemd":
      return GearSixIcon;
    case "spotlight":
      return MagnifyingGlassIcon;
    case "sip":
      return LockSimpleIcon;
    case "admin":
      return KeyIcon;
    case "powershell":
      return TerminalIcon;
    case "winget":
    case "package_manager":
    case "flatpak":
      return PackageIcon;
    case "defender":
    case "firewall":
      return ShieldIcon;
    case "uac":
      return UserCheckIcon;
    case "desktop":
      return DesktopIcon;
    default:
      return protectedState ? ShieldIcon : CheckIcon;
  }
}

function recordCounts(record: DebloatHistoryRecord) {
  return {
    changed: record.items.filter((item) => item.status === "changed").length,
    failed: record.items.filter((item) => item.status === "failed").length,
  };
}

const MIN_PROGRESS_MS = 1400;
const FULL_HOLD_MS = 450;

export default function DebloatPage() {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const queryClient = useQueryClient();
  const feedback = useFeedbackState();
  const [activeTab, setActiveTab] = useState<"tweaks" | "startup">("tweaks");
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
  const runStartedAt = useRef(0);
  const progressSeen = useRef(false);
  const [result, setResult] = useState<CleanupResultSummary | null>(null);
  const [resultRecord, setResultRecord] = useState<DebloatHistoryRecord | null>(
    null,
  );
  const [resultOpen, setResultOpen] = useState(false);
  const [resultKind, setResultKind] = useState<"apply" | "restore">("apply");
  const [resultRelaunch, setResultRelaunch] = useState<{
    windows: boolean;
  } | null>(null);
  const resultFeedback = useFeedbackState();
  const historyFeedback = useFeedbackState();
  const historyRows = useRowFeedback<string>();
  const [restoringKey, setRestoringKey] = useState<string | null>(null);
  const importInputRef = useRef<HTMLInputElement>(null);

  const desktop = isTauri();
  const overviewQuery = useQuery({
    ...debloatOverviewQuery,
    queryFn: () => api.debloatOverview(),
    enabled: desktop,
  });
  const data = overviewQuery.data;
  const showSkeleton = desktop && overviewQuery.isPending;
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
  const resultGroups = useMemo(
    () =>
      groupByCategory(
        (resultRecord?.items ?? []).filter((item) => item.status === "changed"),
        (item) => item.category,
      ),
    [resultRecord],
  );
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
      if (disposed) return;
      progressSeen.current = true;
      setProgress(event);
    })
      .then((cleanup) => {
        if (disposed) cleanup();
        else unlisten = cleanup;
      })
      .catch((error) => console.warn("event listener unavailable", error));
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
      feedback.notifySection("debloat.plan", {
        tone: "error",
        title: t("debloat.planFailed"),
        message: errorMessage(error),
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
    void api.setBusy("debloat", busy).catch(() => {});
  }, [busy]);

  useEffect(
    () => () => {
      if (wasBusyRef.current) {
        wasBusyRef.current = false;
        void api.setBusy("debloat", false).catch(() => {});
      }
    },
    [],
  );

  const beginRun = () => {
    runStartedAt.current = Date.now();
    progressSeen.current = false;
    setProgress(null);
  };

  /**
   * A fast run would flash its progress; once it has shown, fill the bar and
   * keep it up long enough to be read before the result replaces it.
   */
  /** Re-reads only the tweaks a run touched; a full read if that fails. */
  const refreshOverview = async (ids: string[]) => {
    try {
      const next = await api.debloatOverview(ids);
      await queryClient.cancelQueries({
        queryKey: debloatOverviewQuery.queryKey,
      });
      queryClient.setQueryData(debloatOverviewQuery.queryKey, next);
    } catch {
      await queryClient.invalidateQueries({
        queryKey: debloatOverviewQuery.queryKey,
      });
    }
  };

  const settleProgress = async () => {
    if (!progressSeen.current) return;
    setProgress((current) =>
      current && current.status !== "authorizing"
        ? { ...current, index: current.total - 1 }
        : current,
    );
    const elapsed = Date.now() - runStartedAt.current;
    await new Promise((resolve) =>
      window.setTimeout(
        resolve,
        Math.max(MIN_PROGRESS_MS - elapsed, FULL_HOLD_MS),
      ),
    );
  };

  const showRecordResult = (
    record: DebloatHistoryRecord,
    kind: "apply" | "restore",
  ) => {
    const counts = recordCounts(record);
    const titles =
      kind === "apply"
        ? {
            failed: "debloat.applyFailed",
            partial: "debloat.applyPartial",
            done: "debloat.applyComplete",
          }
        : {
            failed: "debloat.restoreFailed",
            partial: "debloat.restorePartial",
            done: "debloat.restoreComplete",
          };
    const canRelaunchShell =
      counts.changed > 0 &&
      record.requires_restart !== "none" &&
      (record.platform === "windows" || record.platform === "macos");
    setResult({
      title: t(
        record.status === "failed"
          ? titles.failed
          : record.status === "partial"
            ? titles.partial
            : titles.done,
      ),
      description: t(
        kind === "apply" ? "debloat.applySummary" : "debloat.restoreSummary",
        { changed: counts.changed, failed: counts.failed },
      ),
      failedLabel: t(
        kind === "apply"
          ? "debloat.resultApplyFailed"
          : "debloat.resultRestoreFailed",
        { count: counts.failed },
      ),
      tone:
        record.status === "failed"
          ? "error"
          : record.status === "partial"
            ? "warning"
            : "success",
      removed: counts.changed,
      failed: counts.failed,
      bytes: 0,
      mode: "permanent",
      hideZeroBytes: true,
      errors: record.items
        .filter((item) => item.status === "failed")
        .map((item) => ({
          path: item.name,
          message: item.message || item.status,
        })),
    });
    setResultKind(kind);
    setResultRecord(record);
    setResultRelaunch(
      canRelaunchShell ? { windows: record.platform === "windows" } : null,
    );
    setResultOpen(true);
  };

  const applyPlan = async () => {
    if (!plan) return;
    setBusy(true);
    setApplyError(null);
    beginRun();
    setResult(null);
    setResultRecord(null);
    setResultRelaunch(null);
    try {
      const record = createRestorePoint
        ? await api.debloatApply(plan.token, consent, false, true)
        : await api.debloatApply(plan.token, consent, false);
      await Promise.all([
        settleProgress(),
        refreshOverview(plan.changes.map((change) => change.tweak.id)),
      ]);
      setProgress(null);
      setReviewOpen(false);
      setPlan(null);
      setConsent(false);
      setCreateRestorePoint(false);
      setSelection({});
      showRecordResult(record, "apply");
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
      feedback.notifySection("debloat.export", {
        title: t("debloat.exportProfileDone"),
        message: t("debloat.profileCount", {
          count: formatCount(count, locale),
        }),
        tone: "success",
      });
    } catch (error) {
      feedback.notifySection("debloat.export", {
        tone: "error",
        title: t("errors.generic"),
        message: errorMessage(error),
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
      feedback.notifySection("debloat.import", {
        title: t("debloat.importProfileDone"),
        message: t("debloat.profileCount", {
          count: formatCount(Object.keys(next).length, locale),
        }),
        tone: "success",
      });
    } catch (error) {
      feedback.notifySection("debloat.import", {
        tone: "error",
        title: t("errors.generic"),
        message: errorMessage(error),
      });
    }
  };

  const reportRestoreError = (error: unknown) => {
    const notice: FeedbackNotice = {
      tone: "error",
      title: t("debloat.restoreFailed"),
      message: errorMessage(error),
    };
    if (historyOpen) historyFeedback.notify(notice);
    else feedback.notifySection("debloat.restore", notice);
  };

  const finishBatchRestore = async (record: DebloatHistoryRecord) => {
    await Promise.all([
      settleProgress(),
      refreshOverview(record.items.map((item) => item.tweak_id)),
    ]);
    setHistoryOpen(false);
    showRecordResult(record, "restore");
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
    beginRun();
    try {
      const record = await api.debloatRestoreAll(true);
      await finishBatchRestore(record);
    } catch (error) {
      reportRestoreError(error);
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
    beginRun();
    try {
      const restored = await api.debloatRestore(record.id, tweakIds, true);
      await finishBatchRestore(restored);
    } catch (error) {
      reportRestoreError(error);
    } finally {
      setBusy(false);
      setProgress(null);
    }
  };

  const itemRestoreNotice = (
    restored: DebloatHistoryRecord,
    tweakId: string,
  ): FeedbackNotice => {
    const entry = restored.items.find((item) => item.tweak_id === tweakId);
    if (!entry || entry.status !== "changed") {
      return {
        tone: "error",
        title: t("debloat.restoreFailed"),
        message: entry?.message || undefined,
      };
    }
    const relaunch =
      restored.requires_restart !== "none" &&
      (restored.platform === "windows" || restored.platform === "macos");
    return {
      tone: "success",
      message: [
        t("debloat.restoreItemDone", {
          state: localizedState(t, entry.after_label),
        }),
        restored.requires_restart !== "none"
          ? t(restartKey[restored.requires_restart])
          : null,
      ]
        .filter(Boolean)
        .join(" · "),
      action: relaunch
        ? {
            label: t(
              restored.platform === "windows"
                ? "debloat.relaunchExplorer"
                : "debloat.relaunchFinderDock",
            ),
            onClick: () =>
              void api.debloatRelaunchShell().catch((error: unknown) =>
                historyRows.report(`${restored.id}:${tweakId}`, {
                  tone: "error",
                  title: t("errors.generic"),
                  message: errorMessage(error),
                }),
              ),
          }
        : undefined,
    };
  };

  const restoreItem = async (record: DebloatHistoryRecord, tweakId: string) => {
    const item = record.items.find((entry) => entry.tweak_id === tweakId);
    const rowKey = `${record.id}:${tweakId}`;
    historyRows.clear(rowKey);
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
    setProgress(null);
    setRestoringKey(rowKey);
    try {
      const restored = await api.debloatRestore(record.id, [tweakId], true);
      await refreshOverview([tweakId]);
      historyRows.report(rowKey, itemRestoreNotice(restored, tweakId));
      signalIfInBackground(t("debloat.restoreComplete"));
    } catch (error) {
      historyRows.report(rowKey, {
        tone: "error",
        title: t("debloat.restoreFailed"),
        message: errorMessage(error),
      });
    } finally {
      setBusy(false);
      setProgress(null);
      setRestoringKey(null);
    }
  };

  const pageRunProgress =
    busy && progress && !reviewOpen && !historyOpen ? progress : null;
  const supported = Boolean(desktop && data?.os.supported);
  const fillMode =
    desktop && (overviewQuery.isPending || showSkeleton || supported);

  const headerActions =
    data && data.os.supported ? (
      <SegmentedControl
        label={t("debloat.startup.tabsLabel")}
        value={activeTab}
        onChange={setActiveTab}
        options={[
          { value: "tweaks", label: t("debloat.startup.tabTweaks") },
          { value: "startup", label: t("debloat.startup.tabStartup") },
        ]}
      />
    ) : null;

  const panelActions = data ? (
    <div className="debloat-panel-actions">
      {data.os.supported ? (
        <IconButton
          type="button"
          size="sm"
          label={
            data.history.length > 0
              ? t("debloat.historyActionCount", { count: data.history.length })
              : t("debloat.historyAction")
          }
          onClick={() => setHistoryOpen(true)}
        >
          <ClockCounterClockwiseIcon size={15} />
        </IconButton>
      ) : null}
      {data.baseline.length > 0 ? (
        <IconButton
          type="button"
          size="sm"
          label={t("debloat.restoreAllCount", {
            count: data.baseline.length,
          })}
          disabled={busy}
          onClick={restoreAll}
        >
          <ArrowCounterClockwiseIcon size={15} />
        </IconButton>
      ) : null}
      {data.os.supported ? (
        <>
          <IconButton
            type="button"
            size="sm"
            label={t("debloat.exportProfile")}
            disabled={busy}
            onClick={() => void exportProfile()}
          >
            <DownloadSimpleIcon size={15} />
          </IconButton>
          <IconButton
            type="button"
            size="sm"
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
        size="sm"
        label={t("debloat.refresh")}
        disabled={busy || overviewQuery.isFetching}
        onClick={() => {
          void overviewQuery.refetch().then((result) => {
            if (!result.error) {
              feedback.notifySection("debloat.refresh", {
                tone: "success",
                message: t("debloat.refreshed"),
              });
            }
          });
        }}
      >
        <ArrowsClockwiseIcon
          size={15}
          className={cn(overviewQuery.isFetching && "is-spinning")}
        />
      </IconButton>
    </div>
  ) : null;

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
      feedback={feedback}
      mode={fillMode ? "fill" : "scroll"}
      header={<PageHeader title={t("debloat.title")} actions={headerActions} />}
    >
      {!desktop ? (
        <EmptyState
          illustration={<BrandIllustration kind="desktop-only" />}
          size="large"
          title={t("errors.notTauri")}
          body={t("errors.notTauriBody")}
        />
      ) : null}

      {showSkeleton ? (
        <DebloatSkeleton label={t("debloat.loading")} />
      ) : desktop && overviewQuery.isPending ? (
        <span className="sr-only" role="status">
          {t("debloat.loading")}
        </span>
      ) : null}

      {desktop && overviewQuery.isError && !showSkeleton ? (
        <EmptyState
          size="large"
          illustration={<BrandIllustration kind="error" />}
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

      {desktop && data && !showSkeleton ? (
        <>
          {!data.os.supported ? (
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
          ) : null}

          {data.os.supported && data.os.note ? (
            <Notice tone="neutral" icon={WarningIcon}>
              {data.os.note}
            </Notice>
          ) : null}

          {data.os.supported && activeTab === "startup" ? (
            <div className="debloat-workspace">
              <StartupItemsView
                onHistoryUpdated={() => void overviewQuery.refetch()}
                onOpenHistory={() => setHistoryOpen(true)}
                historyCount={data.history.length}
              />
            </div>
          ) : data.os.supported ? (
            <div className="debloat-workspace">
              <div className="debloat-layout">
                <Rail
                  className="debloat-rail"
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

                  <div className="debloat-rail-divider" aria-hidden="true" />

                  <div className="debloat-preset-strip">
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
                        const nextSelection =
                          presetSelections.get(preset.id) ??
                          presetSelection(preset, tweaks);
                        const remainingChanges =
                          Object.keys(nextSelection).length;
                        const alreadyApplied =
                          remainingChanges === 0 && !active;
                        const capitalization =
                          preset.id.charAt(0).toUpperCase() +
                          preset.id.slice(1);
                        return (
                          <ChipButton
                            key={preset.id}
                            className={cn(
                              "debloat-preset-chip",
                              active && "is-active",
                            )}
                            aria-pressed={active}
                            disabled={alreadyApplied}
                            onPointerEnter={() => enterPreset(preset)}
                            onPointerLeave={() => leavePreset(preset.id)}
                            onFocus={() => enterPreset(preset)}
                            onBlur={() => leavePreset(preset.id)}
                            onClick={() => {
                              if (active) {
                                setSelection({});
                              } else {
                                setSelection(nextSelection);
                              }
                            }}
                          >
                            <span className="debloat-preset-name">
                              {active || alreadyApplied ? (
                                <CheckIcon size={12} aria-hidden="true" />
                              ) : null}
                              <span>
                                {t(`debloat.preset${capitalization}`)}
                              </span>
                            </span>
                            <span className="debloat-preset-count">
                              {alreadyApplied
                                ? t("debloat.presetApplied")
                                : t("debloat.changeCount", {
                                    count: remainingChanges,
                                  })}
                            </span>
                          </ChipButton>
                        );
                      })}
                    </div>
                  </div>

                  <RailFooter
                    className="debloat-rail-foot"
                    aria-label={t("debloat.detected")}
                    actions={
                      <Popover.Root>
                        <Popover.Trigger asChild>
                          <IconButton
                            type="button"
                            size="sm"
                            label={t("debloat.capabilities")}
                            className="debloat-capabilities-trigger"
                          >
                            <InfoIcon aria-hidden="true" />
                          </IconButton>
                        </Popover.Trigger>
                        <Popover.Portal>
                          <Popover.Content
                            className="debloat-capabilities-popover"
                            align="start"
                            side="top"
                            sideOffset={8}
                            collisionPadding={8}
                            aria-label={t("debloat.capabilities")}
                          >
                            <div className="debloat-capabilities-head">
                              <span className="debloat-meta-os">
                                <PlatformMark
                                  platform={data.os.platform}
                                  size={15}
                                />
                                <strong>{data.os.name}</strong>
                              </span>
                              <span className="debloat-meta-version">
                                {t("debloat.osMeta", {
                                  version: data.os.version || "—",
                                  build: data.os.build || "—",
                                  arch: data.os.arch || "—",
                                })}
                              </span>
                            </div>
                            <ul className="debloat-capabilities">
                              {data.os.capabilities.map((capability) => {
                                const Icon = capabilityIcon(
                                  capability.id,
                                  capability.available,
                                  capability.protected,
                                );
                                const capabilityKey =
                                  capabilityLabelKey[capability.id];
                                return (
                                  <li
                                    key={capability.id}
                                    className={cn(
                                      "debloat-capability",
                                      !capability.available &&
                                        capability.id !== "admin" &&
                                        "is-off",
                                    )}
                                  >
                                    <Icon size={14} aria-hidden="true" />
                                    <span className="debloat-capability-copy">
                                      <span className="debloat-capability-name">
                                        {capabilityKey
                                          ? t(capabilityKey)
                                          : capability.label}
                                      </span>
                                      {capability.detail ? (
                                        <span className="debloat-capability-detail">
                                          {capability.detail}
                                        </span>
                                      ) : null}
                                    </span>
                                  </li>
                                );
                              })}
                            </ul>
                            <p className="debloat-meta-guard">
                              <ShieldCheckIcon size={14} aria-hidden="true" />
                              <span>{t("debloat.guarded")}</span>
                            </p>
                          </Popover.Content>
                        </Popover.Portal>
                      </Popover.Root>
                    }
                  >
                    <span className="rail-panel-foot-title">
                      <PlatformMark platform={data.os.platform} size={13} />
                      <span>{data.os.name}</span>
                    </span>
                    <span className="rail-panel-foot-meta">
                      {[data.os.build, data.os.arch]
                        .filter(Boolean)
                        .join(" · ") || data.os.version}
                    </span>
                  </RailFooter>
                </Rail>

                <section className="debloat-ledger">
                  {driftedTweaks.length > 0 ? (
                    <Notice
                      className="debloat-drift-notice"
                      tone="warning"
                      icon={WarningIcon}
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
                  <div className="debloat-ledger-head">
                    <Toolbar variant="inline" className="debloat-toolbar">
                      <SearchField
                        containerClassName="debloat-search"
                        value={search}
                        onChange={setSearch}
                        placeholder={t("debloat.searchPlaceholder")}
                        label={t("debloat.searchPlaceholder")}
                        clearLabel={t("common.clear")}
                      />
                      <SegmentedControl
                        label={t("debloat.filterLabel")}
                        value={effectiveStatus}
                        onChange={(value) =>
                          setStatusFilter((current) =>
                            value === "pending" && current === "pending"
                              ? "all"
                              : value,
                          )
                        }
                        options={[
                          { value: "all", label: t("debloat.filterAll") },
                          {
                            value: "enabled",
                            label: t("debloat.filterEnabled"),
                          },
                          {
                            value: "optimized",
                            label: t("debloat.filterOptimized"),
                          },
                          ...(pending > 0
                            ? [
                                {
                                  value: "pending" as const,
                                  label: t("debloat.filterPendingCount", {
                                    count: pending,
                                  }),
                                },
                              ]
                            : []),
                        ]}
                      />
                      <div className="debloat-toolbar-end">{panelActions}</div>
                    </Toolbar>
                    <SectionFeedback anchor="debloat.export" />
                    <SectionFeedback anchor="debloat.import" />
                    <SectionFeedback anchor="debloat.restore" />
                    <SectionFeedback anchor="debloat.refresh" />
                  </div>

                  <div className="debloat-ledger-scroll" ref={ledgerScrollRef}>
                    {visible.length === 0 ? (
                      <EmptyState
                        illustration={<BrandIllustration kind="search-empty" />}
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
                              <DisclosureChevron
                                open={unavailableExpanded}
                                placement="leading"
                                size={14}
                              />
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

                  <SectionFeedback
                    anchor="debloat.plan"
                    className="debloat-inline-feedback"
                  />

                  {pending > 0 || pageRunProgress ? (
                    <SelectionBar
                      className="debloat-selection-bar"
                      label={t("debloat.pendingSummary", { count: pending })}
                      status={
                        pageRunProgress ? (
                          <DebloatProgress progress={pageRunProgress} />
                        ) : undefined
                      }
                    >
                      <Button
                        type="button"
                        size="sm"
                        variant="ghost"
                        disabled={busy || planBusy}
                        onClick={() => setSelection({})}
                      >
                        {t("common.clear")}
                      </Button>
                      {effectiveStatus !== "pending" ? (
                        <Button
                          type="button"
                          size="sm"
                          variant="ghost"
                          onClick={() => setStatusFilter("pending")}
                        >
                          {t("debloat.viewPending")}
                        </Button>
                      ) : null}
                      <Button
                        type="button"
                        size="sm"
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
          onOpenChange={(open) => {
            setHistoryOpen(open);
            if (!open) historyRows.clearAll();
          }}
          history={data.history}
          baseline={data.baseline}
          busy={busy}
          locale={locale}
          onRestoreAll={() => void restoreAll()}
          onRestoreRecord={(record, tweakIds) =>
            void restoreRecord(record, tweakIds)
          }
          onRestoreItem={(record, tweakId) => void restoreItem(record, tweakId)}
          feedback={historyFeedback}
          itemFeedback={historyRows.items}
          progress={busy ? progress : null}
          restoringKey={restoringKey}
          onDismissItemFeedback={historyRows.clear}
        />
      ) : null}

      <DebloatReviewDialog
        open={reviewOpen}
        plan={plan}
        consent={consent}
        createRestorePoint={createRestorePoint}
        busy={busy}
        progress={progress}
        dryRunBusy={dryRunBusy}
        dryRunResult={dryRunResult}
        error={applyError}
        onConsentChange={setConsent}
        onCreateRestorePointChange={setCreateRestorePoint}
        onClose={closeReview}
        onDryRun={() => void runDryRun()}
        onApply={() => void applyPlan()}
      />

      <CleanupResultDialog
        open={resultOpen}
        onOpenChange={(open) => {
          setResultOpen(open);
          if (!open) {
            setResultRelaunch(null);
            setResultRecord(null);
          }
        }}
        summary={result}
        activity={null}
        className="debloat-result-dialog"
        feedback={resultFeedback}
        details={
          resultRecord ? (
            <>
              {resultGroups.length > 0 ? (
                <section className="debloat-result-changes">
                  <h3>
                    {t(
                      resultKind === "restore"
                        ? "debloat.resultRestored"
                        : "debloat.resultChanges",
                    )}
                  </h3>
                  <div className="debloat-result-groups">
                    {resultGroups.map((group) => (
                      <section
                        key={group.category}
                        className="debloat-result-group"
                        aria-label={t(categoryLabelKey(group.category))}
                      >
                        <h4>{t(categoryLabelKey(group.category))}</h4>
                        <ul>
                          {group.items.map((item) => (
                            <li key={item.tweak_id}>
                              <CheckIcon
                                size={13}
                                aria-hidden="true"
                                className="debloat-result-mark"
                              />
                              <span className="debloat-result-name" dir="auto">
                                {item.name}
                              </span>
                              <span className="debloat-result-shift">
                                <span>
                                  {localizedState(t, item.before_label)}
                                </span>
                                <span aria-hidden="true">→</span>
                                <span>
                                  {localizedState(t, item.after_label)}
                                </span>
                              </span>
                            </li>
                          ))}
                        </ul>
                      </section>
                    ))}
                  </div>
                </section>
              ) : null}
              {resultGroups.length === 0 &&
              !resultRecord.items.some((item) => item.status === "failed") ? (
                <p className="debloat-result-note">
                  {t("debloat.resultNoChanges")}
                </p>
              ) : null}
            </>
          ) : null
        }
        notice={
          resultRecord && resultRecord.requires_restart !== "none" ? (
            <p className="debloat-result-restart">
              <ArrowsClockwiseIcon size={13} aria-hidden="true" />
              {t("debloat.resultRestartHint", {
                action: t(restartKey[resultRecord.requires_restart]),
              })}
            </p>
          ) : null
        }
        actions={
          resultRelaunch ? (
            <Button
              type="button"
              onClick={() =>
                void api.debloatRelaunchShell().catch((error: unknown) =>
                  resultFeedback.notify({
                    tone: "error",
                    title: t("errors.generic"),
                    message: errorMessage(error),
                  }),
                )
              }
            >
              {t(
                resultRelaunch.windows
                  ? "debloat.relaunchExplorer"
                  : "debloat.relaunchFinderDock",
              )}
            </Button>
          ) : undefined
        }
      />
    </Page>
  );
}
