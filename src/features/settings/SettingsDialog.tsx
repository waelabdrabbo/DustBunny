import {
  useCallback,
  useEffect,
  useId,
  useRef,
  useState,
  type MouseEvent,
  type ReactNode,
} from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  ArrowSquareOutIcon,
  BellRingingIcon,
  CheckIcon,
  CopyIcon,
  DatabaseIcon,
  FolderOpenIcon,
  FolderPlusIcon,
  GearIcon,
  HardDriveIcon,
  InfoIcon,
  ScanIcon,
  ShieldIcon,
  WarningIcon,
  XIcon,
} from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { api, isTauri } from "@/lib/api";
import { scanShare, useSteadyShare } from "@/lib/progress";
import { copyPath } from "@/lib/clipboard";
import { errorMessage } from "@/lib/errors";
import { confirmDestructive } from "@/lib/confirm";
import { locales } from "@/i18n";
import {
  cn,
  formatBytes,
  formatCount,
  formatPercent,
  formatRelative,
} from "@/lib/format";
import { formatShortcutChord } from "@/lib/platform";
import {
  indexFreshnessTimestamp,
  isIndexStatusStale,
} from "@/lib/indexFreshness";
import { useAppStore, type SettingsSection } from "@/lib/store";
import { updateShare, useUpdateStore } from "@/lib/updates";
import { useFeedback, useFeedbackState } from "@/lib/feedback";
import { useRevealLabel } from "@/lib/useNativeLabels";
import { useHeldValue } from "@/lib/useHeldValue";
import { useTransientFlag } from "@/lib/useTransientFlag";
import TextField from "@/components/TextField";
import ProgressBar from "@/components/ProgressBar";
import Select from "@/components/Select";
import ScanSettingsFields from "@/features/scan/ScanSettingsFields";
import { AccessSettings } from "@/features/access/AccessNotice";
import { useAccessStatus } from "@/features/access/useAccessStatus";
import { LiveMark } from "@/components/LiveMark";
import type { ChartKind, IndexStatus, Settings, Theme } from "@/lib/types";

import BrandIllustration from "@/components/BrandIllustration";
import Button from "@/components/Button";
import IconButton from "@/components/IconButton";
import Tabs, { type TabItem } from "@/components/Tabs";
import Spinner from "@/components/Spinner";
import DialogCloseButton from "@/components/DialogCloseButton";
import EmptyState from "@/components/EmptyState";
import Notice from "@/components/Notice";
import Switch from "@/components/Switch";
import DialogShell from "@/components/DialogShell";
import SegmentedControl from "@/components/SegmentedControl";
import SectionFeedback from "@/components/SectionFeedback";
import SrStatus from "@/components/SrStatus";
import { SettingsGroup, SettingsRow } from "@/components/Settings";

const AUTHOR_NAME = "Wael Abdrabbo";
const AUTHOR_GITHUB_DISPLAY = "github.com/waelabdrabbo";
const AUTHOR_GITHUB_URL = "https://github.com/waelabdrabbo";

const THRESHOLD_PCT = { min: 2, max: 40, fallback: 10 } as const;
const THRESHOLD_GB = { min: 1, max: 500, fallback: 15 } as const;
const GROWTH_GB = { min: 1, max: 1000, fallback: 5 } as const;
const MAX_SNAPSHOTS = { min: 1, max: 500, fallback: 25 } as const;
const MAX_SNAPSHOT_AGE_DAYS = { min: 1, max: 3650, fallback: 90 } as const;

type NumericSettingKey =
  | "low_disk_threshold_pct"
  | "low_disk_threshold_gb"
  | "growth_alert_gb"
  | "max_snapshots"
  | "max_snapshot_age_days";

const NUMERIC_RANGES: Record<
  NumericSettingKey,
  { min: number; max: number; fallback: number }
> = {
  low_disk_threshold_pct: THRESHOLD_PCT,
  low_disk_threshold_gb: THRESHOLD_GB,
  growth_alert_gb: GROWTH_GB,
  max_snapshots: MAX_SNAPSHOTS,
  max_snapshot_age_days: MAX_SNAPSHOT_AGE_DAYS,
};

function clampThreshold(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, Math.round(value)));
}

type ToggleRowProps = {
  title: string;
  hint?: ReactNode;
  note?: ReactNode;
  checked: boolean;
  disabled?: boolean;
  subdued?: boolean;
  error?: ReactNode;
  onCheckedChange: (checked: boolean) => void;
  children?: ReactNode;
};

function ToggleRow({
  title,
  hint,
  note,
  checked,
  disabled,
  subdued,
  error,
  onCheckedChange,
  children,
}: ToggleRowProps) {
  const id = useId();
  const hintId = hint ? `${id}-hint` : undefined;
  return (
    <div className={cn("settings-row is-stacked", subdued && "is-subdued")}>
      <div className="settings-toggle">
        <div className="settings-row-copy">
          <label className="settings-row-title" htmlFor={id}>
            {title}
          </label>
          {hint ? (
            <p className="field-hint" id={hintId}>
              {hint}
            </p>
          ) : null}
          {error ? <p className="form-error">{error}</p> : null}
          {note}
        </div>
        <Switch
          id={id}
          checked={checked}
          disabled={disabled}
          aria-describedby={hintId}
          onCheckedChange={onCheckedChange}
        />
      </div>
      {children}
    </div>
  );
}

export default function SettingsDialog() {
  const section = useAppStore((state) => state.settingsSection);
  const openSettings = useAppStore((state) => state.openSettings);
  const closeSettings = useAppStore((state) => state.closeSettings);
  const shownSection = useHeldValue(section !== null, section);
  const feedback = useFeedbackState();

  return (
    <Dialog.Root
      open={section !== null}
      onOpenChange={(open) => {
        if (!open) closeSettings();
      }}
    >
      <DialogShell
        className="settings-dialog"
        aria-describedby={undefined}
        feedback={feedback}
      >
        {shownSection ? (
          <SettingsBody section={shownSection} onSectionChange={openSettings} />
        ) : null}
      </DialogShell>
    </Dialog.Root>
  );
}

interface SettingsBodyProps {
  section: SettingsSection;
  onSectionChange: (section: SettingsSection) => void;
}

function SettingsBody({ section, onSectionChange }: SettingsBodyProps) {
  const { t, i18n } = useTranslation();
  const queryClient = useQueryClient();
  const feedback = useFeedback();
  const [dataDirCopied, markDataDirCopied] = useTransientFlag();
  const hydrate = useAppStore((state) => state.hydrateFromSettings);
  const setTheme = useAppStore((state) => state.setTheme);
  const setLocale = useAppStore((state) => state.setLocale);
  const setChart = useAppStore((state) => state.setChart);
  const platform = useAppStore((state) => state.platform);
  const revealLabel = useRevealLabel();
  const accessStatus = useAccessStatus();
  const activeTab = section;

  const scrollRef = useRef<HTMLDivElement>(null);

  const selectTab = (value: string) => {
    onSectionChange(value as SettingsSection);
    if (scrollRef.current) scrollRef.current.scrollTop = 0;
  };

  const query = useQuery({ queryKey: ["settings"], queryFn: api.settingsGet });
  const info = useQuery({ queryKey: ["appInfo"], queryFn: api.appInfo });
  const indexStatus = useQuery({
    queryKey: ["indexStatus"],
    queryFn: api.indexStatus,
  });
  const indexShare = useSteadyShare(
    scanShare(indexStatus.data?.progress),
    indexStatus.data?.state === "building" ? "building" : null,
  );
  const shortcutStatus = useQuery({
    queryKey: ["shortcutStatus"],
    queryFn: api.shortcutStatus,
    enabled: isTauri(),
  });
  const shellIntegration = useQuery({
    queryKey: ["shellIntegrationStatus"],
    queryFn: api.shellIntegrationStatus,
    enabled: isTauri(),
  });
  const [recordingShortcut, setRecordingShortcut] = useState(false);
  const [shortcutError, setShortcutError] = useState<string | null>(null);
  const shortcutRecorderRef = useRef<HTMLButtonElement>(null);

  const setGlobalShortcut = useMutation({
    mutationFn: (chord: string | null) => api.shortcutSet(chord),
    onSuccess: (status) => {
      queryClient.setQueryData(["shortcutStatus"], status);
      setShortcutError(status.error);
      setRecordingShortcut(false);
      void queryClient.invalidateQueries({ queryKey: ["settings"] });
    },
    onError: (error) => {
      setShortcutError(errorMessage(error));
      setRecordingShortcut(false);
    },
  });

  const setShellIntegration = useMutation({
    mutationFn: (enabled: boolean) => api.shellIntegrationSet(enabled),
    onSuccess: (status) => {
      queryClient.setQueryData(["shellIntegrationStatus"], status);
      void queryClient.invalidateQueries({ queryKey: ["settings"] });
    },
    onError: (error) =>
      feedback.notifySection("settings-context-menu", {
        title: t("errors.generic"),
        message: errorMessage(error),
        tone: "error",
      }),
  });

  const applyShortcut = setGlobalShortcut.mutate;

  useEffect(() => {
    if (!recordingShortcut) return;
    const stopRecording = () => setRecordingShortcut(false);
    const onKeyDown = (event: KeyboardEvent) => {
      event.preventDefault();
      event.stopPropagation();
      if (event.key === "Escape") {
        stopRecording();
        return;
      }
      if (
        event.key === "Meta" ||
        event.key === "Control" ||
        event.key === "Alt" ||
        event.key === "Shift"
      ) {
        return;
      }
      const parts: string[] = [];
      if (event.metaKey) parts.push("CommandOrControl");
      if (event.ctrlKey) parts.push("Control");
      if (event.altKey) parts.push("Alt");
      if (event.shiftKey) parts.push("Shift");
      if (parts.length === 0) {
        setShortcutError(t("settings.shortcutNeedsModifier"));
        return;
      }
      const primary =
        event.code === "Space" || event.key === " "
          ? "Space"
          : event.key.length === 1
            ? event.key.toUpperCase()
            : event.key;
      applyShortcut([...parts, primary].join("+"));
    };
    const onPointerDown = (event: PointerEvent) => {
      if (
        event.target instanceof Node &&
        shortcutRecorderRef.current?.contains(event.target)
      ) {
        return;
      }
      stopRecording();
    };
    window.addEventListener("keydown", onKeyDown, true);
    window.addEventListener("pointerdown", onPointerDown, true);
    window.addEventListener("blur", stopRecording);
    return () => {
      window.removeEventListener("keydown", onKeyDown, true);
      window.removeEventListener("pointerdown", onPointerDown, true);
      window.removeEventListener("blur", stopRecording);
    };
  }, [applyShortcut, recordingShortcut, t]);

  const [draft, setDraft] = useState<Settings | null>(() => query.data ?? null);
  const [indexRoots, setIndexRoots] = useState<string[]>([]);
  const [, setRelativeTick] = useState(0);
  const updateState = useUpdateStore((state) => state.status);
  const updateVersion = useUpdateStore((state) => state.version);
  const updateNotes = useUpdateStore((state) => state.notes);
  const updateProgress = useUpdateStore((state) => state.progress);
  const updateError = useUpdateStore((state) => state.error);
  const checkUpdate = useUpdateStore((state) => state.check);
  const installUpdate = useUpdateStore((state) => state.install);
  const updateFraction = updateShare(updateProgress);
  const updateKnown =
    (updateState === "available" || updateState === "error") &&
    updateVersion !== null;
  const restartForUpdate = () =>
    void api.updateRestart().catch((error) =>
      feedback.notifySection("settings-update-restart", {
        title: t("errors.generic"),
        message: errorMessage(error),
        tone: "error",
      }),
    );
  const [thresholdPctText, setThresholdPctText] = useState<string | null>(null);
  const [thresholdGbText, setThresholdGbText] = useState<string | null>(null);
  const [growthGbText, setGrowthGbText] = useState<string | null>(null);
  const [maxSnapshotsText, setMaxSnapshotsText] = useState<string | null>(null);
  const [maxSnapshotAgeText, setMaxSnapshotAgeText] = useState<string | null>(
    null,
  );
  const numericDraftsRef = useRef<Record<NumericSettingKey, string | null>>({
    low_disk_threshold_pct: null,
    low_disk_threshold_gb: null,
    growth_alert_gb: null,
    max_snapshots: null,
    max_snapshot_age_days: null,
  });
  useEffect(() => {
    numericDraftsRef.current = {
      low_disk_threshold_pct: thresholdPctText,
      low_disk_threshold_gb: thresholdGbText,
      growth_alert_gb: growthGbText,
      max_snapshots: maxSnapshotsText,
      max_snapshot_age_days: maxSnapshotAgeText,
    };
  }, [
    thresholdPctText,
    thresholdGbText,
    growthGbText,
    maxSnapshotsText,
    maxSnapshotAgeText,
  ]);

  const trayStatus = useQuery({
    queryKey: ["trayStatus"],
    queryFn: api.trayStatus,
    enabled: isTauri(),
  });
  const autostartStatus = useQuery({
    queryKey: ["autostartStatus"],
    queryFn: api.autostartStatus,
    enabled: isTauri(),
  });
  const notificationsStatus = useQuery({
    queryKey: ["notificationsStatus"],
    queryFn: api.notificationsStatus,
    enabled:
      isTauri() &&
      Boolean(draft?.low_disk_alert_enabled || draft?.growth_alert_enabled),
  });

  useEffect(() => {
    setThresholdPctText(null);
    setThresholdGbText(null);
    setGrowthGbText(null);
    setMaxSnapshotsText(null);
    setMaxSnapshotAgeText(null);
  }, [
    draft?.low_disk_alert_enabled,
    draft?.low_disk_threshold_pct,
    draft?.low_disk_threshold_gb,
    draft?.growth_alert_enabled,
    draft?.growth_alert_gb,
    draft?.max_snapshots,
    draft?.max_snapshot_age_days,
  ]);

  useEffect(() => {
    if (indexStatus.data?.roots?.length) {
      setIndexRoots(indexStatus.data.roots.map((root) => root.display_path));
    }
  }, [indexStatus.data?.roots]);

  const indexTimestamp = indexFreshnessTimestamp(indexStatus.data);
  useEffect(() => {
    if (!indexTimestamp) return;
    const timer = window.setInterval(
      () => setRelativeTick((tick) => tick + 1),
      30_000,
    );
    return () => window.clearInterval(timer);
  }, [indexTimestamp]);

  const buildIndex = useMutation({
    mutationFn: () => api.indexBuild(indexRoots),
    onMutate: () => ({ startedAt: Date.now() }),
    onSuccess: (status, _variables, context) => {
      queryClient.setQueryData<IndexStatus>(["indexStatus"], (previous) => {
        if (
          status.state === "building" &&
          previous?.state === "ready" &&
          previous.built_at &&
          context &&
          Date.parse(previous.built_at) >= context.startedAt
        ) {
          return previous;
        }
        return status;
      });
    },
    onError: (error) =>
      feedback.notifySection("settings-index-build", {
        title: t("errors.generic"),
        message: errorMessage(error),
        tone: "error",
      }),
  });

  const clearHistory = useMutation({
    mutationFn: () => api.historyClear(),
    onSuccess: () => {
      for (const key of [
        "scan",
        "layout",
        "children",
        "coverage",
        "cleanupScan",
      ]) {
        queryClient.removeQueries({ queryKey: [key] });
      }
      void queryClient.invalidateQueries({ queryKey: ["history"] });
      void queryClient.invalidateQueries({ queryKey: ["growth"] });
      void queryClient.invalidateQueries({ queryKey: ["appInfo"] });
    },
    onError: (error) =>
      feedback.notifySection("settings-clear-history", {
        title: t("errors.generic"),
        message: errorMessage(error),
        tone: "error",
      }),
  });

  const requestClearHistory = async (event: MouseEvent<HTMLButtonElement>) => {
    const confirmed = await confirmDestructive({
      title: t("settings.clearHistoryTitle"),
      message: t("settings.clearHistoryBody"),
      okLabel: t("settings.clearHistory"),
      cancelLabel: t("common.cancel"),
      returnFocus: event.currentTarget,
    });
    if (confirmed) clearHistory.mutate();
  };

  const needsNotes =
    activeTab === "about" &&
    updateState === "available" &&
    updateVersion !== null &&
    updateNotes === null;
  useEffect(() => {
    if (needsNotes && isTauri()) void checkUpdate({ quiet: true });
  }, [needsNotes, checkUpdate]);

  const clearIndex = useMutation({
    mutationFn: () => api.indexClear(),
    onSuccess: (status) => {
      queryClient.setQueryData(["indexStatus"], status);
      setIndexRoots([]);
    },
    onError: (error) =>
      feedback.notifySection("settings-index-clear", {
        title: t("errors.generic"),
        message: errorMessage(error),
        tone: "error",
      }),
  });

  const requestClearIndex = async (event: MouseEvent<HTMLButtonElement>) => {
    const confirmed = await confirmDestructive({
      title: t("settings.clearIndexTitle"),
      message: t("settings.clearIndexBody"),
      okLabel: t("settings.clear"),
      cancelLabel: t("common.cancel"),
      returnFocus: event.currentTarget,
    });
    if (confirmed) clearIndex.mutate();
  };

  const draftRef = useRef<Settings | null>(draft);
  const pendingRef = useRef<Settings | null>(null);
  const saveTimerRef = useRef<number | null>(null);
  const savedTimerRef = useRef<number | null>(null);
  const [saveState, setSaveState] = useState<
    "idle" | "saving" | "saved" | "error"
  >("idle");

  const saveSeq = useRef(0);
  const save = useMutation({
    mutationFn: (settings: Settings) => api.settingsSet(settings),
    onMutate: () => ({ seq: ++saveSeq.current }),
    onSuccess: (settings, _variables, context) => {
      if (context?.seq !== saveSeq.current) return;
      hydrate(settings);
      queryClient.setQueryData(["settings"], settings);
      void queryClient.invalidateQueries({ queryKey: ["trayStatus"] });
      void queryClient.invalidateQueries({ queryKey: ["autostartStatus"] });
      setSaveState("saved");
      if (savedTimerRef.current) window.clearTimeout(savedTimerRef.current);
      savedTimerRef.current = window.setTimeout(
        () => setSaveState("idle"),
        2400,
      );
    },
    onError: (error, _variables, context) => {
      if (context?.seq !== saveSeq.current) return;
      setSaveState("error");
      feedback.notifySection("settings-save", {
        title: t("settings.saveError"),
        message: errorMessage(error),
        tone: "error",
      });
    },
  });

  const setAutostart = useMutation({
    mutationFn: (enabled: boolean) => api.autostartSet(enabled),
    onSuccess: (enabled) => {
      queryClient.setQueryData(["autostartStatus"], enabled);
    },
    onError: (error) =>
      feedback.notifySection("settings-autostart", {
        title: t("errors.generic"),
        message: errorMessage(error),
        tone: "error",
      }),
  });

  const requestNotificationPermission = useMutation({
    mutationFn: api.notificationRequestPermission,
    onSuccess: (status) => {
      queryClient.setQueryData(["notificationsStatus"], status);
    },
    onError: (error) =>
      feedback.notifySection("settings-notifications", {
        title: t("errors.generic"),
        message: errorMessage(error),
        tone: "error",
      }),
  });

  const sendTestNotification = useMutation({
    mutationFn: api.notificationTest,
    onSuccess: () =>
      feedback.notifySection("settings-test-notification", {
        message: t("settings.testNotificationSent"),
        tone: "success",
      }),
    onError: (error) =>
      feedback.notifySection("settings-test-notification", {
        title: t("settings.testNotificationFailed"),
        message: errorMessage(error),
        tone: "error",
      }),
  });

  const saveMutate = save.mutate;

  const flushPending = useCallback(() => {
    if (saveTimerRef.current) {
      window.clearTimeout(saveTimerRef.current);
      saveTimerRef.current = null;
    }
    let next = pendingRef.current;
    const base = next ?? draftRef.current;
    if (base) {
      let patched = base;
      let dirty = false;
      for (const key of Object.keys(NUMERIC_RANGES) as NumericSettingKey[]) {
        const text = numericDraftsRef.current[key];
        if (text === null) continue;
        const trimmed = text.trim();
        const parsed = Number(trimmed);
        if (!trimmed || !Number.isFinite(parsed)) continue;
        const range = NUMERIC_RANGES[key];
        const clamped = clampThreshold(parsed, range.min, range.max);
        if (clamped !== (patched[key] ?? range.fallback)) {
          patched = { ...patched, [key]: clamped };
          dirty = true;
        }
      }
      if (dirty) {
        next = patched;
        draftRef.current = patched;
      }
    }
    if (!next) return;
    pendingRef.current = null;
    setSaveState("saving");
    saveMutate(next);
  }, [saveMutate]);

  useEffect(() => {
    if (query.data && draft == null) {
      draftRef.current = query.data;
      setDraft(query.data);
    }
  }, [query.data, draft]);

  useEffect(
    () => () => {
      if (saveTimerRef.current) window.clearTimeout(saveTimerRef.current);
      if (savedTimerRef.current) window.clearTimeout(savedTimerRef.current);
      flushPending();
    },
    [flushPending],
  );

  if (query.isLoading || (!draft && !query.isError)) {
    return (
      <>
        <Dialog.Title className="sr-only">{t("settings.title")}</Dialog.Title>
        <span className="sr-only" role="status">
          {t("common.loading")}
        </span>
      </>
    );
  }

  if (!draft) {
    return (
      <div className="settings-error">
        <Dialog.Title className="sr-only">{t("settings.title")}</Dialog.Title>
        <div className="settings-error-close">
          <DialogCloseButton />
        </div>
        <EmptyState
          size="large"
          level={2}
          illustration={<BrandIllustration kind="error" />}
          title={t("errors.settings")}
          body={query.error ? errorMessage(query.error) : undefined}
          action={{
            label: t("common.retry"),
            primary: true,
            onClick: () => void query.refetch(),
          }}
        />
      </div>
    );
  }

  const commit = (next: Settings, immediate = false) => {
    draftRef.current = next;
    setDraft(next);
    queryClient.setQueryData(["settings"], next);
    pendingRef.current = next;
    if (saveTimerRef.current) window.clearTimeout(saveTimerRef.current);
    if (immediate) {
      saveTimerRef.current = null;
      flushPending();
      return;
    }
    saveTimerRef.current = window.setTimeout(flushPending, 400);
  };

  const update = <K extends keyof Settings>(key: K, value: Settings[K]) => {
    const current = draftRef.current;
    if (!current) return;
    commit({ ...current, [key]: value });
  };

  const chooseTheme = (value: Theme) => {
    const current = draftRef.current;
    if (!current) return;
    commit({ ...current, theme: value }, true);
    setTheme(value);
  };

  const chooseLocale = (value: string) => {
    const current = draftRef.current;
    if (!current) return;
    commit({ ...current, locale: value }, true);
    setLocale(value);
  };

  const chooseChart = (value: ChartKind) => {
    const current = draftRef.current;
    if (!current) return;
    commit({ ...current, chart: value }, true);
    setChart(value);
  };

  const toggleLaunchAtLogin = (enabled: boolean) => {
    update("launch_at_login", enabled);
    setAutostart.mutate(enabled);
  };

  const commitThreshold = (
    key: NumericSettingKey,
    text: string,
    range: { min: number; max: number; fallback: number },
  ) => {
    const current = draftRef.current;
    if (!current) return;
    const trimmed = text.trim();
    const parsed = Number(trimmed);
    if (!trimmed || !Number.isFinite(parsed)) return;
    const next = clampThreshold(parsed, range.min, range.max);
    if (next !== (current[key] ?? range.fallback)) update(key, next);
  };

  const trayEnabled = Boolean(draft.tray_enabled);
  const alertsEnabled = Boolean(draft.low_disk_alert_enabled);
  const growthEnabled = Boolean(draft.growth_alert_enabled);
  const nativeControlsDisabled = save.isPending || !isTauri();
  const permissionNeeded =
    alertsEnabled &&
    (notificationsStatus.data === "prompt" ||
      notificationsStatus.data === "denied");
  const growthPermissionNeeded =
    growthEnabled &&
    (notificationsStatus.data === "prompt" ||
      notificationsStatus.data === "denied");
  const trayUnavailable =
    trayEnabled && trayStatus.data === false && !save.isPending;
  const autostartUnavailable =
    Boolean(draft.launch_at_login) &&
    trayEnabled &&
    autostartStatus.data === false &&
    !save.isPending &&
    !setAutostart.isPending;

  const reminderOptions = [
    { value: "0", label: t("settings.reminderOff") },
    { value: "7", label: t("settings.reminderWeekly") },
    { value: "14", label: t("settings.reminderBiweekly") },
    { value: "30", label: t("settings.reminderMonthly") },
  ];

  const accessDenied =
    platform === "macos" && accessStatus.data?.full_disk_access === false;

  const tabs: TabItem[] = [
    {
      value: "general",
      label: t("settings.tabGeneral"),
      icon: <GearIcon size={15} aria-hidden="true" />,
    },
    {
      value: "scanning",
      label: t("settings.scanning"),
      icon: <ScanIcon size={15} aria-hidden="true" />,
      dot: accessDenied ? "warning" : undefined,
    },
    {
      value: "cleanup",
      label: t("settings.tabCleanup"),
      icon: <ShieldIcon size={15} aria-hidden="true" />,
    },
    {
      value: "index",
      label: t("settings.indexTitle"),
      icon: <DatabaseIcon size={15} aria-hidden="true" />,
    },
    {
      value: "about",
      label: t("settings.about"),
      icon: <InfoIcon size={15} aria-hidden="true" />,
      dot:
        updateState === "available" || updateState === "installed"
          ? "accent"
          : undefined,
    },
  ];

  const dataDir = info.data?.data_dir;

  const copyDataDir = async () => {
    if (!dataDir) return;
    if (await copyPath(dataDir)) markDataDirCopied();
  };

  const revealDataDir = () => {
    if (!dataDir) return;
    void api.revealPath(dataDir).catch((error) =>
      feedback.notifySection("settings-data-dir", {
        title: t("errors.generic"),
        message: errorMessage(error),
        tone: "error",
      }),
    );
  };

  const openExternalUrl = (url: string) => {
    if (!isTauri()) {
      window.open(url, "_blank", "noopener,noreferrer");
      return;
    }
    void api.openUrl(url).catch((error) =>
      feedback.notifySection("settings-open-url", {
        title: t("errors.generic"),
        message: errorMessage(error),
        tone: "error",
      }),
    );
  };

  const shortcutChord = formatShortcutChord(
    shortcutStatus.data?.chord ?? draft?.global_search_shortcut,
    platform,
  );

  const activeItem = tabs.find((item) => item.value === activeTab);

  return (
    <div className="settings-layout settings-page">
      <div className="settings-sidebar">
        <Dialog.Title className="settings-dialog-title">
          {t("settings.title")}
        </Dialog.Title>
        <Tabs
          className="settings-nav"
          orientation="vertical"
          items={tabs}
          value={activeTab}
          onChange={selectTab}
          label={t("settings.title")}
          idPrefix="settings-tab"
          controlsId={(value) => `settings-panel-${value}`}
        />
      </div>
      <div className="settings-main">
        <div className="settings-main-head">
          <h3 className="settings-main-title">{activeItem?.label}</h3>
          <span
            className={cn("settings-save-state", saveState)}
            role="status"
            aria-live="polite"
          >
            {saveState === "saving" ? (
              <>
                <Spinner size={14} />
                {t("settings.saving")}
              </>
            ) : saveState === "saved" ? (
              <>
                <CheckIcon size={14} />
                {t("common.saved")}
              </>
            ) : saveState === "error" ? (
              t("settings.saveError")
            ) : (
              t("settings.autoSave")
            )}
          </span>
          <DialogCloseButton />
        </div>
        <div className="settings-scroll" ref={scrollRef}>
          <SectionFeedback anchor="settings-save" />
          <div
            className="settings-panel"
            role="tabpanel"
            id={`settings-panel-${activeTab}`}
            aria-labelledby={`settings-tab-${activeTab}`}
          >
            {activeTab === "general" ? (
              <>
                <SettingsGroup title={t("settings.appearance")} id="appearance">
                  <SettingsRow title={t("settings.theme")}>
                    <SegmentedControl
                      className="theme-options"
                      label={t("settings.theme")}
                      value={draft.theme}
                      onChange={chooseTheme}
                      options={(["system", "dark", "light"] as const).map(
                        (value) => ({
                          value,
                          label: t(`settings.${value}`),
                        }),
                      )}
                    />
                  </SettingsRow>

                  <SettingsRow
                    title={t("settings.language")}
                    hint={`${t("settings.languageHint")} ${t("settings.localeFormatHint")}`}
                  >
                    <div className="settings-row-control settings-select-control">
                      <Select
                        value={draft.locale ?? "en"}
                        onValueChange={chooseLocale}
                        aria-label={t("settings.language")}
                        options={locales.map((locale) => ({
                          value: locale.code,
                          label:
                            locale.nativeLabel === locale.label
                              ? locale.label
                              : `${locale.label} — ${locale.nativeLabel}`,
                        }))}
                      />
                    </div>
                  </SettingsRow>

                  <SettingsRow title={t("settings.defaultChart")}>
                    <SegmentedControl
                      label={t("settings.defaultChart")}
                      value={draft.chart}
                      onChange={chooseChart}
                      options={[
                        { value: "sunburst", label: t("chart.sunburst") },
                        { value: "treemap", label: t("chart.treemap") },
                        { value: "table", label: t("chart.tableView") },
                        { value: "columns", label: t("chart.columnsView") },
                      ]}
                    />
                  </SettingsRow>
                </SettingsGroup>

                <SettingsGroup
                  title={t("settings.integrationTitle")}
                  id="integration"
                >
                  <ToggleRow
                    title={t("settings.contextMenuLabel")}
                    hint={
                      shellIntegration.data
                        ? `${shellIntegration.data.platform_label} · ${shellIntegration.data.detail}`
                        : t("settings.contextMenuHint")
                    }
                    note={<SectionFeedback anchor="settings-context-menu" />}
                    checked={Boolean(
                      shellIntegration.data?.enabled ??
                      draft.os_context_menu_enabled,
                    )}
                    disabled={
                      !isTauri() ||
                      setShellIntegration.isPending ||
                      shellIntegration.data?.supported === false
                    }
                    onCheckedChange={(checked) =>
                      setShellIntegration.mutate(checked)
                    }
                  />

                  <SettingsRow
                    title={t("settings.globalShortcutLabel")}
                    hint={t("settings.globalShortcutHint")}
                    note={
                      <>
                        {shortcutStatus.data?.supported === false &&
                        shortcutStatus.data.launch_command ? (
                          <>
                            <p className="field-hint">
                              {t("settings.shortcutUseDesktop")}
                            </p>
                            <code dir="ltr" className="selectable">
                              {shortcutStatus.data.launch_command}
                            </code>
                          </>
                        ) : shortcutStatus.data?.supported === false ? (
                          <p className="field-hint">
                            {t("settings.shortcutUnsupported")}
                          </p>
                        ) : null}
                        {shortcutError ? (
                          <p className="form-error">{shortcutError}</p>
                        ) : null}
                      </>
                    }
                  >
                    <div className="settings-action-row">
                      <button
                        ref={shortcutRecorderRef}
                        type="button"
                        className={cn(
                          "shortcut-recorder",
                          recordingShortcut && "is-recording",
                        )}
                        disabled={
                          !isTauri() ||
                          setGlobalShortcut.isPending ||
                          shortcutStatus.data?.supported === false
                        }
                        onClick={() => {
                          setShortcutError(null);
                          setRecordingShortcut((current) => !current);
                          shortcutRecorderRef.current?.focus();
                        }}
                      >
                        {recordingShortcut ? (
                          t("settings.shortcutPressKeys")
                        ) : shortcutChord ? (
                          <span className="shortcut-recorder-chord">
                            {shortcutChord}
                          </span>
                        ) : (
                          t("settings.shortcutUnset")
                        )}
                      </button>
                      {shortcutStatus.data?.chord ||
                      draft.global_search_shortcut ? (
                        <Button
                          type="button"
                          variant="ghost"
                          size="sm"
                          disabled={setGlobalShortcut.isPending}
                          onClick={() => setGlobalShortcut.mutate(null)}
                        >
                          {t("common.clear")}
                        </Button>
                      ) : null}
                    </div>
                  </SettingsRow>
                </SettingsGroup>

                <SettingsGroup
                  title={t("settings.traySectionTitle")}
                  id="menu-bar"
                >
                  <ToggleRow
                    title={t("settings.trayEnabled")}
                    hint={t("settings.trayEnabledHint")}
                    error={
                      trayUnavailable ? t("settings.trayUnavailable") : null
                    }
                    checked={trayEnabled}
                    disabled={nativeControlsDisabled}
                    onCheckedChange={(checked) =>
                      update("tray_enabled", checked)
                    }
                  />

                  <ToggleRow
                    title={t("settings.launchAtLogin")}
                    hint={
                      trayEnabled
                        ? t("settings.launchAtLoginHint")
                        : t("settings.launchAtLoginNeedsTray")
                    }
                    note={<SectionFeedback anchor="settings-autostart" />}
                    error={
                      autostartUnavailable
                        ? t("settings.autostartUnavailable")
                        : null
                    }
                    subdued={!trayEnabled}
                    checked={Boolean(draft.launch_at_login)}
                    disabled={
                      !trayEnabled ||
                      nativeControlsDisabled ||
                      setAutostart.isPending
                    }
                    onCheckedChange={(checked) => toggleLaunchAtLogin(checked)}
                  />

                  <ToggleRow
                    title={t("settings.diskHealth")}
                    hint={t("settings.diskHealthHint")}
                    checked={draft.disk_health_enabled !== false}
                    disabled={nativeControlsDisabled}
                    onCheckedChange={(checked) => {
                      update("disk_health_enabled", checked);
                      void queryClient.invalidateQueries({
                        queryKey: ["disksHealth"],
                      });
                    }}
                  />

                  <ToggleRow
                    title={t("settings.lowDiskAlerts")}
                    checked={alertsEnabled}
                    disabled={nativeControlsDisabled}
                    onCheckedChange={(checked) => {
                      const enabled = checked;
                      update("low_disk_alert_enabled", enabled);
                      if (enabled) {
                        void queryClient.invalidateQueries({
                          queryKey: ["notificationsStatus"],
                        });
                      }
                    }}
                  >
                    <div className="settings-subsection">
                      <div className="field-row settings-threshold-row">
                        <TextField
                          label={t("settings.lowDiskThresholdPct")}
                          type="number"
                          numeric
                          min={THRESHOLD_PCT.min}
                          max={THRESHOLD_PCT.max}
                          step={1}
                          value={
                            thresholdPctText ??
                            String(
                              draft.low_disk_threshold_pct ??
                                THRESHOLD_PCT.fallback,
                            )
                          }
                          disabled={!alertsEnabled || nativeControlsDisabled}
                          onChange={(event) =>
                            setThresholdPctText(event.target.value)
                          }
                          onBlur={(event) => {
                            const text = event.currentTarget.value;
                            setThresholdPctText(null);
                            commitThreshold(
                              "low_disk_threshold_pct",
                              text,
                              THRESHOLD_PCT,
                            );
                          }}
                        />
                        <TextField
                          label={t("settings.lowDiskThresholdGb")}
                          type="number"
                          numeric
                          min={THRESHOLD_GB.min}
                          max={THRESHOLD_GB.max}
                          step={1}
                          value={
                            thresholdGbText ??
                            String(
                              draft.low_disk_threshold_gb ??
                                THRESHOLD_GB.fallback,
                            )
                          }
                          disabled={!alertsEnabled || nativeControlsDisabled}
                          onChange={(event) =>
                            setThresholdGbText(event.target.value)
                          }
                          onBlur={(event) => {
                            const text = event.currentTarget.value;
                            setThresholdGbText(null);
                            commitThreshold(
                              "low_disk_threshold_gb",
                              text,
                              THRESHOLD_GB,
                            );
                          }}
                        />
                      </div>
                      <p className="field-hint">
                        {t("settings.lowDiskThresholdsHint")}
                      </p>
                      {permissionNeeded ? (
                        <Notice
                          tone="warning"
                          icon={BellRingingIcon}
                          title={t("settings.notificationsPermissionTitle")}
                          actions={
                            <Button
                              type="button"
                              variant="primary"
                              size="sm"
                              loading={requestNotificationPermission.isPending}
                              disabled={nativeControlsDisabled}
                              onClick={() =>
                                requestNotificationPermission.mutate()
                              }
                            >
                              {t("settings.allowNotifications")}
                            </Button>
                          }
                        >
                          {notificationsStatus.data === "denied"
                            ? t("settings.notificationsPermissionDenied")
                            : t("settings.notificationsPermissionPrompt")}
                        </Notice>
                      ) : null}
                      <SectionFeedback anchor="settings-notifications" />
                      <div className="settings-action-row">
                        <Button
                          type="button"
                          size="sm"
                          loading={sendTestNotification.isPending}
                          disabled={!alertsEnabled || nativeControlsDisabled}
                          onClick={() => sendTestNotification.mutate()}
                        >
                          {t("settings.sendTestNotification")}
                        </Button>
                      </div>
                      <SectionFeedback anchor="settings-test-notification" />
                    </div>
                  </ToggleRow>

                  <ToggleRow
                    title={t("settings.growthAlerts")}
                    hint={t("settings.growthAlertsHint")}
                    checked={growthEnabled}
                    disabled={nativeControlsDisabled}
                    onCheckedChange={(checked) => {
                      update("growth_alert_enabled", checked);
                      if (checked) {
                        void queryClient.invalidateQueries({
                          queryKey: ["notificationsStatus"],
                        });
                      }
                    }}
                  >
                    <div className="settings-subsection">
                      <div className="field-row settings-threshold-row">
                        <TextField
                          label={t("settings.growthAlertThresholdGb")}
                          type="number"
                          numeric
                          min={GROWTH_GB.min}
                          max={GROWTH_GB.max}
                          step={1}
                          value={
                            growthGbText ??
                            String(draft.growth_alert_gb ?? GROWTH_GB.fallback)
                          }
                          disabled={!growthEnabled || nativeControlsDisabled}
                          onChange={(event) =>
                            setGrowthGbText(event.target.value)
                          }
                          onBlur={(event) => {
                            const text = event.currentTarget.value;
                            setGrowthGbText(null);
                            commitThreshold("growth_alert_gb", text, GROWTH_GB);
                          }}
                        />
                      </div>
                      <p className="field-hint">
                        {t("settings.growthAlertThresholdsHint")}
                      </p>
                      {growthPermissionNeeded ? (
                        <Notice
                          tone="warning"
                          icon={BellRingingIcon}
                          title={t("settings.notificationsPermissionTitle")}
                          actions={
                            <Button
                              type="button"
                              variant="primary"
                              size="sm"
                              loading={requestNotificationPermission.isPending}
                              disabled={nativeControlsDisabled}
                              onClick={() =>
                                requestNotificationPermission.mutate()
                              }
                            >
                              {t("settings.allowNotifications")}
                            </Button>
                          }
                        >
                          {notificationsStatus.data === "denied"
                            ? t("settings.notificationsPermissionDenied")
                            : t("settings.notificationsPermissionPrompt")}
                        </Notice>
                      ) : null}
                    </div>
                  </ToggleRow>

                  <SettingsRow
                    title={t("settings.cleanupReminder")}
                    hint={t("settings.cleanupReminderHint")}
                  >
                    <div className="settings-row-control settings-select-control">
                      <Select
                        value={String(draft.maintenance_reminder_days ?? 0)}
                        onValueChange={(value) =>
                          update("maintenance_reminder_days", Number(value))
                        }
                        aria-label={t("settings.cleanupReminder")}
                        options={reminderOptions}
                        disabled={nativeControlsDisabled}
                      />
                    </div>
                  </SettingsRow>
                </SettingsGroup>
              </>
            ) : null}

            {activeTab === "scanning" ? (
              <>
                <SettingsGroup
                  title={t("settings.scanOptions")}
                  id="scanning"
                  cardClassName="settings-scanning-card"
                >
                  <ScanSettingsFields
                    settings={draft}
                    update={update}
                    showExcludeHint
                  />
                </SettingsGroup>

                <AccessSettings />
              </>
            ) : null}

            {activeTab === "cleanup" ? (
              <>
                <SettingsGroup title={t("settings.cleanup")} id="cleanup">
                  <SettingsRow
                    title={t("settings.deleteMode")}
                    hint={t("settings.permanentWarning")}
                  >
                    <SegmentedControl
                      label={t("settings.deleteMode")}
                      value={draft.delete_mode}
                      onChange={(next) => update("delete_mode", next)}
                      options={[
                        { value: "trash", label: t("settings.trash") },
                        {
                          value: "permanent",
                          label: t("settings.permanent"),
                        },
                      ]}
                    />
                  </SettingsRow>

                  <div className="settings-row is-stacked">
                    <div className="settings-row-head">
                      <div className="settings-row-copy">
                        <span className="settings-row-title">
                          {t("settings.protectedPaths")}
                        </span>
                        <p className="field-hint">
                          {t("settings.protectedPathsHint")}
                        </p>
                      </div>
                      <IconButton
                        type="button"
                        size="sm"
                        label={t("settings.addProtectedPath")}
                        onClick={async () => {
                          const folder = await api.pickFolder(
                            t("settings.addProtectedPath"),
                          );
                          const current = draftRef.current;
                          if (
                            folder &&
                            current &&
                            !current.protect_user_paths.includes(folder)
                          ) {
                            commit(
                              {
                                ...current,
                                protect_user_paths: [
                                  ...current.protect_user_paths,
                                  folder,
                                ],
                              },
                              true,
                            );
                          }
                        }}
                      >
                        <FolderPlusIcon />
                      </IconButton>
                    </div>
                    <div className="root-picker is-bounded">
                      {draft.protect_user_paths.map((path) => (
                        <div className="root-row" key={path}>
                          <span className="root-path" dir="ltr">
                            {path}
                          </span>
                          <IconButton
                            type="button"
                            size="sm"
                            onClick={() => {
                              const current = draftRef.current;
                              if (!current) return;
                              commit(
                                {
                                  ...current,
                                  protect_user_paths:
                                    current.protect_user_paths.filter(
                                      (item) => item !== path,
                                    ),
                                },
                                true,
                              );
                            }}
                            label={t("settings.removeProtectedPath")}
                          >
                            <XIcon size={13} />
                          </IconButton>
                        </div>
                      ))}
                      {draft.protect_user_paths.length === 0 ? (
                        <div className="empty-inline">
                          {t("settings.protectedPathsEmpty")}
                        </div>
                      ) : null}
                    </div>
                  </div>
                </SettingsGroup>

                <SettingsGroup
                  title={t("settings.historyStorage")}
                  id="storage"
                >
                  <div className="settings-row is-stacked">
                    <div className="field-row">
                      <TextField
                        label={t("settings.keepScans")}
                        type="number"
                        numeric
                        min={MAX_SNAPSHOTS.min}
                        max={MAX_SNAPSHOTS.max}
                        step={1}
                        value={
                          maxSnapshotsText ??
                          String(draft.max_snapshots ?? MAX_SNAPSHOTS.fallback)
                        }
                        onChange={(event) =>
                          setMaxSnapshotsText(event.target.value)
                        }
                        onBlur={(event) => {
                          const text = event.currentTarget.value;
                          setMaxSnapshotsText(null);
                          commitThreshold("max_snapshots", text, MAX_SNAPSHOTS);
                        }}
                      />
                      <TextField
                        label={t("settings.keepDays")}
                        type="number"
                        numeric
                        min={MAX_SNAPSHOT_AGE_DAYS.min}
                        max={MAX_SNAPSHOT_AGE_DAYS.max}
                        step={1}
                        value={
                          maxSnapshotAgeText ??
                          String(
                            draft.max_snapshot_age_days ??
                              MAX_SNAPSHOT_AGE_DAYS.fallback,
                          )
                        }
                        onChange={(event) =>
                          setMaxSnapshotAgeText(event.target.value)
                        }
                        onBlur={(event) => {
                          const text = event.currentTarget.value;
                          setMaxSnapshotAgeText(null);
                          commitThreshold(
                            "max_snapshot_age_days",
                            text,
                            MAX_SNAPSHOT_AGE_DAYS,
                          );
                        }}
                      />
                    </div>
                  </div>

                  <div className="settings-row">
                    <div className="settings-readonly">
                      <DatabaseIcon size={16} />
                      <div>
                        <span>{t("settings.dataDir")}</span>
                        <code dir="ltr">{dataDir ?? "—"}</code>
                      </div>
                    </div>
                    {dataDir ? (
                      <div className="settings-action-row">
                        <IconButton
                          type="button"
                          size="sm"
                          label={
                            dataDirCopied
                              ? t("common.pathCopied")
                              : t("shortcuts.copyPath")
                          }
                          onClick={() => void copyDataDir()}
                        >
                          {dataDirCopied ? <CheckIcon /> : <CopyIcon />}
                        </IconButton>
                        <SrStatus>
                          {dataDirCopied ? t("common.pathCopied") : null}
                        </SrStatus>
                        {isTauri() ? (
                          <IconButton
                            type="button"
                            size="sm"
                            label={revealLabel}
                            onClick={revealDataDir}
                          >
                            <FolderOpenIcon />
                          </IconButton>
                        ) : null}
                      </div>
                    ) : null}
                  </div>
                  <SectionFeedback anchor="settings-data-dir" />

                  <div className="settings-row">
                    <div className="settings-readonly">
                      <HardDriveIcon size={16} />
                      <div>
                        <span>{t("settings.snapshots")}</span>
                        <code dir="ltr">
                          {info.data
                            ? `${formatCount(info.data.snapshot_count, i18n.language)} · ${formatBytes(info.data.snapshot_bytes, i18n.language)}`
                            : "—"}
                        </code>
                      </div>
                    </div>
                    <p className="field-hint settings-row-end-hint">
                      {t("settings.storageHint")}
                    </p>
                  </div>
                </SettingsGroup>

                <SettingsGroup
                  title={t("settings.dangerZoneTitle")}
                  id="danger"
                  className="danger-zone-section"
                >
                  <SettingsRow
                    title={t("settings.dangerZone")}
                    hint={t("settings.dangerDescription")}
                    note={<SectionFeedback anchor="settings-clear-history" />}
                  >
                    <Button
                      type="button"
                      onClick={requestClearHistory}
                      disabled={
                        clearHistory.isPending ||
                        (info.data?.snapshot_count ?? 0) === 0
                      }
                      variant="danger-ghost"
                      size="sm"
                      loading={clearHistory.isPending}
                    >
                      {t("settings.clearHistoryAction")}
                    </Button>
                  </SettingsRow>
                </SettingsGroup>
              </>
            ) : null}

            {activeTab === "index" ? (
              <SettingsGroup
                title={t("settings.indexSection")}
                id="index"
                className="index-settings"
              >
                <div className="settings-row is-stacked">
                  <div className="settings-row-head">
                    <div className="index-status-line">
                      <span
                        className={cn("index-state", indexStatus.data?.state)}
                      >
                        <DatabaseIcon size={13} />
                        {indexStatus.data?.state === "ready"
                          ? t("settings.ready")
                          : indexStatus.data?.state === "building"
                            ? t("settings.building")
                            : t("settings.notBuilt")}
                      </span>
                      {indexStatus.data?.state === "ready" &&
                      indexStatus.data.live_state === "watching" ? (
                        <span className="index-live is-watching">
                          <LiveMark state="watching" />
                          {t("settings.indexLive")}
                        </span>
                      ) : null}
                      {indexStatus.data?.state === "ready" &&
                      indexStatus.data.live_state === "syncing" ? (
                        <span className="index-live is-syncing">
                          <Spinner size={12} />
                          {t("settings.indexSyncing")}
                        </span>
                      ) : null}
                      {indexStatus.data?.totals ? (
                        <span className="index-counts">
                          {t("settings.indexProgress", {
                            files: formatCount(
                              indexStatus.data.totals.files,
                              i18n.language,
                            ),
                            size: formatBytes(
                              indexStatus.data.totals.allocated,
                              i18n.language,
                            ),
                          })}
                        </span>
                      ) : null}
                      {indexTimestamp &&
                      !(
                        isIndexStatusStale(indexStatus.data) &&
                        indexStatus.data?.live_state !== "out_of_sync"
                      ) ? (
                        <span className="index-counts">
                          {indexStatus.data?.updated_at &&
                          indexStatus.data.updated_at !==
                            indexStatus.data.built_at
                            ? t("settings.lastSynced")
                            : t("settings.lastBuilt")}{" "}
                          {formatRelative(indexTimestamp, i18n.language)}
                        </span>
                      ) : null}
                      {isIndexStatusStale(indexStatus.data) ? (
                        <span className="index-stale">
                          <WarningIcon size={13} aria-hidden="true" />
                          {indexStatus.data?.live_state === "out_of_sync"
                            ? t("search.indexOutOfSync")
                            : t("search.indexStale", {
                                age: formatRelative(
                                  indexTimestamp,
                                  i18n.language,
                                ),
                              })}
                        </span>
                      ) : null}
                    </div>
                    <div className="settings-action-row">
                      <Button
                        type="button"
                        size="sm"
                        loading={
                          indexStatus.data?.state === "building" ||
                          buildIndex.isPending
                        }
                        disabled={
                          indexStatus.data?.state === "building" ||
                          indexStatus.data?.live_state === "syncing" ||
                          buildIndex.isPending
                        }
                        onClick={() => buildIndex.mutate()}
                      >
                        {indexStatus.data?.state === "ready"
                          ? t("settings.rebuild")
                          : t("settings.build")}
                      </Button>
                      <Button
                        type="button"
                        onClick={requestClearIndex}
                        disabled={
                          indexStatus.data?.state !== "ready" ||
                          indexStatus.data?.live_state === "syncing"
                        }
                        variant="danger-ghost"
                        size="sm"
                      >
                        {t("settings.clear")}
                      </Button>
                    </div>
                  </div>
                  <SectionFeedback anchor="settings-index-build" />
                  <SectionFeedback anchor="settings-index-clear" />
                  {indexStatus.data?.state === "building" &&
                  indexStatus.data.progress ? (
                    <div className="index-build-status">
                      <ProgressBar
                        value={indexShare ?? 0}
                        label={t("search.indexBuildingTitle")}
                      />
                      <span>
                        {t("settings.indexProgress", {
                          files: formatCount(
                            indexStatus.data.progress.total_files,
                            i18n.language,
                          ),
                          size: formatBytes(
                            indexStatus.data.progress.allocated,
                            i18n.language,
                          ),
                        })}
                      </span>
                    </div>
                  ) : null}
                  {indexStatus.data?.error ? (
                    <p className="form-error">{indexStatus.data.error}</p>
                  ) : null}
                </div>

                <ToggleRow
                  title={t("settings.indexAutoSync")}
                  checked={draft.index_auto_sync}
                  onCheckedChange={(checked) => {
                    const current = draftRef.current;
                    if (!current) return;
                    commit({ ...current, index_auto_sync: checked }, true);
                  }}
                />

                <div className="settings-row is-stacked">
                  <div className="settings-row-head">
                    <span className="settings-row-title">
                      {t("settings.indexRoots")}
                    </span>
                    <IconButton
                      type="button"
                      size="sm"
                      label={t("settings.addRoot")}
                      onClick={async () => {
                        const folder = await api.pickFolder(
                          t("settings.addRoot"),
                        );
                        if (folder && !indexRoots.includes(folder))
                          setIndexRoots((current) => [...current, folder]);
                      }}
                    >
                      <FolderPlusIcon />
                    </IconButton>
                  </div>
                  <div className="root-picker is-bounded">
                    {indexRoots.map((root) => (
                      <div className="root-row" key={root}>
                        <span className="root-path" dir="ltr">
                          {root}
                        </span>
                        <IconButton
                          type="button"
                          size="sm"
                          onClick={() =>
                            setIndexRoots((current) =>
                              current.filter((item) => item !== root),
                            )
                          }
                          label={t("settings.removeRoot")}
                        >
                          <XIcon size={13} />
                        </IconButton>
                      </div>
                    ))}
                    {indexRoots.length === 0 ? (
                      <div className="empty-inline">
                        {t("settings.indexRootsEmpty")}
                      </div>
                    ) : null}
                  </div>
                  {(() => {
                    const savedRoots = (indexStatus.data?.roots ?? []).map(
                      (root) => root.display_path,
                    );
                    const dirty =
                      indexRoots.length !== savedRoots.length ||
                      indexRoots.some((root, i) => root !== savedRoots[i]);
                    if (!dirty) return null;
                    const busy =
                      indexStatus.data?.state === "building" ||
                      indexStatus.data?.live_state === "syncing" ||
                      buildIndex.isPending;
                    return (
                      <Notice
                        variant="note"
                        actions={
                          <Button
                            type="button"
                            variant="primary"
                            size="sm"
                            loading={
                              indexStatus.data?.state === "building" ||
                              buildIndex.isPending
                            }
                            disabled={busy}
                            onClick={() => buildIndex.mutate()}
                          >
                            {indexStatus.data?.state === "ready"
                              ? t("settings.rebuild")
                              : t("settings.build")}
                          </Button>
                        }
                      >
                        {t("settings.indexRootsDirty")}
                      </Notice>
                    );
                  })()}
                </div>
              </SettingsGroup>
            ) : null}

            {activeTab === "about" ? (
              <SettingsGroup
                title={t("settings.aboutSection")}
                id="about"
                className="about-section"
                footer={<p className="card-note">{t("settings.privacy")}</p>}
              >
                <div className="settings-row is-stacked">
                  <div className="settings-row-head">
                    <div className="about-identity">
                      <img
                        src="/app-mark-circle.png"
                        alt=""
                        className="about-mark"
                      />
                      <div className="about-identity-copy">
                        <strong>{t("app.name")}</strong>
                        <p className="about-meta">
                          <span>
                            {t("settings.version")}{" "}
                            <strong>{info.data?.version ?? "0.1.0"}</strong>
                          </span>
                          <span aria-hidden="true">·</span>
                          <span>
                            {t("settings.platform")}{" "}
                            <strong>
                              {info.data
                                ? `${info.data.platform} · ${info.data.arch}`
                                : "—"}
                            </strong>
                          </span>
                        </p>
                      </div>
                    </div>
                    <div className="about-update-action">
                      {updateState === "upToDate" ? (
                        <p className="update-note" role="status">
                          <CheckIcon size={14} aria-hidden="true" />
                          {t("settings.upToDate")}
                        </p>
                      ) : null}
                      {updateState === "downloading" ? null : updateState ===
                        "installed" ? (
                        <Button
                          type="button"
                          variant="primary"
                          size="sm"
                          onClick={restartForUpdate}
                        >
                          {t("settings.restart")}
                        </Button>
                      ) : updateKnown ? (
                        <Button
                          type="button"
                          variant="primary"
                          size="sm"
                          onClick={() => void installUpdate()}
                        >
                          {t("settings.updateTo", { version: updateVersion })}
                        </Button>
                      ) : (
                        <Button
                          type="button"
                          size="sm"
                          loading={updateState === "checking"}
                          onClick={() => void checkUpdate()}
                        >
                          {t("settings.checkUpdates")}
                        </Button>
                      )}
                    </div>
                  </div>

                  {updateState === "error" ? (
                    <p className="form-error">
                      {updateError ?? t("settings.updateError")}
                    </p>
                  ) : null}
                  {updateKnown ? (
                    <div className="update-panel">
                      <p className="update-panel-title">
                        <span className="update-panel-dot" aria-hidden="true" />
                        {t("settings.updateReady", { version: updateVersion })}
                      </p>
                      {updateNotes ? (
                        <p className="update-notes">{updateNotes}</p>
                      ) : null}
                    </div>
                  ) : null}
                  {updateState === "downloading" ? (
                    <div className="update-panel">
                      <div className="update-progress-head">
                        <span className="update-panel-title">
                          {updateVersion
                            ? t("settings.downloadingVersion", {
                                version: updateVersion,
                              })
                            : t("settings.downloading")}
                        </span>
                        <span>
                          {updateFraction !== null
                            ? formatPercent(updateFraction, i18n.language, 0)
                            : formatBytes(
                                updateProgress.downloaded,
                                i18n.language,
                              )}
                        </span>
                      </div>
                      {updateFraction !== null ? (
                        <ProgressBar
                          value={updateFraction}
                          label={t("settings.downloading")}
                        />
                      ) : null}
                      <p className="update-progress-note">
                        {updateProgress.total
                          ? `${formatBytes(updateProgress.downloaded, i18n.language)} / ${formatBytes(updateProgress.total, i18n.language)} · `
                          : ""}
                        {t("settings.downloadContinues")}
                      </p>
                    </div>
                  ) : null}
                  {updateState === "installed" ? (
                    <div className="update-panel">
                      <p className="update-panel-title is-done">
                        <CheckIcon size={14} aria-hidden="true" />
                        {updateVersion
                          ? t("settings.installedVersion", {
                              version: updateVersion,
                            })
                          : t("settings.installRestart")}
                      </p>
                    </div>
                  ) : null}
                  <SectionFeedback anchor="settings-update-restart" />
                </div>

                <ToggleRow
                  title={t("settings.autoUpdate")}
                  hint={t("settings.updateNote")}
                  checked={draft.auto_update_check}
                  onCheckedChange={(checked) =>
                    update("auto_update_check", checked)
                  }
                />

                <SettingsRow
                  title={t("settings.developedBy", { name: AUTHOR_NAME })}
                  hint={<span dir="ltr">{AUTHOR_GITHUB_DISPLAY}</span>}
                  note={<SectionFeedback anchor="settings-open-url" />}
                >
                  <div className="settings-action-row">
                    <IconButton
                      type="button"
                      size="sm"
                      label={t("settings.githubProfile")}
                      onClick={() => openExternalUrl(AUTHOR_GITHUB_URL)}
                    >
                      <ArrowSquareOutIcon />
                    </IconButton>
                  </div>
                </SettingsRow>
              </SettingsGroup>
            ) : null}
          </div>
        </div>
      </div>
    </div>
  );
}
