import { useEffect, useMemo, useRef, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  AlertTriangle,
  Check,
  Laptop,
  LockKeyhole,
  RefreshCw,
  RotateCcw,
  Search,
  ShieldCheck,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import Page from "@/app/Page";
import SearchField from "@/components/SearchField";
import SelectionBar from "@/components/SelectionBar";
import Notice from "@/components/Notice";
import { api, isTauri, onDebloatProgress } from "@/lib/api";
import { confirmDestructive } from "@/lib/confirm";
import { isInBackground, signalBackgroundCompletion } from "@/lib/window";
import { errorMessage } from "@/lib/errors";
import { cn } from "@/lib/format";
import { useAppStore } from "@/lib/store";
import {
  capabilityLabelKey,
  categoryLabelKey,
  debloatOverviewQuery,
  filterTweaks,
  pendingCount,
  presetSelection,
  recommendedSelection,
  sameSelection,
  selectionRequests,
  toggleTweak,
  type DebloatSelection,
} from "@/lib/debloat";
import type {
  DebloatHistoryRecord,
  DebloatPlan,
  DebloatPreset,
  DebloatProgressEvent,
  DebloatTweak,
} from "@/lib/types";
import Button from "@/components/Button";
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

function capabilityIcon(available: boolean, protectedState: boolean) {
  if (protectedState) return ShieldCheck;
  return available ? Check : AlertTriangle;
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
  const [category, setCategory] = useState<string | null>(null);
  const [search, setSearch] = useState("");
  const [selection, setSelection] = useState<DebloatSelection>({});
  const [hoveredPreset, setHoveredPreset] = useState<DebloatPreset | null>(
    null,
  );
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
  const [preview, setPreview] = useState<DebloatHistoryRecord | null>(null);
  const [busy, setBusy] = useState(false);
  const [planBusy, setPlanBusy] = useState(false);
  const [applyError, setApplyError] = useState<string | null>(null);
  const [progress, setProgress] = useState<DebloatProgressEvent | null>(null);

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
  const visible = useMemo(
    () => filterTweaks(tweaks, search, category),
    [tweaks, search, category],
  );
  const pending = pendingCount(selection);
  const presetSelections = useMemo(() => {
    const map = new Map<string, DebloatSelection>();
    for (const preset of data?.presets ?? []) {
      map.set(preset.id, presetSelection(preset, tweaks));
    }
    return map;
  }, [data?.presets, tweaks]);

  const posture = useMemo(() => {
    const previewSelection = hoveredPreset
      ? (presetSelections.get(hoveredPreset.id) ??
        presetSelection(hoveredPreset, tweaks))
      : selection;
    const totalAvailable = tweaks.filter((item) => item.available).length;
    const byCategory = categories.map((cat) => {
      const catTweaks = tweaks.filter(
        (item) => item.category === cat.id && item.available,
      );
      let current = 0;
      let projected = 0;
      for (const item of catTweaks) {
        const isDisabled = item.enabled === false;
        const target = previewSelection[item.id];
        const nextDisabled =
          target !== undefined ? target === false : isDisabled;
        if (isDisabled) current += 1;
        if (nextDisabled) projected += 1;
      }
      return {
        id: cat.id,
        label: cat.label,
        total: catTweaks.length,
        current,
        projected,
      };
    });
    const currentHardened = byCategory.reduce(
      (sum, entry) => sum + entry.current,
      0,
    );
    const projectedHardened = byCategory.reduce(
      (sum, entry) => sum + entry.projected,
      0,
    );
    const currentPct =
      totalAvailable > 0
        ? Math.round((currentHardened / totalAvailable) * 100)
        : 0;
    const projectedPct =
      totalAvailable > 0
        ? Math.round((projectedHardened / totalAvailable) * 100)
        : 0;
    return {
      totalAvailable,
      currentHardened,
      projectedHardened,
      currentPct,
      projectedPct,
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
    setCategory((current) =>
      current && !data.categories.some((item) => item.id === current)
        ? null
        : current,
    );
  }, [data, tweaksById]);

  const presetActive = (preset: DebloatPreset) => {
    const next =
      presetSelections.get(preset.id) ?? presetSelection(preset, tweaks);
    return pending > 0 && sameSelection(selection, next);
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

  const openReview = async () => {
    if (pending === 0) return;
    setPlanBusy(true);
    setApplyError(null);
    try {
      const next = await api.debloatPlan(selectionRequests(selection));
      setPlan(next);
      setPreview(null);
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

  const applyPlan = async (dryRun: boolean) => {
    if (!plan) return;
    setBusy(true);
    setApplyError(null);
    if (!dryRun) setProgress(null);
    try {
      const record = await api.debloatApply(plan.token, consent, dryRun);
      if (dryRun) {
        setPreview(record);
        return;
      }
      setReviewOpen(false);
      setPlan(null);
      setPreview(null);
      setConsent(false);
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
      toast({
        title:
          record.status === "failed"
            ? t("debloat.applyFailed")
            : record.status === "partial"
              ? t("debloat.applyPartial")
              : t("debloat.applyComplete"),
        message: t("debloat.applySummary", {
          changed: counts.changed,
          failed: counts.failed,
        }),
        tone,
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
    setPreview(null);
    setApplyError(null);
    setConsent(false);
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

  const headerActions = data ? (
    <>
      {data.baseline.length > 0 ? (
        <Button
          type="button"
          variant="ghost"
          size="sm"
          disabled={busy}
          icon={<RotateCcw size={13} />}
          onClick={restoreAll}
        >
          {t("debloat.restoreAllCount", { count: data.baseline.length })}
        </Button>
      ) : null}
      <Tooltip hint={t("debloat.refresh")}>
        <IconButton
          type="button"
          label={t("debloat.refresh")}
          disabled={busy || overviewQuery.isFetching}
          onClick={() => void overviewQuery.refetch()}
        >
          <RefreshCw
            size={15}
            className={cn(overviewQuery.isFetching && "is-spinning")}
          />
        </IconButton>
      </Tooltip>
    </>
  ) : null;

  return (
    <Page
      className="debloat-page"
      header={
        <PageHeader
          title={t("debloat.title")}
          subtitle={t("debloat.subtitle")}
          actions={headerActions}
        />
      }
    >
      {!desktop ? (
        <EmptyState
          icon={Laptop}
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
          icon={AlertTriangle}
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
          <section
            className={cn("debloat-os", !data.os.supported && "is-unsupported")}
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
              <div className="debloat-capabilities">
                {data.os.capabilities.map((capability) => {
                  const Icon =
                    capability.id === "admin"
                      ? LockKeyhole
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
                        <Icon size={13} aria-hidden="true" />
                        {capabilityKey ? t(capabilityKey) : capability.label}
                      </span>
                    </Tooltip>
                  );
                })}
              </div>
            </div>
            {data.os.supported ? null : (
              <div className="debloat-os-side">
                <Tag tone="danger">{t("debloat.unsupported")}</Tag>
              </div>
            )}
          </section>

          {data.os.note ? (
            <Notice
              tone={data.os.supported ? "neutral" : "warning"}
              icon={AlertTriangle}
            >
              {data.os.note}
            </Notice>
          ) : null}

          {data.os.supported ? (
            <>
              <section
                className={cn(
                  "debloat-posture",
                  hoveredPreset && "is-hovering",
                )}
                aria-label={t("debloat.postureTitle")}
              >
                <div className="debloat-posture-head">
                  <div>
                    <strong>{t("debloat.postureTitle")}</strong>
                    <span className="debloat-posture-sub">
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
                    </span>
                    <span className="debloat-posture-sep" aria-hidden="true">
                      ·
                    </span>
                    <span className="debloat-posture-sub">
                      {data.counts.disabled === 0
                        ? t("debloat.disabledNone")
                        : t("debloat.disabledHint", {
                            managed: data.counts.disabled_managed,
                            preexisting: data.counts.disabled_preexisting,
                          })}
                    </span>
                  </div>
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
                </div>
                {posture.byCategory.length > 0 ? (
                  <div
                    className="debloat-posture-grid"
                    role="group"
                    aria-label={t("debloat.categoriesLabel")}
                  >
                    {posture.byCategory.map((item) => {
                      const catKey = categoryLabelKey(item.id);
                      const label = t(catKey, { defaultValue: item.label });
                      const changed = item.projected !== item.current;
                      const active = category === item.id;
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
                          onClick={() =>
                            setCategory((current) =>
                              current === item.id ? null : item.id,
                            )
                          }
                        >
                          <span className="debloat-posture-item-head">
                            <span className="debloat-posture-label">
                              {label}
                            </span>
                            <strong className="debloat-posture-count">
                              {item.projected}/{item.total}
                            </strong>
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
                  </div>
                ) : null}
              </section>

              <section
                className="debloat-presets"
                aria-labelledby="debloat-presets-title"
              >
                <div className="debloat-section-head">
                  <div>
                    <h2 id="debloat-presets-title">
                      {t("debloat.presetsTitle")}
                    </h2>
                    <p>{t("debloat.presetsBody")}</p>
                  </div>
                </div>
                <div className="debloat-preset-grid">
                  {data.presets.map((preset) => {
                    const active = presetActive(preset);
                    const capitalization =
                      preset.id.charAt(0).toUpperCase() + preset.id.slice(1);
                    return (
                      <button
                        key={preset.id}
                        type="button"
                        className={cn("debloat-preset", active && "is-active")}
                        aria-pressed={active}
                        onPointerEnter={() => enterPreset(preset)}
                        onPointerLeave={() => leavePreset(preset.id)}
                        onFocus={() => enterPreset(preset)}
                        onBlur={() => leavePreset(preset.id)}
                        onClick={() =>
                          setSelection(
                            presetSelections.get(preset.id) ??
                              presetSelection(preset, tweaks),
                          )
                        }
                      >
                        <span className="debloat-preset-head">
                          <strong>
                            {t(`debloat.preset${capitalization}`)}
                          </strong>
                          <Tag tone={active ? "live" : "quiet"}>
                            {preset.available_count === 1
                              ? t("debloat.presetCountOne", {
                                  count: preset.available_count,
                                })
                              : t("debloat.presetCount", {
                                  count: preset.available_count,
                                })}
                          </Tag>
                        </span>
                        <span className="debloat-preset-body">
                          {t(`debloat.preset${capitalization}Body`)}
                        </span>
                        {active ? (
                          <span className="debloat-preset-active">
                            <Check size={13} aria-hidden="true" />
                            {t("debloat.presetSelected")}
                          </span>
                        ) : null}
                      </button>
                    );
                  })}
                </div>
              </section>

              <div className="debloat-toolbar">
                <SearchField
                  containerClassName="debloat-search"
                  value={search}
                  onChange={setSearch}
                  placeholder={t("debloat.searchPlaceholder")}
                  label={t("debloat.searchPlaceholder")}
                  clearLabel={t("common.clear")}
                />
                <div className="debloat-toolbar-actions">
                  <TextButton
                    type="button"
                    disabled={data.counts.recommended === 0}
                    onClick={() => setSelection(recommendedSelection(tweaks))}
                  >
                    {t("debloat.selectRecommended")}
                  </TextButton>
                  <TextButton
                    type="button"
                    disabled={pending === 0}
                    onClick={() => setSelection({})}
                  >
                    {t("debloat.clearSelection")}
                  </TextButton>
                </div>
              </div>

              {visible.length === 0 ? (
                <EmptyState
                  icon={Search}
                  title={t("debloat.noMatchesTitle")}
                  body={t("debloat.noMatchesBody")}
                />
              ) : (
                <ul className="debloat-list">
                  {visible.map((tweak) => {
                    const desired =
                      selection[tweak.id] ?? tweak.enabled ?? false;
                    const itemCategory = categoryById.get(tweak.category);
                    return (
                      <DebloatTweakRow
                        key={tweak.id}
                        tweak={tweak}
                        categoryLabel={t(categoryLabelKey(tweak.category), {
                          defaultValue: itemCategory?.label ?? tweak.category,
                        })}
                        desired={desired}
                        pending={tweak.id in selection}
                        expanded={expanded.has(tweak.id)}
                        onToggle={() => toggle(tweak)}
                        onExpand={() => toggleExpanded(tweak.id)}
                      />
                    );
                  })}
                </ul>
              )}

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
                            done: Math.min(progress.index + 1, progress.total),
                            total: progress.total,
                          })
                        : t("debloat.preparing")}
                    </span>
                  </div>
                  <div className="debloat-progress-track" aria-hidden="true">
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
                  sticky
                  label={
                    pending === 1
                      ? t("debloat.pendingOne", { count: pending })
                      : t("debloat.pendingSummary", { count: pending })
                  }
                >
                  <Button
                    type="button"
                    variant="primary"
                    loading={planBusy}
                    disabled={busy}
                    icon={<ShieldCheck size={14} />}
                    onClick={() => void openReview()}
                  >
                    {t("debloat.review")}
                  </Button>
                </SelectionBar>
              ) : null}

              <DebloatHistory
                history={data.history}
                baseline={data.baseline}
                busy={busy}
                locale={locale}
                onRestoreRecord={(record, tweakIds) =>
                  void restoreRecord(record, tweakIds)
                }
                onRestoreItem={(record, tweakId) =>
                  void restoreItem(record, tweakId)
                }
              />
            </>
          ) : (
            <section className="debloat-unsupported">
              <AlertTriangle size={22} aria-hidden="true" />
              <h2>{t("debloat.unsupportedTitle")}</h2>
              <p>{t("debloat.unsupportedBody")}</p>
            </section>
          )}

          <PageFooter
            icon={ShieldCheck}
            note={t("debloat.footer")}
            trust={{ icon: ShieldCheck, label: t("debloat.footerTrust") }}
          />
        </>
      ) : null}

      <DebloatReviewDialog
        open={reviewOpen}
        plan={plan}
        preview={preview}
        consent={consent}
        busy={busy}
        error={applyError}
        onConsentChange={setConsent}
        onClose={closeReview}
        onApply={(dryRun) => void applyPlan(dryRun)}
      />
    </Page>
  );
}
