import { useEffect, useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { ChevronUp, Folder, Loader2, X } from "lucide-react";
import { useTranslation } from "react-i18next";
import type { CloudDir, SshDir } from "@/lib/types";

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
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content
          className="dialog-content remote-dir-dialog"
          aria-describedby="remote-dir-desc"
        >
          <div className="dialog-head">
            <div>
              <Dialog.Title className="dialog-title">{title}</Dialog.Title>
              <Dialog.Description id="remote-dir-desc" className="dialog-desc">
                {t("connections.browseHint")}
              </Dialog.Description>
            </div>
            <Dialog.Close asChild>
              <button
                type="button"
                className="icon-button"
                aria-label={t("common.close")}
              >
                <X size={18} />
              </button>
            </Dialog.Close>
          </div>
          <div className="remote-dir-path">
            <code dir="ltr">{path || "/"}</code>
            {parent != null ? (
              <button
                type="button"
                className="button ghost small"
                onClick={() => onNavigate(parent)}
              >
                <ChevronUp size={14} />
                {t("connections.up")}
              </button>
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
            <button type="submit" className="button ghost small">
              {t("connections.go")}
            </button>
          </form>
          <div className="remote-dir-list" role="list">
            {loading ? (
              <div className="inline-loading">
                <Loader2 size={16} className="spin" />
                {t("common.loading")}
              </div>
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
          <div className="dialog-actions">
            <Dialog.Close asChild>
              <button type="button" className="button ghost">
                {t("common.cancel")}
              </button>
            </Dialog.Close>
            <button
              type="button"
              className="button primary"
              onClick={() => onPick(path)}
            >
              {t("connections.useFolder")}
            </button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
