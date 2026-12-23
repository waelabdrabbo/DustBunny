import { useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { useTranslation } from "react-i18next";
import Button from "@/components/Button";
import DialogActions from "@/components/DialogActions";
import DialogShell from "@/components/DialogShell";
import SectionHeading from "@/components/SectionHeading";
import StatList, { type Stat } from "@/components/StatList";
import { api } from "@/lib/api";
import { copyPath } from "@/lib/clipboard";
import { confirmDestructive } from "@/lib/confirm";
import { errorMessage } from "@/lib/errors";
import { useFeedback, useFeedbackState } from "@/lib/feedback";
import {
  formatCount,
  formatMemory,
  formatPercent,
  formatRate,
} from "@/lib/format";
import type { ProcessEntry } from "@/lib/types";
import ProcessIcon from "./ProcessIcon";

interface Props {
  entry: ProcessEntry | null;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onTerminated?: () => void;
}

export default function ProcessDetailDialog({
  entry,
  open,
  onOpenChange,
  onTerminated,
}: Props) {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const pageFeedback = useFeedback();
  const dialogFeedback = useFeedbackState();
  const [copied, setCopied] = useState(false);
  const [pending, setPending] = useState<"terminate" | "force" | null>(null);

  if (!entry) return null;

  const path = entry.app_path ?? entry.exe_path;
  const pids =
    entry.children.length > 0
      ? entry.children.map((child) => child.pid)
      : [entry.pid];
  const power = new Intl.NumberFormat(locale, {
    maximumFractionDigits: 1,
    minimumFractionDigits: entry.power_impact >= 10 ? 0 : 1,
  }).format(entry.power_impact);

  const stats: Stat[] = [
    { label: t("status.columnPid"), value: String(entry.pid), ltr: true },
    {
      label: t("status.processor"),
      value: formatPercent(entry.usage, locale),
    },
    {
      label: t("status.memory"),
      value: formatMemory(entry.memory_bytes, locale),
    },
    {
      label: t("status.columnPower"),
      value: power,
      ltr: true,
    },
    {
      label: t("status.diskRead"),
      value: formatRate(entry.disk_read_bytes_per_sec, locale),
    },
    {
      label: t("status.diskWrite"),
      value: formatRate(entry.disk_write_bytes_per_sec, locale),
    },
  ];

  const handleCopyPath = async () => {
    if (!path) return;
    await copyPath(path);
    setCopied(true);
    window.setTimeout(() => setCopied(false), 1800);
  };

  const handleSignal = async (force: boolean) => {
    dialogFeedback.clear();
    if (force) {
      const ok = await confirmDestructive({
        title: t("status.forceQuitTitle", { name: entry.name }),
        message: t("status.forceQuitConfirm", { name: entry.name }),
        okLabel: t("status.forceQuit"),
        cancelLabel: t("common.cancel"),
        tone: "danger",
      });
      if (!ok) return;
    }
    setPending(force ? "force" : "terminate");
    try {
      await api.systemStatusTerminate(pids, force);
      pageFeedback.notify({
        tone: "success",
        message: force
          ? t("status.forceQuitDone", { name: entry.name })
          : t("status.terminateDone", { name: entry.name }),
      });
      onTerminated?.();
      onOpenChange(false);
    } catch (error) {
      dialogFeedback.notify({
        tone: "error",
        message: errorMessage(error),
      });
    } finally {
      setPending(null);
    }
  };

  return (
    <Dialog.Root
      open={open}
      onOpenChange={(next) => {
        if (!next) {
          setCopied(false);
          dialogFeedback.clear();
        }
        onOpenChange(next);
      }}
    >
      <DialogShell
        title={entry.name}
        description={t("status.processDetailSubtitle", {
          pid: entry.pid,
          count: entry.process_count,
          formatted: formatCount(entry.process_count, locale),
        })}
        className="status-process-dialog"
        busy={pending !== null}
        feedback={dialogFeedback}
        focusField={false}
      >
        <div className="status-process-dialog-body">
          <div className="status-process-dialog-hero">
            <ProcessIcon path={entry.app_path} name={entry.name} size="lg" />
            <div className="status-process-dialog-meta">
              <p className="status-process-dialog-name">
                <bdi>{entry.name}</bdi>
              </p>
              {path ? (
                <p className="status-process-dialog-path" dir="ltr">
                  {path}
                </p>
              ) : null}
            </div>
          </div>

          <StatList items={stats} variant="rows" />

          {entry.children.length > 0 ? (
            <div className="status-process-children">
              <SectionHeading
                title={t("status.processListHeading")}
                level={3}
                count={formatCount(entry.process_count, locale)}
                compact
              />
              <div className="status-process-children-scroll">
                <table className="status-process-table is-compact">
                  <thead>
                    <tr>
                      <th scope="col">{t("status.columnName")}</th>
                      <th scope="col">{t("status.columnPid")}</th>
                      <th scope="col">{t("status.processor")}</th>
                      <th scope="col">{t("status.memory")}</th>
                    </tr>
                  </thead>
                  <tbody>
                    {entry.children.map((child) => (
                      <tr key={child.pid}>
                        <th scope="row">
                          <bdi>{child.name}</bdi>
                        </th>
                        <td>{child.pid}</td>
                        <td>{formatPercent(child.usage, locale)}</td>
                        <td>{formatMemory(child.memory_bytes, locale)}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            </div>
          ) : null}
        </div>

        <DialogActions>
          <Button
            variant="danger-ghost"
            disabled={pending !== null}
            onClick={() => void handleSignal(false)}
          >
            {t("status.terminate")}
          </Button>
          <Button
            variant="danger"
            disabled={pending !== null}
            onClick={() => void handleSignal(true)}
          >
            {t("status.forceQuit")}
          </Button>
          {path ? (
            <Button
              disabled={pending !== null}
              onClick={() => void handleCopyPath()}
            >
              {copied ? t("status.copied") : t("status.copyPath")}
            </Button>
          ) : null}
          <Button
            variant="primary"
            disabled={pending !== null}
            onClick={() => onOpenChange(false)}
          >
            {t("common.close")}
          </Button>
        </DialogActions>
      </DialogShell>
    </Dialog.Root>
  );
}
