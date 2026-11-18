import { useEffect, useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { ChevronUp, Folder } from "lucide-react";
import { useTranslation } from "react-i18next";
import { useReturnFocus } from "@/lib/useReturnFocus";
import type { CloudDir, SshDir } from "@/lib/types";

import Button from "@/components/Button";
import DialogHeader from "@/components/DialogHeader";
import DialogCloseButton from "@/components/DialogCloseButton";
import LoadingState from "@/components/LoadingState";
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
  const returnFocus = useReturnFocus();
  const [manual, setManual] = useState(path);
  useEffect(() => setManual(path), [path, open]);
  const parent = parentOf(path);

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content
          className="dialog-content remote-dir-dialog"
          {...returnFocus}
        >
          <DialogHeader
            title={title}
            description={t("connections.browseHint")}
            actions={<DialogCloseButton />}
          />
          <div className="dialog-body">
            <div className="remote-dir-path">
              <code dir="ltr">{path || "/"}</code>
              {parent != null ? (
                <Button
                  type="button"
                  onClick={() => onNavigate(parent)}
                  variant="ghost"
                  size="sm"
                >
                  <ChevronUp size={14} />
                  {t("connections.up")}
                </Button>
              ) : null}
            </div>
            <form
              className="remote-dir-manual"
              onSubmit={(event) => {
                event.preventDefault();
                if (manual.trim()) onNavigate(manual.trim());
              }}
            >
              <input
                className="field"
                dir="ltr"
                value={manual}
                aria-label={t("connections.folderPath")}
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
                    <Folder size={16} aria-hidden="true" />
                    <span dir="ltr">{entry.name}</span>
                  </button>
                ))
              )}
            </div>
          </div>
          <div className="dialog-actions">
            <Dialog.Close asChild>
              <Button type="button" variant="ghost">
                {t("common.cancel")}
              </Button>
            </Dialog.Close>
            <Button
              type="button"
              onClick={() => onPick(path)}
              variant="primary"
            >
              {t("connections.useFolder")}
            </Button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
