import { useEffect, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  Check,
  Database,
  FolderPlus,
  HardDrive,
  Loader2,
  Monitor,
  Moon,
  RefreshCw,
  Save,
  Sun,
  Trash2,
  X,
  Download,
  RotateCcw,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { api, onUpdateProgress } from "@/lib/api";
import { locales } from "@/i18n";
import { cn, formatBytes, formatCount, formatRelative } from "@/lib/format";
import { useAppStore } from "@/lib/store";
import { setWindowTheme } from "@/lib/window";
import Page from "@/app/Page";
import type { Settings, Theme } from "@/lib/types";

export default function SettingsPage() {
  const { t, i18n } = useTranslation();
  const queryClient = useQueryClient();
  const toast = useAppStore((state) => state.toast);
  const hydrate = useAppStore((state) => state.hydrateFromSettings);
  const setTheme = useAppStore((state) => state.setTheme);
  const setLocale = useAppStore((state) => state.setLocale);
  const query = useQuery({ queryKey: ["settings"], queryFn: api.settingsGet });
  const info = useQuery({ queryKey: ["appInfo"], queryFn: api.appInfo });
  const indexStatus = useQuery({ queryKey: ["indexStatus"], queryFn: api.indexStatus });
  const [draft, setDraft] = useState<Settings | null>(null);
  const [indexRoots, setIndexRoots] = useState<string[]>([]);
  const [updateInfo, setUpdateInfo] = useState<import("@/lib/types").UpdateInfo | null>(null);
  const [updateState, setUpdateState] = useState<
    "idle" | "checking" | "upToDate" | "available" | "downloading" | "installed" | "error"
  >("idle");
  const [updateProgress, setUpdateProgress] = useState<{ downloaded: number; total: number | null }>({
    downloaded: 0,
    total: null,
  });
  const [updateError, setUpdateError] = useState<string | null>(null);

  useEffect(() => {
    if (indexStatus.data?.roots?.length) {
      setIndexRoots(indexStatus.data.roots.map((root) => root.display_path));
    }
  }, [indexStatus.data?.roots]);

  const buildIndex = useMutation({
    mutationFn: () => api.indexBuild(indexRoots),
    onSuccess: (status) => {
      queryClient.setQueryData(["indexStatus"], status);
    },
    onError: (error) =>
      toast({ title: t("errors.generic"), message: String(error), tone: "danger" }),
  });

  useEffect(() => {
    let dispose: (() => void) | undefined;
    void onUpdateProgress((event) => {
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
      dispose = cleanup;
    });
    return () => dispose?.();
  }, []);

  const checkUpdate = useMutation({
    mutationFn: api.updateCheck,
    onMutate: () => {
      setUpdateState("checking");
      setUpdateError(null);
    },
    onSuccess: (info) => {
      setUpdateInfo(info);
      setUpdateState(info ? "available" : "upToDate");
    },
    onError: (error) => {
      setUpdateState("error");
      setUpdateError(String(error));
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
      setUpdateError(String(error));
    },
  });

  const clearIndex = useMutation({
    mutationFn: () => api.indexClear(),
    onSuccess: (status) => {
      queryClient.setQueryData(["indexStatus"], status);
      setIndexRoots([]);
    },
  });

  useEffect(() => {
    if (query.data && draft == null) setDraft(query.data);
  }, [query.data, draft]);

  const save = useMutation({
    mutationFn: (settings: Settings) => api.settingsSet(settings),
    onSuccess: (settings) => {
      setDraft(settings);
      hydrate(settings);
      queryClient.setQueryData(["settings"], settings);
      toast({ title: t("settings.saved"), tone: "success" });
    },
    onError: (error) => toast({ title: t("settings.saveError"), message: String(error), tone: "danger" }),
  });

  if (query.isLoading || !draft) {
    return (
      <div className="page loading-page">
        <Loader2 size={22} className="spin" />
        <span>{t("common.loading")}</span>
      </div>
    );
  }

  const update = <K extends keyof Settings>(key: K, value: Settings[K]) =>
    setDraft((current) => (current ? { ...current, [key]: value } : current));

  // Theme and language preview immediately and persist on their own. The rest
  // of the form still waits for Save, so its draft must not be reset here.
  const persistLive = (patch: Partial<Settings>) => {
    const base = query.data ?? draft;
    const next = { ...base, ...patch };
    queryClient.setQueryData(["settings"], next);
    void api
      .settingsSet(next)
      .catch((error) =>
        toast({ title: t("settings.saveError"), message: String(error), tone: "danger" }),
      );
  };

  const chooseTheme = (value: Theme) => {
    update("theme", value);
    setTheme(value);
    void setWindowTheme(value);
    persistLive({ theme: value });
  };

  const chooseLocale = (value: string) => {
    update("locale", value);
    setLocale(value);
    persistLive({ locale: value });
  };

  return (
    <Page
      className="settings-page"
      header={
        <header className="page-head">
          <div>
            <p className="micro-label">{t("nav.settings")}</p>
            <h1 className="display-title">{t("settings.title")}</h1>
            <p className="page-subtitle">{t("settings.subtitle")}</p>
          </div>
          <button
            type="button"
            className="button primary"
            onClick={() => save.mutate(draft)}
            disabled={save.isPending}
          >
            {save.isPending ? <Loader2 size={15} className="spin" /> : <Save size={15} />}
            {t("common.save")}
          </button>
        </header>
      }
    >
      <div className="settings-grid">
        <section className="settings-section">
          <div className="settings-section-head">
            <h2>{t("settings.appearance")}</h2>
            <p>{t("settings.languageHint")}</p>
          </div>
          <div className="field-group">
            <span className="field-label">{t("settings.theme")}</span>
            <div className="theme-options">
              {(
                [
                  ["system", Monitor],
                  ["dark", Moon],
                  ["light", Sun],
                ] as const
              ).map(([value, Icon]) => (
                <button
                  key={value}
                  type="button"
                  className={cn("theme-option", draft.theme === value && "is-active")}
                  onClick={() => chooseTheme(value)}
                >
                  <Icon size={17} />
                  {t(`settings.${value}`)}
                  {draft.theme === value ? <Check size={14} className="theme-check" /> : null}
                </button>
              ))}
            </div>
          </div>
          <label className="field-group">
            <span className="field-label">{t("settings.language")}</span>
            <select
              className="field select"
              value={draft.locale ?? "en"}
              onChange={(event) => chooseLocale(event.target.value)}
            >
              {locales.map((locale) => (
                <option key={locale.code} value={locale.code}>
                  {locale.nativeLabel === locale.label
                    ? locale.label
                    : `${locale.label} — ${locale.nativeLabel}`}
                </option>
              ))}
            </select>
          </label>
        </section>

        <section className="settings-section">
          <div className="settings-section-head">
            <h2>{t("settings.scanning")}</h2>
            <p>{t("settings.excludeHint")}</p>
          </div>
          <div className="option-stack">
            <label className="check-row">
              <input
                type="checkbox"
                checked={draft.include_hidden}
                onChange={(event) => update("include_hidden", event.target.checked)}
              />
              <span>{t("settings.includeHidden")}</span>
            </label>
            <label className="check-row">
              <input
                type="checkbox"
                checked={draft.cross_filesystems}
                onChange={(event) => update("cross_filesystems", event.target.checked)}
              />
              <span>{t("settings.crossFilesystems")}</span>
            </label>
            <label className="check-row">
              <input
                type="checkbox"
                checked={draft.live_updates}
                onChange={(event) => update("live_updates", event.target.checked)}
              />
              <span>{t("settings.liveUpdates")}</span>
            </label>
          </div>
          <label className="field-group">
            <span className="field-label">{t("settings.excludePatterns")}</span>
            <textarea
              className="field textarea"
              dir="ltr"
              rows={4}
              value={draft.exclude_patterns.join("\n")}
              onChange={(event) =>
                update(
                  "exclude_patterns",
                  event.target.value.split("\n").map((value) => value.trim()).filter(Boolean),
                )
              }
            />
          </label>
        </section>

        <section className="settings-section">
          <div className="settings-section-head">
            <h2>{t("settings.cleanup")}</h2>
            <p>{t("settings.permanentWarning")}</p>
          </div>
          <div className="segmented wide">
            <button
              type="button"
              className={draft.delete_mode === "trash" ? "is-active" : ""}
              onClick={() => update("delete_mode", "trash")}
            >
              {t("settings.trash")}
            </button>
            <button
              type="button"
              className={draft.delete_mode === "permanent" ? "is-active" : ""}
              onClick={() => update("delete_mode", "permanent")}
            >
              {t("settings.permanent")}
            </button>
          </div>
          <div className="field-row">
            <label className="field-group">
              <span className="field-label">{t("settings.keepScans")}</span>
              <input
                className="field"
                type="number"
                min={1}
                max={500}
                value={draft.max_snapshots}
                onChange={(event) => update("max_snapshots", Number(event.target.value))}
              />
            </label>
            <label className="field-group">
              <span className="field-label">{t("settings.keepDays")}</span>
              <input
                className="field"
                type="number"
                min={1}
                max={3650}
                value={draft.max_snapshot_age_days}
                onChange={(event) => update("max_snapshot_age_days", Number(event.target.value))}
              />
            </label>
          </div>
        </section>

        <section className="settings-section index-settings" id="index">
          <div className="settings-section-head">
            <h2>{t("settings.indexTitle")}</h2>
            <p>{t("settings.indexSubtitle")}</p>
          </div>
          <div className="index-status-line">
            <span className={cn("index-state", indexStatus.data?.state)}>
              <Database size={13} />
              {indexStatus.data?.state === "ready"
                ? t("settings.ready")
                : indexStatus.data?.state === "building"
                  ? t("settings.building")
                  : t("settings.notBuilt")}
            </span>
            {indexStatus.data?.totals ? (
              <span className="index-counts">
                {t("settings.indexProgress", {
                  files: formatCount(indexStatus.data.totals.files, i18n.language),
                  size: formatBytes(indexStatus.data.totals.allocated, i18n.language),
                })}
              </span>
            ) : null}
            {indexStatus.data?.built_at ? (
              <span className="index-counts">
                {t("settings.lastBuilt")} {formatRelative(indexStatus.data.built_at, i18n.language)}
              </span>
            ) : null}
          </div>
          <div className="root-picker">
            {indexRoots.map((root) => (
              <div className="root-row" key={root}>
                <span className="root-path" dir="ltr">{root}</span>
                <button
                  type="button"
                  className="icon-button tiny"
                  onClick={() => setIndexRoots((current) => current.filter((item) => item !== root))}
                  aria-label={t("settings.removeRoot")}
                >
                  <X size={13} />
                </button>
              </div>
            ))}
            {indexRoots.length === 0 ? (
              <div className="empty-inline">
                {t("settings.notBuilt")} — {t("settings.indexRoots")}
              </div>
            ) : null}
          </div>
          <div className="settings-action-row">
            <button
              type="button"
              className="button ghost small"
              onClick={async () => {
                const folder = await api.pickFolder(t("settings.addRoot"));
                if (folder && !indexRoots.includes(folder)) setIndexRoots((current) => [...current, folder]);
              }}
            >
              <FolderPlus size={14} /> {t("settings.addRoot")}
            </button>
            <button
              type="button"
              className="button subtle small"
              onClick={() => buildIndex.mutate()}
              disabled={indexStatus.data?.state === "building" || buildIndex.isPending}
            >
              {indexStatus.data?.state === "building" || buildIndex.isPending ? (
                <Loader2 size={14} className="spin" />
              ) : (
                <RefreshCw size={14} />
              )}
              {indexStatus.data?.state === "ready" ? t("settings.rebuild") : t("settings.build")}
            </button>
            <button
              type="button"
              className="button subtle small danger-text"
              onClick={() => clearIndex.mutate()}
              disabled={indexStatus.data?.state !== "ready"}
            >
              <Trash2 size={14} /> {t("settings.clear")}
            </button>
          </div>
          {indexStatus.data?.progress ? (
            <div className="index-build-status">
              <div className="progress-sweep" />
              <span>
                {formatCount(indexStatus.data.progress.total_files, i18n.language)} files ·{" "}
                {formatBytes(indexStatus.data.progress.allocated, i18n.language)}
              </span>
            </div>
          ) : null}
          {indexStatus.data?.error ? <p className="form-error">{indexStatus.data.error}</p> : null}
          <p className="field-hint">{t("settings.indexPrivacy")}</p>
        </section>

        <section className="settings-section">
          <div className="settings-section-head">
            <h2>{t("settings.storage")}</h2>
            <p>{t("settings.privacy")}</p>
          </div>
          <div className="settings-readonly">
            <Database size={16} />
            <div>
              <span>{t("settings.dataDir")}</span>
              <code dir="ltr">{info.data?.data_dir ?? "—"}</code>
            </div>
          </div>
          <div className="settings-readonly">
            <HardDrive size={16} />
            <div>
              <span>{t("settings.snapshots")}</span>
              <code dir="ltr">
              {info.data ? `${formatCount(info.data.snapshot_count, i18n.language)} · ${formatBytes(info.data.snapshot_bytes, i18n.language)}` : "—"}
            </code>
            </div>
          </div>
          <label className="check-row">
            <input
              type="checkbox"
              checked={draft.auto_update_check}
              onChange={(event) => update("auto_update_check", event.target.checked)}
            />
            <span>{t("settings.autoUpdate")}</span>
          </label>
          <div className="update-card">
            <div className="update-card-head">
              <div>
                <span className="field-label">{t("settings.updateChannel")}</span>
                <strong>{t("settings.currentVersion")} {info.data?.version ?? "0.1.0"}</strong>
              </div>
              <button
                type="button"
                className="button subtle small"
                onClick={() => checkUpdate.mutate()}
                disabled={updateState === "checking" || updateState === "downloading"}
              >
                {updateState === "checking" ? <Loader2 size={14} className="spin" /> : <RefreshCw size={14} />}
                {t("settings.checkUpdates")}
              </button>
            </div>
            {updateState === "upToDate" ? (
              <p className="update-note"><Check size={14} /> {t("settings.upToDate")}</p>
            ) : null}
            {updateState === "error" ? (
              <p className="form-error">{updateError ?? t("settings.updateError")}</p>
            ) : null}
            {updateState === "available" && updateInfo ? (
              <div className="update-available">
                <div>
                  <span className="tag">{t("settings.updateAvailable")}</span>
                  <strong>DustBunny {updateInfo.version}</strong>
                  {updateInfo.body ? <p>{updateInfo.body}</p> : null}
                </div>
                <button type="button" className="button primary small" onClick={() => installUpdate.mutate()}>
                  <Download size={14} /> {t("settings.updateNow")}
                </button>
              </div>
            ) : null}
            {updateState === "downloading" ? (
              <div className="update-progress">
                <div className="update-progress-head">
                  <span>{t("settings.downloading")}</span>
                  <span>
                    {formatBytes(updateProgress.downloaded, i18n.language)}
                    {updateProgress.total ? ` / ${formatBytes(updateProgress.total, i18n.language)}` : ""}
                  </span>
                </div>
                <div className="update-progress-track">
                  <span
                    style={{
                      width: updateProgress.total
                        ? `${Math.min(100, (updateProgress.downloaded / updateProgress.total) * 100)}%`
                        : "35%",
                    }}
                  />
                </div>
              </div>
            ) : null}
            {updateState === "installed" ? (
              <div className="update-installed">
                <p><Check size={14} /> {t("settings.installRestart")}</p>
                <button type="button" className="button primary small" onClick={() => void api.updateRestart()}>
                  <RotateCcw size={14} /> {t("settings.restart")}
                </button>
              </div>
            ) : null}
            <p className="field-hint">{t("settings.updateNote")}</p>
          </div>
        </section>

        <section className="settings-section about-section">
          <div className="settings-section-head">
            <h2>{t("settings.about")}</h2>
          </div>
          <div className="about-grid">
            <div>
              <span>{t("settings.version")}</span>
              <strong>{info.data?.version ?? "0.1.0"}</strong>
            </div>
            <div>
              <span>{t("settings.platform")}</span>
              <strong>{info.data ? `${info.data.platform} · ${info.data.arch}` : "—"}</strong>
            </div>
            <div>
              <span>{t("settings.dataDir")}</span>
              <strong className="mono" dir="ltr">{info.data?.data_dir ?? "—"}</strong>
            </div>
          </div>
          <p className="about-copy">{t("settings.privacy")}</p>
        </section>
      </div>
    </Page>
  );
}
