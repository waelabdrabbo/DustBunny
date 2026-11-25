import { useCallback, useEffect, useState } from "react";
import {
  ArrowsClockwiseIcon,
  CheckCircleIcon,
  ShieldCheckIcon,
  ShieldWarningIcon,
} from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { api } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { useAppStore } from "@/lib/store";
import { useStartScan } from "@/features/scan/useStartScan";
import Button from "@/components/Button";
import TextButton from "@/components/TextButton";
import Notice from "@/components/Notice";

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
      <Notice
        className="access-inline"
        tone="warning"
        icon={ShieldWarningIcon}
        actions={
          <TextButton type="button" onClick={openSettings}>
            {t("access.openSettings")}
          </TextButton>
        }
      >
        {t("access.inlineBody")}
      </Notice>
    );
  }

  if (denied && !dismissed) {
    return (
      <Notice
        variant="banner"
        tone="warning"
        icon={ShieldWarningIcon}
        title={t("access.title")}
        actions={
          <>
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
          </>
        }
      >
        {t("access.body")}
      </Notice>
    );
  }

  if (granted && sawDenied) {
    return (
      <Notice
        variant="banner"
        tone="positive"
        icon={CheckCircleIcon}
        title={t("access.grantedTitle")}
        actions={
          <>
            {homeDir ? (
              <Button
                type="button"
                variant="ghost"
                size="sm"
                icon={<ArrowsClockwiseIcon size={14} />}
                onClick={rescan}
              >
                {t("access.rescan")}
              </Button>
            ) : null}
            <TextButton type="button" onClick={hideGranted}>
              {t("access.dismiss")}
            </TextButton>
          </>
        }
      >
        {t("access.grantedBody")}
      </Notice>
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
        <h4>{t("access.settingsTitle")}</h4>
      </div>
      <div className="settings-group-card">
        <div className="settings-row">
          <div className="settings-row-copy">
            <div className="settings-readonly">
              <ShieldCheckIcon size={16} />
              <div>
                <span>{t("access.statusLabel")}</span>
                <strong
                  className={
                    state === false ? "access-status is-denied" : undefined
                  }
                >
                  {label}
                </strong>
              </div>
            </div>
            <p className="field-hint">{t("access.relaunchHint")}</p>
          </div>
          <div className="settings-action-row">
            <Button
              type="button"
              onClick={openSettings}
              variant={state === false ? "primary" : "subtle"}
              size="sm"
            >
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
            <Button type="button" onClick={relaunch} variant="ghost" size="sm">
              {t("access.relaunch")}
            </Button>
          </div>
        </div>
      </div>
    </section>
  );
}
