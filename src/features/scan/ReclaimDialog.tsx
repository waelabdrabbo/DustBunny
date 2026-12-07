import { useEffect, useMemo, useRef, useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { useQuery } from "@tanstack/react-query";
import { WarningIcon } from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { api, isTauri, onReclaimProgress } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { formatBytes, formatCount } from "@/lib/format";
import type {
  ArchiveFormat,
  ReclaimProgress,
  ReclaimResult,
  VolumeInfo,
} from "@/lib/types";
import Button from "@/components/Button";
import ProgressBar from "@/components/ProgressBar";
import Checkbox from "@/components/Checkbox";
import { ChipButton } from "@/components/Chip";
import DialogActions from "@/components/DialogActions";
import DialogShell from "@/components/DialogShell";
import Notice from "@/components/Notice";
import { ReviewList, ReviewPath, ReviewRow } from "@/components/Review";
import SegmentedControl from "@/components/SegmentedControl";

export type ReclaimDialogMode = "offload" | "archive";

export interface ReclaimTargetRow {
  id: number;
  name: string;
  path: string;
  size: number;
  allocated: number;
}

export interface ReclaimDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  mode: ReclaimDialogMode;
  scanId: string;
  rows: ReclaimTargetRow[];
  readOnly?: boolean;
  onCompleted?: (result: ReclaimResult) => void;
}

function defaultArchiveName(
  rows: ReclaimTargetRow[],
  format: ArchiveFormat,
): string {
  const base =
    rows.length === 1 ? rows[0]!.name : `dustbunny-archive-${rows.length}`;
  return format === "zip" ? `${base}.zip` : `${base}.tar.zst`;
}

function matchingVolumeForDest(
  dest: string,
  volumes: VolumeInfo[],
): VolumeInfo | null {
  if (!dest) return null;
  let best: VolumeInfo | null = null;
  for (const vol of volumes) {
    if (
      dest === vol.mount ||
      dest.startsWith(vol.mount.endsWith("/") ? vol.mount : `${vol.mount}/`)
    ) {
      if (!best || vol.mount.length > best.mount.length) {
        best = vol;
      }
    }
  }
  return best;
}

export default function ReclaimDialog({
  open,
  onOpenChange,
  mode,
  scanId,
  rows,
  readOnly = false,
  onCompleted,
}: ReclaimDialogProps) {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;

  const [destDir, setDestDir] = useState("");
  const [archiveFormat, setArchiveFormat] = useState<ArchiveFormat>("tar_zst");
  const [archivePath, setArchivePath] = useState("");
  const [trashOriginals, setTrashOriginals] = useState(true);
  const [running, setRunning] = useState(false);
  const [canceling, setCanceling] = useState(false);
  const [progress, setProgress] = useState<ReclaimProgress | null>(null);
  const [error, setError] = useState<string | null>(null);
  const opId = useRef<string | null>(null);
  const rowsKey = useMemo(() => rows.map((row) => row.id).join(","), [rows]);

  const volumesQuery = useQuery({
    queryKey: ["volumes"],
    queryFn: api.volumes,
    enabled: open && isTauri() && mode === "offload",
    staleTime: 60_000,
  });

  const externalVolumes = useMemo(
    () =>
      (volumesQuery.data ?? []).filter(
        (v) => !v.network && (v.removable || !v.is_home),
      ),
    [volumesQuery.data],
  );

  const totalBytes = useMemo(
    () => rows.reduce((sum, row) => sum + (row.allocated || row.size || 0), 0),
    [rows],
  );

  const requiredOffloadBytes = Math.ceil(totalBytes * 1.05);
  const targetVolume = useMemo(
    () => matchingVolumeForDest(destDir, volumesQuery.data ?? []),
    [destDir, volumesQuery.data],
  );
  const insufficientSpace =
    mode === "offload" &&
    targetVolume !== null &&
    targetVolume.available_bytes < requiredOffloadBytes;

  useEffect(() => {
    if (!open) return;
    opId.current = null;
    setDestDir("");
    setArchivePath("");
    setTrashOriginals(true);
    setCanceling(false);
    setError(null);
    setProgress(null);
  }, [open, mode, rowsKey]);

  useEffect(() => {
    if (!open) return;
    let disposed = false;
    let unlisten: (() => void) | null = null;
    void onReclaimProgress((event) => {
      if (disposed) return;
      if (opId.current === null) opId.current = event.op_id;
      else if (opId.current !== event.op_id) return;
      setProgress(event);
    })
      .then((fn) => {
        if (disposed) fn();
        else unlisten = fn;
      })
      .catch(() => {});
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [open]);

  const chooseOffloadFolder = async () => {
    try {
      const picked = await api.pickFolder(t("reclaim.chooseOffloadFolder"));
      if (picked) {
        setDestDir(picked);
        setError(null);
      }
    } catch (err) {
      setError(errorMessage(err));
    }
  };

  const chooseArchiveDest = async () => {
    try {
      const ext = archiveFormat === "zip" ? "zip" : "zst";
      const picked = await api.pickSaveFile(
        t("reclaim.chooseArchiveFile"),
        defaultArchiveName(rows, archiveFormat),
        ext,
      );
      if (picked) {
        setArchivePath(picked);
        setError(null);
      }
    } catch (err) {
      setError(errorMessage(err));
    }
  };

  const runAction = async () => {
    if (readOnly || rows.length === 0 || running) return;
    setRunning(true);
    setError(null);
    opId.current = null;
    setProgress(null);
    const nodeIds = rows.map((r) => r.id);
    try {
      const result =
        mode === "offload"
          ? await api.reclaimOffload(scanId, nodeIds, destDir, trashOriginals)
          : await api.reclaimArchive(
              scanId,
              nodeIds,
              archivePath,
              archiveFormat,
              trashOriginals,
            );
      onCompleted?.(result);
      onOpenChange(false);
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setRunning(false);
      setCanceling(false);
    }
  };

  const cancelRunning = () => {
    if (!progress?.op_id || canceling) return;
    setCanceling(true);
    void api.reclaimCancel(progress.op_id).catch((err) => {
      setCanceling(false);
      setError(errorMessage(err));
    });
  };

  const canSubmit =
    !readOnly &&
    !running &&
    rows.length > 0 &&
    !insufficientSpace &&
    (mode === "offload"
      ? destDir.trim().length > 0
      : archivePath.trim().length > 0);

  const pct =
    progress && progress.bytes_total > 0
      ? Math.min(
          100,
          Math.round((progress.bytes_done / progress.bytes_total) * 100),
        )
      : progress && progress.files_total > 0
        ? Math.min(
            100,
            Math.round((progress.files_done / progress.files_total) * 100),
          )
        : 0;

  return (
    <Dialog.Root
      open={open}
      onOpenChange={(next) => {
        if (!running) onOpenChange(next);
      }}
    >
      <DialogShell
        className="reclaim-dialog"
        busy={running}
        title={t(
          mode === "offload" ? "reclaim.offloadTitle" : "reclaim.archiveTitle",
        )}
        description={t(
          mode === "offload" ? "reclaim.offloadDesc" : "reclaim.archiveDesc",
          {
            count: rows.length,
            formatted: formatCount(rows.length, locale),
            size: formatBytes(totalBytes, locale),
          },
        )}
      >
        <div className="dialog-body reclaim-dialog-body">
          {readOnly ? (
            <Notice tone="warning" icon={WarningIcon}>
              {t("reclaim.readOnlyBlocked")}
            </Notice>
          ) : null}

          <ReviewList>
            {rows.slice(0, 8).map((row) => (
              <ReviewRow
                key={row.id}
                safety="safe"
                path={<ReviewPath path={row.path} display={row.name} />}
                size={formatBytes(row.allocated || row.size, locale)}
              />
            ))}
          </ReviewList>
          {rows.length > 8 ? (
            <p className="reclaim-more-note">
              {t("reclaim.moreItems", {
                count: rows.length - 8,
                formatted: formatCount(rows.length - 8, locale),
              })}
            </p>
          ) : null}

          {mode === "offload" ? (
            <div className="reclaim-field">
              {externalVolumes.length > 0 ? (
                <div className="reclaim-drive-chips">
                  {externalVolumes.map((vol) => (
                    <ChipButton
                      key={vol.id}
                      type="button"
                      className={
                        destDir === vol.mount ? "is-active" : undefined
                      }
                      aria-pressed={destDir === vol.mount}
                      disabled={running || readOnly}
                      onClick={() => {
                        setDestDir(vol.mount);
                        setError(null);
                      }}
                    >
                      {vol.name || vol.mount} ·{" "}
                      {t("home.free", {
                        size: formatBytes(vol.available_bytes, locale),
                      })}
                    </ChipButton>
                  ))}
                </div>
              ) : null}
              <div className="reclaim-picker-row">
                <span className="reclaim-dest-value" dir="ltr">
                  {destDir || t("reclaim.noDestination")}
                </span>
                <Button
                  type="button"
                  disabled={running || readOnly}
                  onClick={() => void chooseOffloadFolder()}
                >
                  {t("reclaim.chooseFolder")}
                </Button>
              </div>
              {insufficientSpace && targetVolume ? (
                <Notice tone="warning" icon={WarningIcon}>
                  {t("reclaim.insufficientSpace", {
                    available: formatBytes(
                      targetVolume.available_bytes,
                      locale,
                    ),
                    needed: formatBytes(requiredOffloadBytes, locale),
                  })}
                </Notice>
              ) : null}
            </div>
          ) : (
            <div className="reclaim-field">
              <SegmentedControl
                label={t("reclaim.formatLabel")}
                value={archiveFormat}
                onChange={(next) => {
                  setArchiveFormat(next);
                  if (archivePath) {
                    setArchivePath(
                      archivePath.replace(/\.(zip|tar\.zst)$/i, "") +
                        (next === "zip" ? ".zip" : ".tar.zst"),
                    );
                  }
                }}
                options={[
                  { value: "tar_zst", label: t("reclaim.formatTarZst") },
                  { value: "zip", label: t("reclaim.formatZip") },
                ]}
              />
              <div className="reclaim-picker-row">
                <span className="reclaim-dest-value" dir="ltr">
                  {archivePath || t("reclaim.noArchivePath")}
                </span>
                <Button
                  type="button"
                  disabled={running || readOnly}
                  onClick={() => void chooseArchiveDest()}
                >
                  {t("reclaim.chooseSavePath")}
                </Button>
              </div>
            </div>
          )}

          <label className="reclaim-checkbox-row">
            <Checkbox
              checked={trashOriginals}
              disabled={running || readOnly}
              onChange={(event) => setTrashOriginals(event.target.checked)}
            />
            <span>
              {t(
                mode === "offload"
                  ? "reclaim.trashAfterOffload"
                  : "reclaim.trashAfterArchive",
              )}
            </span>
          </label>

          {running && progress ? (
            <div className="reclaim-progress" role="status" aria-live="polite">
              <div className="reclaim-progress-head">
                <span dir="ltr">{progress.current_path}</span>
                <span>{pct}%</span>
              </div>
              <ProgressBar
                value={pct / 100}
                label={t(
                  mode === "offload"
                    ? "reclaim.offloadTitle"
                    : "reclaim.archiveTitle",
                )}
              />
            </div>
          ) : null}

          {error ? (
            <p className="form-error" role="alert">
              {error}
            </p>
          ) : null}
        </div>

        <DialogActions>
          {running ? (
            <Button
              type="button"
              variant="ghost"
              disabled={!progress?.op_id || canceling}
              loading={canceling}
              onClick={cancelRunning}
            >
              {t("common.cancel")}
            </Button>
          ) : (
            <Button
              type="button"
              variant="ghost"
              onClick={() => onOpenChange(false)}
            >
              {t("common.cancel")}
            </Button>
          )}
          <Button
            type="button"
            variant="primary"
            loading={running}
            disabled={!canSubmit}
            onClick={() => void runAction()}
          >
            {t(
              mode === "offload"
                ? "reclaim.offloadAction"
                : "reclaim.archiveAction",
            )}
          </Button>
        </DialogActions>
      </DialogShell>
    </Dialog.Root>
  );
}
