import { useCallback, useEffect, useId, useState } from "react";
import {
  ArrowsClockwiseIcon,
  CheckCircleIcon,
  ShieldWarningIcon,
} from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { api } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { useFeedback } from "@/lib/feedback";
import { useAppStore } from "@/lib/store";
import { useStartScan } from "@/features/scan/useStartScan";
import Button from "@/components/Button";
import IconButton from "@/components/IconButton";
import Notice from "@/components/Notice";
import SectionFeedback from "@/components/SectionFeedback";
import { SettingsGroup, SettingsRow } from "@/components/Settings";
import Spinner from "@/components/Spinner";
import Tag from "@/components/Tag";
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
  const { notifySection } = useFeedback();
  const anchor = useId();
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
      notifySection(anchor, {
        tone: "error",
        title: t("access.openError"),
        message: errorMessage(error),
      }),
    );
  }, [anchor, notifySection, t]);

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
          <div className="access-notice-actions">
            <TextButton type="button" onClick={openSettings}>
              {t("access.openSettings")}
            </TextButton>
            <SectionFeedback anchor={anchor} />
          </div>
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
        className="access-notice"
        tone="warning"
        icon={ShieldWarningIcon}
        title={t("access.title")}
        hint={t("access.body")}
        actions={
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
            <SectionFeedback anchor={anchor} />
          </div>
        }
      />
    );
  }

  if (granted && sawDenied) {
    return (
      <Notice
        variant="banner"
        className="access-notice"
        tone="positive"
        icon={CheckCircleIcon}
        title={t("access.grantedTitle")}
        hint={t("access.grantedBody")}
        actions={
          <>
            {homeDir ? (
              <IconButton
                type="button"
                size="sm"
                label={t("access.rescan")}
                onClick={rescan}
              >
                <ArrowsClockwiseIcon />
              </IconButton>
            ) : null}
            <TextButton type="button" onClick={hideGranted}>
              {t("access.dismiss")}
            </TextButton>
          </>
        }
      />
    );
  }

  return null;
}

/** The permanent home for the status: Settings → Access. */
export function AccessSettings() {
  const { t } = useTranslation();
  const status = useAccessStatus();
  const platform = useAppStore((state) => state.platform);
  const { notifySection } = useFeedback();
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
      notifySection("access-settings-open", {
        tone: "error",
        title: t("access.openError"),
        message: errorMessage(error),
      }),
    );
  };

  const relaunch = () => {
    void api.relaunch().catch((error) =>
      notifySection("access-settings-relaunch", {
        tone: "error",
        title: t("errors.generic"),
        message: errorMessage(error),
      }),
    );
  };

  if (platform !== "macos") return null;

  const statusTone =
    state === true ? "live" : state === false ? "warning" : "quiet";

  return (
    <SettingsGroup
      title={t("access.settingsTitle")}
      id="access"
      className="access-settings"
    >
      <SettingsRow
        className="access-settings-row"
        title={
          <span className="access-settings-title">
            <span>{t("access.statusLabel")}</span>
            <Tag tone={statusTone}>{label}</Tag>
          </span>
        }
        hint={t("access.relaunchHint")}
      >
        <div className="settings-action-row access-settings-actions">
          <Button
            type="button"
            onClick={openSettings}
            variant={state === false ? "primary" : "default"}
            size="sm"
          >
            {t("access.openSettings")}
          </Button>
          <Button
            type="button"
            onClick={relaunch}
            variant={state === false ? "ghost" : "default"}
            size="sm"
          >
            {t("access.relaunch")}
          </Button>
          <IconButton
            type="button"
            size="sm"
            label={t("access.checkAgain")}
            aria-busy={status.isFetching || undefined}
            disabled={status.isFetching}
            onClick={() => void status.refetch()}
          >
            {status.isFetching ? (
              <Spinner size={14} />
            ) : (
              <ArrowsClockwiseIcon />
            )}
          </IconButton>
          <SectionFeedback anchor="access-settings-open" />
          <SectionFeedback anchor="access-settings-relaunch" />
        </div>
      </SettingsRow>
    </SettingsGroup>
  );
}
