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
  ArrowCounterClockwiseIcon,
  ArrowSquareOutIcon,
  ArrowsClockwiseIcon,
  BellRingingIcon,
  CheckIcon,
  CopyIcon,
  DatabaseIcon,
  DownloadSimpleIcon,
  FolderOpenIcon,
  FolderPlusIcon,
  GearIcon,
  HardDriveIcon,
  InfoIcon,
  MonitorIcon,
  MoonIcon,
  PaperPlaneTiltIcon,
  ScanIcon,
  ShieldIcon,
  SunIcon,
  TrashIcon,
  WarningCircleIcon,
  WarningIcon,
  XIcon,
} from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { api, isTauri, onUpdateProgress } from "@/lib/api";
import { copyPath } from "@/lib/clipboard";
import { errorMessage } from "@/lib/errors";
import { confirmDestructive } from "@/lib/confirm";
import { locales } from "@/i18n";
import { cn, formatBytes, formatCount, formatRelative } from "@/lib/format";
import { formatShortcutChord } from "@/lib/platform";
import {
  indexFreshnessTimestamp,
  isIndexStatusStale,
} from "@/lib/indexFreshness";
import { useAppStore, type SettingsSection } from "@/lib/store";
import { useReturnFocus } from "@/lib/useReturnFocus";
import { useRevealLabel } from "@/lib/useNativeLabels";
import { useResolvedTheme } from "@/lib/useResolvedTheme";
import TextField from "@/components/TextField";
import Select from "@/components/Select";
import ScanSettingsFields from "@/features/scan/ScanSettingsFields";
import { AccessSettings } from "@/features/access/AccessNotice";
import { useAccessStatus } from "@/features/access/useAccessStatus";
import { LiveMark } from "@/components/LiveMark";
import type { ChartKind, IndexStatus, Settings, Theme } from "@/lib/types";

import Button from "@/components/Button";
import IconButton from "@/components/IconButton";
import Tag from "@/components/Tag";
import Tabs, { type TabItem } from "@/components/Tabs";
import Tooltip from "@/components/Tooltip";
import Spinner from "@/components/Spinner";
import DialogCloseButton from "@/components/DialogCloseButton";
import EmptyState from "@/components/EmptyState";
import Notice from "@/components/Notice";
import Switch from "@/components/Switch";

const AUTHOR_NAME = "Wael Abdrabbo";
const AUTHOR_GITHUB_DISPLAY = "github.com/waelabdrabbo";
const AUTHOR_GITHUB_URL = "https://github.com/waelabdrabbo";

const THRESHOLD_PCT = { min: 2, max: 40, fallback: 10 } as const;
const THRESHOLD_GB = { min: 1, max: 500, fallback: 15 } as const;

function clampThreshold(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, Math.round(value)));
}

type ToggleRowProps = {
  title: string;
  hint?: ReactNode;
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
  const returnFocus = useReturnFocus();

  return (
    <Dialog.Root
      open={section !== null}
      onOpenChange={(open) => {
        if (!open) closeSettings();
      }}
    >
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content
          className="dialog-content settings-dialog"
          aria-describedby={undefined}
          {...returnFocus}
        >
          {section ? (
            <SettingsBody section={section} onSectionChange={openSettings} />
          ) : null}
        </Dialog.Content>
      </Dialog.Portal>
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
  const toast = useAppStore((state) => state.toast);
  const hydrate = useAppStore((state) => state.hydrateFromSettings);
  const setTheme = useAppStore((state) => state.setTheme);
  const setLocale = useAppStore((state) => state.setLocale);
  const setChart = useAppStore((state) => state.setChart);
  const platform = useAppStore((state) => state.platform);
  const resolvedTheme = useResolvedTheme();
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
      toast({
        title: status.enabled
          ? t("settings.contextMenuEnabled")
          : t("settings.contextMenuDisabled"),
        tone: "success",
      });
    },
    onError: (error) =>
      toast({
        title: t("errors.generic"),
        message: errorMessage(error),
        tone: "danger",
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

  const [draft, setDraft] = useState<Settings | null>(null);
  const [indexRoots, setIndexRoots] = useState<string[]>([]);
  const [, setRelativeTick] = useState(0);
  const [updateInfo, setUpdateInfo] = useState<
    import("@/lib/types").UpdateInfo | null
  >(null);
  const [updateState, setUpdateState] = useState<
    | "idle"
    | "checking"
    | "upToDate"
    | "available"
    | "downloading"
    | "installed"
    | "error"
  >("idle");
  const [updateProgress, setUpdateProgress] = useState<{
    downloaded: number;
    total: number | null;
  }>({
    downloaded: 0,
    total: null,
  });
  const [updateError, setUpdateError] = useState<string | null>(null);
  const [thresholdPctText, setThresholdPctText] = useState<string | null>(null);
  const [thresholdGbText, setThresholdGbText] = useState<string | null>(null);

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
    enabled: isTauri() && Boolean(draft?.low_disk_alert_enabled),
  });

  useEffect(() => {
    setThresholdPctText(null);
    setThresholdGbText(null);
  }, [
    draft?.low_disk_alert_enabled,
    draft?.low_disk_threshold_pct,
    draft?.low_disk_threshold_gb,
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
      toast({
        title: t("errors.generic"),
        message: errorMessage(error),
        tone: "danger",
      }),
  });

  const clearHistory = useMutation({
    mutationFn: () => api.historyClear(),
    onSuccess: (removed) => {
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
      void queryClient.invalidateQueries({ queryKey: ["appInfo"] });
      toast({
        title:
          removed > 0
            ? t("settings.historyCleared", { count: removed })
            : t("settings.historyEmpty"),
        tone: removed > 0 ? "success" : "neutral",
      });
    },
    onError: (error) =>
      toast({
        title: t("errors.generic"),
        message: errorMessage(error),
        tone: "danger",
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

  useEffect(() => {
    let disposed = false;
    let dispose: (() => void) | undefined;
    void onUpdateProgress((event) => {
      if (disposed) return;
      if (event.state === "downloading") {
        setUpdateState("downloading");
        setUpdateProgress({
          downloaded: event.downloaded ?? 0,
          total: event.total ?? null,
        });
      } else if (event.state === "installed") {
        setUpdateState("installed");
      }
    }).then((cleanup) => {
      if (disposed) cleanup();
      else dispose = cleanup;
    });
    return () => {
      disposed = true;
      dispose?.();
    };
  }, []);

  const checkUpdate = useMutation({
    mutationFn: api.updateCheck,
    onMutate: () => {
      setUpdateState("checking");
      setUpdateError(null);
    },
    onSuccess: (nextInfo) => {
      setUpdateInfo(nextInfo);
      setUpdateState(nextInfo ? "available" : "upToDate");
    },
    onError: (error) => {
      setUpdateState("error");
      setUpdateError(errorMessage(error));
    },
  });

  const installUpdate = useMutation({
    mutationFn: api.updateInstall,
    onMutate: () => {
      setUpdateState("downloading");
      setUpdateProgress({ downloaded: 0, total: null });
    },
    onSuccess: () => setUpdateState("installed"),
    onError: (error) => {
      setUpdateState("error");
      setUpdateError(errorMessage(error));
    },
  });

  const clearIndex = useMutation({
    mutationFn: () => api.indexClear(),
    onSuccess: (status) => {
      queryClient.setQueryData(["indexStatus"], status);
      setIndexRoots([]);
    },
    onError: (error) =>
      toast({
        title: t("errors.generic"),
        message: errorMessage(error),
        tone: "danger",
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

  const draftRef = useRef<Settings | null>(null);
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
      toast({
        title: t("settings.saveError"),
        message: errorMessage(error),
        tone: "danger",
      });
    },
  });

  const setAutostart = useMutation({
    mutationFn: (enabled: boolean) => api.autostartSet(enabled),
    onSuccess: (enabled) => {
      queryClient.setQueryData(["autostartStatus"], enabled);
    },
    onError: (error) =>
      toast({
        title: t("errors.generic"),
        message: errorMessage(error),
        tone: "danger",
      }),
  });

  const requestNotificationPermission = useMutation({
    mutationFn: api.notificationRequestPermission,
    onSuccess: (status) => {
      queryClient.setQueryData(["notificationsStatus"], status);
      toast({
        title:
          status === "granted"
            ? t("settings.notificationsAllowed")
            : t("settings.notificationsNotGranted"),
        tone: status === "granted" ? "success" : "neutral",
      });
    },
    onError: (error) =>
      toast({
        title: t("errors.generic"),
        message: errorMessage(error),
        tone: "danger",
      }),
  });

  const sendTestNotification = useMutation({
    mutationFn: api.notificationTest,
    onSuccess: () =>
      toast({ title: t("settings.testNotificationSent"), tone: "success" }),
    onError: (error) =>
      toast({
        title: t("settings.testNotificationFailed"),
        message: errorMessage(error),
        tone: "danger",
      }),
  });

  const saveMutate = save.mutate;

  const flushPending = useCallback(() => {
    if (saveTimerRef.current) {
      window.clearTimeout(saveTimerRef.current);
      saveTimerRef.current = null;
    }
    const pending = pendingRef.current;
    if (!pending) return;
    pendingRef.current = null;
    setSaveState("saving");
    saveMutate(pending);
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
          icon={WarningCircleIcon}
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
    key: "low_disk_threshold_pct" | "low_disk_threshold_gb",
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
  const nativeControlsDisabled = save.isPending || !isTauri();
  const permissionNeeded =
    alertsEnabled &&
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
      dot: updateState === "available" ? "accent" : undefined,
    },
  ];

  const dataDir = info.data?.data_dir;

  const copyDataDir = async () => {
    if (!dataDir) return;
    if (await copyPath(dataDir)) {
      toast({ title: t("common.pathCopied"), tone: "success" });
    }
  };

  const revealDataDir = () => {
    if (!dataDir) return;
    void api.revealPath(dataDir).catch((error) =>
      toast({
        title: t("errors.generic"),
        message: errorMessage(error),
        tone: "danger",
      }),
    );
  };

  const openExternalUrl = (url: string) => {
    if (!isTauri()) {
      window.open(url, "_blank", "noopener,noreferrer");
      return;
    }
    void api.openUrl(url).catch((error) =>
      toast({
        title: t("errors.generic"),
        message: errorMessage(error),
        tone: "danger",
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
          <div
            className="settings-panel"
            role="tabpanel"
            id={`settings-panel-${activeTab}`}
            aria-labelledby={`settings-tab-${activeTab}`}
          >
            {activeTab === "general" ? (
              <>
                <section className="settings-section" id="appearance">
                  <div className="settings-section-head">
                    <h4>{t("settings.appearance")}</h4>
                  </div>
                  <div className="settings-group-card">
                    <div className="settings-row">
                      <div className="settings-row-copy">
                        <span className="settings-row-title">
                          {t("settings.theme")}
                        </span>
                        <p className="field-hint">{t("settings.themeHint")}</p>
                      </div>
                      <div
                        className="theme-options"
                        role="group"
                        aria-label={t("settings.theme")}
                      >
                        {(
                          [
                            ["system", MonitorIcon],
                            ["dark", MoonIcon],
                            ["light", SunIcon],
                          ] as const
                        ).map(([value, Icon]) => (
                          <button
                            key={value}
                            type="button"
                            className={cn(
                              "theme-option",
                              draft.theme === value && "is-active",
                            )}
                            aria-pressed={draft.theme === value}
                            onClick={() => chooseTheme(value)}
                          >
                            <Icon size={15} />
                            {t(`settings.${value}`)}
                          </button>
                        ))}
                      </div>
                    </div>

                    <div className="settings-row">
                      <div className="settings-row-copy">
                        <span className="settings-row-title">
                          {t("settings.language")}
                        </span>
                        <p className="field-hint">
                          {t("settings.languageHint")}{" "}
                          {t("settings.localeFormatHint")}
                        </p>
                      </div>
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
                    </div>

                    <div className="settings-row">
                      <div className="settings-row-copy">
                        <span className="settings-row-title">
                          {t("settings.defaultChart")}
                        </span>
                        <p className="field-hint">
                          {t("settings.defaultChartHint")}
                        </p>
                      </div>
                      <div
                        className="segmented"
                        role="group"
                        aria-label={t("settings.defaultChart")}
                      >
                        <button
                          type="button"
                          className={
                            draft.chart === "sunburst" ? "is-active" : ""
                          }
                          aria-pressed={draft.chart === "sunburst"}
                          onClick={() => chooseChart("sunburst")}
                        >
                          {t("chart.sunburst")}
                        </button>
                        <button
                          type="button"
                          className={
                            draft.chart === "treemap" ? "is-active" : ""
                          }
                          aria-pressed={draft.chart === "treemap"}
                          onClick={() => chooseChart("treemap")}
                        >
                          {t("chart.treemap")}
                        </button>
                      </div>
                    </div>
                  </div>
                </section>

                <section className="settings-section" id="integration">
                  <div className="settings-section-head">
                    <h4>{t("settings.integrationTitle")}</h4>
                  </div>
                  <div className="settings-group-card">
                    <ToggleRow
                      title={t("settings.contextMenuLabel")}
                      hint={
                        shellIntegration.data
                          ? `${shellIntegration.data.platform_label} · ${shellIntegration.data.detail}`
                          : t("settings.contextMenuHint")
                      }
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

                    <div className="settings-row">
                      <div className="settings-row-copy">
                        <span className="settings-row-title">
                          {t("settings.globalShortcutLabel")}
                        </span>
                        <p className="field-hint">
                          {t("settings.globalShortcutHint")}
                        </p>
                        {shortcutStatus.data?.supported === false ? (
                          <p className="field-hint">
                            {t("settings.shortcutUnsupported")}
                          </p>
                        ) : null}
                        {shortcutError ? (
                          <p className="form-error">{shortcutError}</p>
                        ) : null}
                      </div>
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
                    </div>
                  </div>
                </section>

                <section className="settings-section" id="menu-bar">
                  <div className="settings-section-head">
                    <h4>{t("settings.traySectionTitle")}</h4>
                  </div>
                  <div className="settings-group-card">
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
                      hint={t("settings.launchAtLoginHint")}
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
                      onCheckedChange={(checked) =>
                        toggleLaunchAtLogin(checked)
                      }
                    />

                    <ToggleRow
                      title={t("settings.lowDiskAlerts")}
                      hint={t("settings.lowDiskAlertsHint")}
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
                                loading={
                                  requestNotificationPermission.isPending
                                }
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
                        <div className="settings-action-row">
                          <Button
                            type="button"
                            variant="subtle"
                            size="sm"
                            icon={<PaperPlaneTiltIcon size={14} />}
                            loading={sendTestNotification.isPending}
                            disabled={!alertsEnabled || nativeControlsDisabled}
                            onClick={() => sendTestNotification.mutate()}
                          >
                            {t("settings.sendTestNotification")}
                          </Button>
                        </div>
                      </div>
                    </ToggleRow>

                    <div className="settings-row">
                      <div className="settings-row-copy">
                        <span className="settings-row-title">
                          {t("settings.cleanupReminder")}
                        </span>
                        <p className="field-hint">
                          {t("settings.cleanupReminderHint")}
                        </p>
                      </div>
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
                    </div>
                  </div>
                </section>
              </>
            ) : null}

            {activeTab === "scanning" ? (
              <>
                <section className="settings-section" id="scanning">
                  <div className="settings-section-head">
                    <h4>{t("settings.scanOptions")}</h4>
                  </div>
                  <div className="settings-group-card settings-scanning-card">
                    <ScanSettingsFields
                      settings={draft}
                      update={update}
                      showExcludeHint
                    />
                  </div>
                </section>

                <AccessSettings />
              </>
            ) : null}

            {activeTab === "cleanup" ? (
              <>
                <section className="settings-section" id="cleanup">
                  <div className="settings-section-head">
                    <h4>{t("settings.cleanup")}</h4>
                  </div>
                  <div className="settings-group-card">
                    <div className="settings-row">
                      <div className="settings-row-copy">
                        <span className="settings-row-title">
                          {t("settings.deleteMode")}
                        </span>
                        <p className="field-hint">
                          {t("settings.permanentWarning")}
                        </p>
                      </div>
                      <div
                        className="segmented"
                        role="group"
                        aria-label={t("settings.deleteMode")}
                      >
                        <button
                          type="button"
                          className={
                            draft.delete_mode === "trash" ? "is-active" : ""
                          }
                          aria-pressed={draft.delete_mode === "trash"}
                          onClick={() => update("delete_mode", "trash")}
                        >
                          {t("settings.trash")}
                        </button>
                        <button
                          type="button"
                          className={
                            draft.delete_mode === "permanent" ? "is-active" : ""
                          }
                          aria-pressed={draft.delete_mode === "permanent"}
                          onClick={() => update("delete_mode", "permanent")}
                        >
                          {t("settings.permanent")}
                        </button>
                      </div>
                    </div>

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
                        <Button
                          type="button"
                          variant="ghost"
                          size="sm"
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
                          <FolderPlusIcon size={14} />{" "}
                          {t("settings.addProtectedPath")}
                        </Button>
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
                  </div>
                </section>

                <section className="settings-section" id="storage">
                  <div className="settings-section-head">
                    <h4>{t("settings.historyStorage")}</h4>
                  </div>
                  <div className="settings-group-card">
                    <div className="settings-row is-stacked">
                      <div className="field-row">
                        <TextField
                          label={t("settings.keepScans")}
                          type="number"
                          min={1}
                          max={500}
                          value={draft.max_snapshots}
                          onChange={(event) =>
                            update("max_snapshots", Number(event.target.value))
                          }
                        />
                        <TextField
                          label={t("settings.keepDays")}
                          type="number"
                          min={1}
                          max={3650}
                          value={draft.max_snapshot_age_days}
                          onChange={(event) =>
                            update(
                              "max_snapshot_age_days",
                              Number(event.target.value),
                            )
                          }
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
                          <Tooltip hint={t("shortcuts.copyPath")}>
                            <IconButton
                              type="button"
                              size="sm"
                              label={t("shortcuts.copyPath")}
                              onClick={() => void copyDataDir()}
                            >
                              <CopyIcon size={14} />
                            </IconButton>
                          </Tooltip>
                          {isTauri() ? (
                            <Tooltip hint={revealLabel}>
                              <IconButton
                                type="button"
                                size="sm"
                                label={revealLabel}
                                onClick={revealDataDir}
                              >
                                <FolderOpenIcon size={14} />
                              </IconButton>
                            </Tooltip>
                          ) : null}
                        </div>
                      ) : null}
                    </div>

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
                  </div>
                </section>

                <section
                  className="settings-section danger-zone-section"
                  id="danger"
                >
                  <div className="settings-section-head">
                    <h4>{t("settings.dangerZoneTitle")}</h4>
                  </div>
                  <div className="settings-group-card">
                    <div className="settings-row">
                      <div className="settings-row-copy">
                        <h4 className="settings-row-title">
                          {t("settings.dangerZone")}
                        </h4>
                        <p className="field-hint">
                          {t("settings.dangerDescription")}
                        </p>
                      </div>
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
                        icon={<TrashIcon size={14} />}
                      >
                        {t("settings.clearHistoryAction")}
                      </Button>
                    </div>
                  </div>
                </section>
              </>
            ) : null}

            {activeTab === "index" ? (
              <section className="settings-section index-settings" id="index">
                <div className="settings-section-head">
                  <h4>{t("settings.indexSection")}</h4>
                </div>
                <div className="settings-group-card">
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
                          onClick={() => buildIndex.mutate()}
                          disabled={
                            indexStatus.data?.state === "building" ||
                            indexStatus.data?.live_state === "syncing" ||
                            buildIndex.isPending
                          }
                          variant="subtle"
                          size="sm"
                          loading={
                            indexStatus.data?.state === "building" ||
                            buildIndex.isPending
                          }
                          icon={<ArrowsClockwiseIcon size={14} />}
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
                          <TrashIcon size={14} /> {t("settings.clear")}
                        </Button>
                      </div>
                    </div>
                    {indexStatus.data?.state === "building" &&
                    indexStatus.data.progress ? (
                      <div className="index-build-status">
                        <div className="progress-sweep" />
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
                      <Button
                        type="button"
                        onClick={async () => {
                          const folder = await api.pickFolder(
                            t("settings.addRoot"),
                          );
                          if (folder && !indexRoots.includes(folder))
                            setIndexRoots((current) => [...current, folder]);
                        }}
                        variant="ghost"
                        size="sm"
                      >
                        <FolderPlusIcon size={14} /> {t("settings.addRoot")}
                      </Button>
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
                  </div>
                </div>
              </section>
            ) : null}

            {activeTab === "about" ? (
              <section className="settings-section about-section" id="about">
                <div className="settings-section-head">
                  <h4>{t("settings.aboutSection")}</h4>
                </div>
                <div className="settings-group-card">
                  <div className="settings-row is-stacked">
                    <div className="settings-row-head">
                      <div className="about-identity">
                        <img
                          src={
                            resolvedTheme === "light"
                              ? "/app-mark-light.svg"
                              : "/app-mark-dark.svg"
                          }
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
                      <Button
                        type="button"
                        onClick={() => checkUpdate.mutate()}
                        disabled={
                          updateState === "checking" ||
                          updateState === "downloading"
                        }
                        variant="subtle"
                        size="sm"
                        loading={updateState === "checking"}
                        icon={<ArrowsClockwiseIcon size={14} />}
                      >
                        {t("settings.checkUpdates")}
                      </Button>
                    </div>

                    {updateState === "upToDate" ? (
                      <p className="update-note">
                        <CheckIcon size={14} /> {t("settings.upToDate")}
                      </p>
                    ) : null}
                    {updateState === "error" ? (
                      <p className="form-error">
                        {updateError ?? t("settings.updateError")}
                      </p>
                    ) : null}
                    {updateState === "available" && updateInfo ? (
                      <div className="update-available">
                        <div>
                          <Tag>{t("settings.updateAvailable")}</Tag>
                          <strong>DustBunny {updateInfo.version}</strong>
                          {updateInfo.body ? <p>{updateInfo.body}</p> : null}
                        </div>
                        <Button
                          type="button"
                          onClick={() => installUpdate.mutate()}
                          variant="primary"
                          size="sm"
                        >
                          <DownloadSimpleIcon size={14} />{" "}
                          {t("settings.updateNow")}
                        </Button>
                      </div>
                    ) : null}
                    {updateState === "downloading" ? (
                      <div className="update-progress">
                        <div className="update-progress-head">
                          <span>{t("settings.downloading")}</span>
                          <span>
                            {formatBytes(
                              updateProgress.downloaded,
                              i18n.language,
                            )}
                            {updateProgress.total
                              ? ` / ${formatBytes(updateProgress.total, i18n.language)}`
                              : ""}
                          </span>
                        </div>
                        <div className="update-progress-track">
                          <span
                            style={{
                              inlineSize: updateProgress.total
                                ? `${Math.min(100, (updateProgress.downloaded / updateProgress.total) * 100)}%`
                                : "35%",
                            }}
                          />
                        </div>
                      </div>
                    ) : null}
                    {updateState === "installed" ? (
                      <div className="update-installed">
                        <p>
                          <CheckIcon size={14} /> {t("settings.installRestart")}
                        </p>
                        <Button
                          type="button"
                          onClick={() =>
                            void api.updateRestart().catch((error) =>
                              toast({
                                title: t("errors.generic"),
                                message: errorMessage(error),
                                tone: "danger",
                              }),
                            )
                          }
                          variant="primary"
                          size="sm"
                        >
                          <ArrowCounterClockwiseIcon size={14} />{" "}
                          {t("settings.restart")}
                        </Button>
                      </div>
                    ) : null}
                  </div>

                  <ToggleRow
                    title={t("settings.autoUpdate")}
                    hint={t("settings.updateNote")}
                    checked={draft.auto_update_check}
                    onCheckedChange={(checked) =>
                      update("auto_update_check", checked)
                    }
                  />

                  <div className="settings-row">
                    <div className="settings-row-copy">
                      <span className="settings-row-title">
                        {t("settings.developedBy", { name: AUTHOR_NAME })}
                      </span>
                      <p className="field-hint">
                        <span dir="ltr">{AUTHOR_GITHUB_DISPLAY}</span>
                      </p>
                    </div>
                    <div className="settings-action-row">
                      <Button
                        type="button"
                        variant="subtle"
                        size="sm"
                        icon={<ArrowSquareOutIcon size={14} />}
                        onClick={() => openExternalUrl(AUTHOR_GITHUB_URL)}
                      >
                        {t("settings.githubProfile")}
                      </Button>
                    </div>
                  </div>
                </div>
                <p className="card-note">{t("settings.privacy")}</p>
              </section>
            ) : null}
          </div>
        </div>
      </div>
    </div>
  );
}
