import { useCallback, useEffect, useState } from "react";
import {
  CheckCircle2,
  RefreshCw,
  ShieldAlert,
  ShieldCheck,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { api } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { useAppStore } from "@/lib/store";
import { useStartScan } from "@/features/scan/useStartScan";
import Button from "@/components/Button";
import TextButton from "@/components/TextButton";

import { useAccessStatus } from "./useAccessStatus";
import "./access.css";

const DISMISSED_KEY = "dustbunny.accessNoticeDismissedAt";
const DISMISS_MS = 14 * 24 * 60 * 60 * 1000;

function readTimestamp(key: string): number | null {
  const raw = localStorage.getItem(key);
  if (!raw) return null;
  const value = Number(raw);
  return Number.isFinite(value) && value > 0 ? value : null;
}

export default function AccessNotice({
  variant,
  homeDir = null,
}: {
  variant: "banner" | "inline";
  homeDir?: string | null;
}) {
  const { t } = useTranslation();
  const status = useAccessStatus();
  const toast = useAppStore((state) => state.toast);
  const { scan } = useStartScan();
  const [dismissed, setDismissed] = useState(() => {
    const at = readTimestamp(DISMISSED_KEY);
    return at !== null && Date.now() - at < DISMISS_MS;
  });
  const [sawDenied, setSawDenied] = useState(false);
  const denied = status.data?.full_disk_access === false;
  const granted = status.data?.full_disk_access === true;

  useEffect(() => {
    if (!denied) return;
    setSawDenied(true);
  }, [denied]);

  useEffect(() => {
    if (!granted) return;
    localStorage.removeItem(DISMISSED_KEY);
    setDismissed(false);
  }, [granted]);

  const openSettings = useCallback(() => {
    void api.openPrivacySettings().catch((error) =>
      toast({
        title: t("access.openError"),
        message: errorMessage(error),
        tone: "danger",
      }),
    );
  }, [t, toast]);

  const checkAgain = useCallback(() => {
    void status.refetch();
  }, [status]);

  const hideDenied = useCallback(() => {
    localStorage.setItem(DISMISSED_KEY, String(Date.now()));
    setDismissed(true);
  }, []);

  const hideGranted = useCallback(() => {
    localStorage.removeItem(DISMISSED_KEY);
    setSawDenied(false);
    setDismissed(false);
  }, []);

  const rescan = useCallback(() => {
    if (!homeDir) return;
    hideGranted();
    scan([homeDir]);
  }, [hideGranted, homeDir, scan]);

  if (variant === "inline") {
    if (!denied) return null;
    return (
      <div className="access-inline">
        <ShieldAlert size={14} aria-hidden="true" />
        <p>{t("access.inlineBody")}</p>
        <TextButton type="button" onClick={openSettings}>
          {t("access.openSettings")}
        </TextButton>
      </div>
    );
  }

  if (denied && !dismissed) {
    return (
      <section className="access-notice" aria-labelledby="access-notice-title">
        <span className="access-notice-icon" aria-hidden="true">
          <ShieldAlert size={18} />
        </span>
        <div className="access-notice-copy">
          <h2 id="access-notice-title">{t("access.title")}</h2>
          <p>{t("access.body")}</p>
        </div>
        <div className="access-notice-actions">
          <Button
            type="button"
            variant="primary"
            size="sm"
            onClick={openSettings}
          >
            {t("access.openSettings")}
          </Button>
          <TextButton type="button" onClick={checkAgain}>
            {t("access.checkAgain")}
          </TextButton>
          <TextButton type="button" onClick={hideDenied}>
            {t("access.notNow")}
          </TextButton>
        </div>
      </section>
    );
  }

  if (granted && sawDenied) {
    return (
      <section
        className="access-notice is-granted"
        aria-labelledby="access-granted-title"
      >
        <span className="access-notice-icon" aria-hidden="true">
          <CheckCircle2 size={18} />
        </span>
        <div className="access-notice-copy">
          <h2 id="access-granted-title">{t("access.grantedTitle")}</h2>
          <p>{t("access.grantedBody")}</p>
        </div>
        <div className="access-notice-actions">
          {homeDir ? (
            <Button
              type="button"
              variant="ghost"
              size="sm"
              icon={<RefreshCw size={14} />}
              onClick={rescan}
            >
              {t("access.rescan")}
            </Button>
          ) : null}
          <TextButton type="button" onClick={hideGranted}>
            {t("access.dismiss")}
          </TextButton>
        </div>
      </section>
    );
  }

  return null;
}

/** The permanent home for the status: Settings → Access. */
export function AccessSettings() {
  const { t } = useTranslation();
  const status = useAccessStatus();
  const platform = useAppStore((state) => state.platform);
  const toast = useAppStore((state) => state.toast);
  const state = status.data?.full_disk_access;
  const label = status.isLoading
    ? t("common.loading")
    : state === true
      ? t("access.statusGranted")
      : state === false
        ? t("access.statusDenied")
        : t("access.statusUnknown");

  const openSettings = () => {
    void api.openPrivacySettings().catch((error) =>
      toast({
        title: t("access.openError"),
        message: errorMessage(error),
        tone: "danger",
      }),
    );
  };

  const relaunch = () => {
    void api.relaunch().catch((error) =>
      toast({
        title: t("errors.generic"),
        message: errorMessage(error),
        tone: "danger",
      }),
    );
  };

  if (platform !== "macos") return null;

  return (
    <section className="settings-section access-settings" id="access">
      <div className="settings-section-head">
        <h2>{t("access.settingsTitle")}</h2>
        <p>{t("access.settingsHint")}</p>
      </div>
      <div className="settings-readonly">
        <ShieldCheck size={16} />
        <div>
          <span>{t("access.statusLabel")}</span>
          <strong
            className={state === false ? "access-status is-denied" : undefined}
          >
            {label}
          </strong>
        </div>
      </div>
      <div className="settings-action-row">
        <Button type="button" onClick={openSettings} variant="subtle" size="sm">
          {t("access.openSettings")}
        </Button>
        <Button
          type="button"
          onClick={() => void status.refetch()}
          disabled={status.isFetching}
          variant="subtle"
          size="sm"
        >
          {t("access.checkAgain")}
        </Button>
        <Button type="button" onClick={relaunch} variant="subtle" size="sm">
          {t("access.relaunch")}
        </Button>
      </div>
      <p className="card-note">{t("access.relaunchHint")}</p>
    </section>
  );
}
