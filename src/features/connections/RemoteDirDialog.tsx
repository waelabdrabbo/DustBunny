import { useEffect, useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { CaretUpIcon, FolderIcon } from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import type { CloudDir, SshDir } from "@/lib/types";

import Button from "@/components/Button";
import IconButton from "@/components/IconButton";
import LoadingState from "@/components/LoadingState";
import TextField from "@/components/TextField";
import DialogShell from "@/components/DialogShell";
import DialogActions from "@/components/DialogActions";
interface Props {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: string;
  path: string;
  entries: Array<SshDir | CloudDir>;
  loading: boolean;
  error: string | null;
  onNavigate: (path: string) => void;
  onPick: (path: string) => void;
}

function parentOf(path: string): string | null {
  const trimmed = path.replace(/\/+$/, "");
  if (!trimmed || trimmed === "~") return null;
  const index = trimmed.lastIndexOf("/");
  if (index < 0) return "";
  return trimmed.slice(0, index);
}

export default function RemoteDirDialog({
  open,
  onOpenChange,
  title,
  path,
  entries,
  loading,
  error,
  onNavigate,
  onPick,
}: Props) {
  const { t } = useTranslation();
  const [manual, setManual] = useState(path);
  useEffect(() => setManual(path), [path, open]);
  const parent = parentOf(path);

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <DialogShell
        title={title}
        description={t("connections.browseHint")}
        className="remote-dir-dialog"
      >
        <div className="dialog-body">
          <form
            className="remote-dir-manual"
            onSubmit={(event) => {
              event.preventDefault();
              if (manual.trim()) onNavigate(manual.trim());
            }}
          >
            <IconButton
              type="button"
              size="sm"
              label={t("connections.up")}
              disabled={parent == null}
              onClick={() => parent != null && onNavigate(parent)}
            >
              <CaretUpIcon />
            </IconButton>
            <TextField
              label={t("connections.folderPath")}
              hideLabel
              dir="ltr"
              value={manual}
              placeholder="/"
              onChange={(event) => setManual(event.target.value)}
            />
            <Button type="submit" variant="ghost" size="sm">
              {t("connections.go")}
            </Button>
          </form>
          <div className="remote-dir-list" role="list">
            {loading ? (
              <LoadingState
                rows={5}
                density="compact"
                label={t("common.loading")}
              />
            ) : error ? (
              <p className="form-error" role="alert">
                {error}
              </p>
            ) : entries.length === 0 ? (
              <p className="muted-copy">{t("connections.noFolders")}</p>
            ) : (
              entries.map((entry) => (
                <button
                  key={entry.path}
                  type="button"
                  className="remote-dir-row"
                  role="listitem"
                  onClick={() => onNavigate(entry.path)}
                >
                  <FolderIcon size={16} aria-hidden="true" />
                  <span dir="ltr">{entry.name}</span>
                </button>
              ))
            )}
          </div>
        </div>
        <DialogActions>
          <Dialog.Close asChild>
            <Button type="button" variant="ghost">
              {t("common.cancel")}
            </Button>
          </Dialog.Close>
          <Button
            type="button"
            onClick={() => onPick(manual.trim() || path)}
            variant="primary"
          >
            {t("connections.useFolder")}
          </Button>
        </DialogActions>
      </DialogShell>
    </Dialog.Root>
  );
}
