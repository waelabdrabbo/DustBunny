import { useEffect, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import * as Dialog from "@radix-ui/react-dialog";
import {
  Cloud,
  CloudCog,
  FolderOpen,
  Globe2,
  HardDrive,
  RefreshCw,
  Server,
  Terminal,
  X,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router-dom";
import { api, isTauri } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { providerLabel } from "@/lib/remote";
import type {
  CloudDir,
  SshAuthMethod,
  SshDir,
  SshProbeResponse,
  SshTestRequest,
  LocalSync,
} from "@/lib/types";
import { useRemoteScan } from "./useRemoteScan";
import CloudConnectDialog from "./CloudConnectDialog";
import RemoteDirDialog from "./RemoteDirDialog";
import "./connections.css";

import Button from "@/components/Button";
import FormField from "@/components/FormField";
import IconButton from "@/components/IconButton";
import Spinner from "@/components/Spinner";
import DialogHeader from "@/components/DialogHeader";
import LoadingState from "@/components/LoadingState";
interface SshForm {
  host: string;
  port: string;
  user: string;
  root: string;
  method: SshAuthMethod;
  keyPath: string;
  password: string;
  passphrase: string;
}

const emptySsh: SshForm = {
  host: "",
  port: "22",
  user: "",
  root: "",
  method: "agent",
  keyPath: "",
  password: "",
  passphrase: "",
};

function sshRequest(form: SshForm): SshTestRequest {
  const port = Number(form.port) || 22;
  return {
    host: form.host.trim(),
    port,
    user: form.user.trim(),
    root: form.root.trim(),
    method: form.method,
    path: form.method === "key" ? form.keyPath.trim() || undefined : undefined,
    passphrase:
      form.method === "key" ? form.passphrase || undefined : undefined,
    password: form.method === "password" ? form.password : undefined,
  };
}

export default function RemoteScanDialog({
  open,
  onOpenChange,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const { start } = useRemoteScan();
  const [mode, setMode] = useState<"ssh" | "cloud">("ssh");
  const cloud = useQuery({
    queryKey: ["cloudStatus"],
    queryFn: api.cloudStatus,
    enabled: open && mode === "cloud" && isTauri(),
  });
  const [form, setForm] = useState<SshForm>(emptySsh);
  const [probe, setProbe] = useState<SshProbeResponse | null>(null);
  const [testing, setTesting] = useState(false);
  const [message, setMessage] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [dirOpen, setDirOpen] = useState(false);
  const [dirLoading, setDirLoading] = useState(false);
  const [dirError, setDirError] = useState<string | null>(null);
  const [dirPath, setDirPath] = useState("");
  const [dirs, setDirs] = useState<Array<SshDir | CloudDir>>([]);
  const [dirMode, setDirMode] = useState<"ssh" | "cloud" | null>(null);
  const [cloudRemote, setCloudRemote] = useState<string | null>(null);
  const [connectProvider, setConnectProvider] = useState<string | null>(null);

  const update = <K extends keyof SshForm>(key: K, value: SshForm[K]) => {
    setForm((current) => ({ ...current, [key]: value }));
    setProbe(null);
    setMessage(null);
    setError(null);
  };

  const test = async (): Promise<SshProbeResponse | null> => {
    setTesting(true);
    setError(null);
    setMessage(null);
    try {
      const result = await api.sshTest(sshRequest(form));
      setProbe(result);
      if (result.status === "ok") setMessage(t("connections.connected"));
      else if (
        result.status === "auth_failed" ||
        result.status === "unreachable" ||
        result.status === "no_sftp"
      ) {
        setError(result.message);
      } else if (result.status === "passphrase_required") {
        setError(t("connections.passphraseRequired"));
      }
      return result;
    } catch (err) {
      setError(errorMessage(err));
      return null;
    } finally {
      setTesting(false);
    }
  };

  const scanSsh = async () => {
    let current = probe;
    if (!current || current.status !== "ok") current = await test();
    if (!current || current.status !== "ok") return;
    const request = sshRequest(form);
    const summary = await start({
      kind: "ssh",
      host: request.host,
      port: request.port,
      user: request.user,
      root: current.resolved_root,
      method: request.method,
      path: request.path,
      passphrase: request.passphrase,
      password: request.password,
    });
    if (summary) onOpenChange(false);
  };

  const scanCloud = async (
    remote: string,
    path: string,
    provider?: string | null,
  ) => {
    const summary = await start({ kind: "cloud", remote, path, provider });
    if (summary) onOpenChange(false);
  };

  const loadSshDirs = async (path: string) => {
    setDirMode("ssh");
    setDirOpen(true);
    setDirLoading(true);
    setDirError(null);
    try {
      const response = await api.sshDirs(sshRequest(form), path);
      setDirPath(response.path);
      setDirs(response.dirs);
    } catch (err) {
      setDirError(errorMessage(err));
    } finally {
      setDirLoading(false);
    }
  };

  const loadCloudDirs = async (remote: string, path: string) => {
    setDirMode("cloud");
    setCloudRemote(remote);
    setDirOpen(true);
    setDirLoading(true);
    setDirError(null);
    try {
      const response = await api.cloudBrowse(remote, path);
      setDirPath(path);
      setDirs(response);
    } catch (err) {
      setDirError(errorMessage(err));
    } finally {
      setDirLoading(false);
    }
  };

  const browseSsh = async () => {
    let current = probe;
    if (!current || current.status !== "ok") current = await test();
    if (!current || current.status !== "ok") return;
    await loadSshDirs(current.resolved_root || form.root || "~");
  };

  const pickDir = async (path: string) => {
    setDirOpen(false);
    if (dirMode === "ssh") {
      setForm((current) => ({ ...current, root: path }));
      setProbe(null);
      setMessage(null);
      return;
    }
    if (dirMode === "cloud" && cloudRemote) {
      await scanCloud(cloudRemote, path);
    }
  };

  const scanLocal = async (path: string) => {
    try {
      const summary = await api.startScan({ roots: [path], save: true });
      if (summary) {
        onOpenChange(false);
        navigate(`/scan/${summary.id}`);
      }
    } catch (err) {
      setError(errorMessage(err));
    }
  };

  const onTabKeyDown = (event: React.KeyboardEvent<HTMLButtonElement>) => {
    if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
    event.preventDefault();
    const next = mode === "ssh" ? "cloud" : "ssh";
    setMode(next);
    requestAnimationFrame(() => {
      document.getElementById(`remote-scan-tab-${next}`)?.focus();
    });
  };

  const challenge = probe?.status === "host_key_unknown" ? probe : null;
  const mismatch = probe?.status === "host_key_mismatch" ? probe : null;
  const providerButtons = [
    { key: "google_drive", label: "Google Drive" },
    { key: "onedrive", label: "OneDrive" },
    { key: "dropbox", label: "Dropbox" },
  ];

  useEffect(() => {
    if (!open) return;
    setMode("ssh");
    setDirOpen(false);
    setConnectProvider(null);
    setForm((current) => ({ ...current, password: "", passphrase: "" }));
    setProbe(null);
    setError(null);
    setMessage(null);
  }, [open]);

  const handleOpenChange = (next: boolean) => {
    if (!next && connectProvider) {
      void api
        .cloudConnectCancel()
        .catch((error) => console.warn("cloud connect cancel failed", error));
    }
    onOpenChange(next);
  };

  useEffect(() => {
    if (!dirOpen) {
      setDirs([]);
      setDirError(null);
    }
  }, [dirOpen]);

  return (
    <Dialog.Root open={open} onOpenChange={handleOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content
          className="dialog-content remote-scan-dialog"
          aria-describedby="remote-scan-desc"
        >
          <DialogHeader
            title={t("connections.title")}
            description={t("connections.subtitle")}
            descriptionId="remote-scan-desc"
            actions={
              <div className="remote-scan-head-actions">
                {mode === "cloud" ? (
                  <Button
                    onClick={() => void cloud.refetch()}
                    variant="ghost"
                    size="sm"
                  >
                    <RefreshCw size={14} />
                    {t("connections.checkAgain")}
                  </Button>
                ) : null}
                <Dialog.Close asChild>
                  <IconButton label={t("common.close")}>
                    <X size={18} />
                  </IconButton>
                </Dialog.Close>
              </div>
            }
          />
          <div
            className="scan-tabs remote-scan-tabs"
            role="tablist"
            aria-label={t("connections.title")}
          >
            <button
              type="button"
              role="tab"
              id="remote-scan-tab-ssh"
              aria-selected={mode === "ssh"}
              tabIndex={mode === "ssh" ? 0 : -1}
              className={mode === "ssh" ? "scan-tab is-active" : "scan-tab"}
              onClick={() => setMode("ssh")}
              onKeyDown={onTabKeyDown}
            >
              <Server size={15} aria-hidden="true" />
              {t("connections.sshTitle")}
            </button>
            <button
              type="button"
              role="tab"
              id="remote-scan-tab-cloud"
              aria-selected={mode === "cloud"}
              tabIndex={mode === "cloud" ? 0 : -1}
              className={mode === "cloud" ? "scan-tab is-active" : "scan-tab"}
              onClick={() => setMode("cloud")}
              onKeyDown={onTabKeyDown}
            >
              <Cloud size={15} aria-hidden="true" />
              {t("connections.cloudTitle")}
            </button>
          </div>
          <div className="remote-scan-body">
            {mode === "ssh" ? (
              <section
                id="remote-scan-panel-ssh"
                role="tabpanel"
                aria-labelledby="remote-scan-tab-ssh"
                className="connection-section"
              >
                <p className="remote-scan-hint">{t("connections.sshHint")}</p>
                <div className="connection-form">
                  <div className="field-row">
                    <FormField label={t("connections.host")}>
                      <input
                        className="field"
                        dir="ltr"
                        autoComplete="off"
                        placeholder="server.example.com"
                        value={form.host}
                        onChange={(event) => update("host", event.target.value)}
                      />
                    </FormField>
                    <FormField
                      className="narrow-field"
                      label={t("connections.port")}
                    >
                      <input
                        className="field"
                        dir="ltr"
                        inputMode="numeric"
                        value={form.port}
                        onChange={(event) => update("port", event.target.value)}
                      />
                    </FormField>
                  </div>
                  <FormField label={t("connections.user")}>
                    <input
                      className="field"
                      dir="ltr"
                      autoComplete="username"
                      value={form.user}
                      onChange={(event) => update("user", event.target.value)}
                    />
                  </FormField>
                  <FormField label={t("connections.auth")}>
                    <select
                      className="field"
                      value={form.method}
                      onChange={(event) =>
                        update("method", event.target.value as SshAuthMethod)
                      }
                    >
                      <option value="agent">
                        {t("connections.authAgent")}
                      </option>
                      <option value="key">{t("connections.authKey")}</option>
                      <option value="password">
                        {t("connections.authPassword")}
                      </option>
                    </select>
                  </FormField>
                  {form.method === "key" ? (
                    <FormField label={t("connections.keyPath")}>
                      <div className="field-with-action">
                        <input
                          className="field"
                          dir="ltr"
                          value={form.keyPath}
                          placeholder="~/.ssh/id_ed25519"
                          onChange={(event) =>
                            update("keyPath", event.target.value)
                          }
                        />
                        <Button
                          type="button"
                          onClick={async () => {
                            const path = await api.pickFile(
                              t("connections.chooseKey"),
                            );
                            if (path) update("keyPath", path);
                          }}
                          variant="ghost"
                          size="sm"
                        >
                          <FolderOpen size={15} />
                          {t("connections.chooseKey")}
                        </Button>
                      </div>
                    </FormField>
                  ) : null}
                  {form.method === "password" ? (
                    <FormField
                      label={t("connections.password")}
                      hint={t("connections.passwordHint")}
                    >
                      <input
                        className="field"
                        dir="ltr"
                        type="password"
                        autoComplete="current-password"
                        value={form.password}
                        onChange={(event) =>
                          update("password", event.target.value)
                        }
                      />
                    </FormField>
                  ) : null}
                  <FormField label={t("connections.folder")}>
                    <div className="field-with-action">
                      <input
                        className="field"
                        dir="ltr"
                        placeholder={t("connections.folderPlaceholder")}
                        value={form.root}
                        onChange={(event) => update("root", event.target.value)}
                      />
                      <Button
                        type="button"
                        onClick={() => void browseSsh()}
                        variant="ghost"
                        size="sm"
                      >
                        <FolderOpen size={15} />
                        {t("connections.browse")}
                      </Button>
                    </div>
                  </FormField>
                  {challenge ? (
                    <div className="connection-challenge">
                      <Terminal size={18} aria-hidden="true" />
                      <div>
                        <p>{t("connections.hostKeyUnknown")}</p>
                        <code dir="ltr">{challenge.fingerprint}</code>
                        <Button
                          type="button"
                          onClick={async () => {
                            try {
                              await api.sshTrust(challenge.token);
                              await test();
                            } catch (err) {
                              setError(errorMessage(err));
                            }
                          }}
                          variant="ghost"
                          size="sm"
                        >
                          {t("connections.trustHost")}
                        </Button>
                      </div>
                    </div>
                  ) : null}
                  {mismatch ? (
                    <div className="connection-challenge danger">
                      <Terminal size={18} aria-hidden="true" />
                      <div>
                        <p>{t("connections.hostKeyMismatch")}</p>
                        <code dir="ltr">{mismatch.presented_fingerprint}</code>
                      </div>
                    </div>
                  ) : null}
                  {error ? (
                    <p className="form-error" role="alert">
                      {error}
                    </p>
                  ) : null}
                  {message ? <p className="field-hint">{message}</p> : null}
                  <div className="connection-actions">
                    <Button
                      type="button"
                      onClick={() => void test()}
                      disabled={testing}
                      variant="ghost"
                    >
                      {testing ? <Spinner size={15} /> : <Server size={15} />}
                      {t("connections.test")}
                    </Button>
                    <Button
                      type="button"
                      onClick={() => void scanSsh()}
                      disabled={
                        testing || !form.host.trim() || !form.user.trim()
                      }
                      variant="primary"
                    >
                      <HardDrive size={15} />
                      {t("connections.scan")}
                    </Button>
                  </div>
                  <p className="field-hint">{t("connections.readOnlyHint")}</p>
                </div>
              </section>
            ) : (
              <section
                id="remote-scan-panel-cloud"
                role="tabpanel"
                aria-labelledby="remote-scan-tab-cloud"
                className="connection-section"
              >
                <p className="remote-scan-hint">{t("connections.cloudHint")}</p>
                {cloud.isLoading ? (
                  <LoadingState size={16} label={t("common.loading")} />
                ) : cloud.isError ? (
                  <p className="form-error" role="alert">
                    {errorMessage(cloud.error)}
                  </p>
                ) : cloud.data && !cloud.data.installed ? (
                  <>
                    <div className="cloud-missing">
                      <CloudCog size={22} aria-hidden="true" />
                      <div>
                        <p>{t("connections.rcloneMissing")}</p>
                        <p className="field-hint">
                          {t("connections.rcloneInstallHint")}
                        </p>
                        <code dir="ltr">
                          {navigator.platform.toLowerCase().includes("win")
                            ? "winget install Rclone.Rclone"
                            : navigator.platform.toLowerCase().includes("mac")
                              ? "brew install rclone"
                              : "sudo apt install rclone"}
                        </code>
                        <div className="connection-actions">
                          <Button
                            type="button"
                            onClick={() => void cloud.refetch()}
                            variant="ghost"
                            size="sm"
                          >
                            <RefreshCw size={14} />
                            {t("connections.checkAgain")}
                          </Button>
                          <Button
                            type="button"
                            onClick={() =>
                              void api
                                .openUrl("https://rclone.org/install/")
                                .catch((err) => setError(errorMessage(err)))
                            }
                            variant="ghost"
                            size="sm"
                          >
                            <Globe2 size={14} />
                            {t("connections.rcloneSite")}
                          </Button>
                        </div>
                      </div>
                    </div>
                    {cloud.data?.local_sync.length ? (
                      <LocalSyncList
                        folders={cloud.data.local_sync}
                        onScan={scanLocal}
                      />
                    ) : null}
                  </>
                ) : (
                  <>
                    <div className="cloud-connect-row">
                      {providerButtons.map((provider) => (
                        <Button
                          key={provider.key}
                          type="button"
                          onClick={() => setConnectProvider(provider.key)}
                          variant="ghost"
                          size="sm"
                        >
                          <Cloud size={15} />
                          {t("connections.connectProviderShort", {
                            provider: provider.label,
                          })}
                        </Button>
                      ))}
                    </div>
                    {cloud.data?.error ? (
                      <p className="form-error" role="alert">
                        {cloud.data.error}
                      </p>
                    ) : null}
                    <div className="cloud-remotes">
                      {cloud.data?.remotes.length ? (
                        cloud.data.remotes.map((remote) => (
                          <div className="cloud-remote-row" key={remote.name}>
                            <span
                              className="cloud-remote-mark"
                              aria-hidden="true"
                            >
                              <Cloud size={16} />
                            </span>
                            <span className="cloud-remote-copy">
                              <strong dir="ltr">{remote.name}</strong>
                              <small>
                                {providerLabel(remote.provider)}
                                {remote.description
                                  ? ` · ${remote.description}`
                                  : ""}
                              </small>
                            </span>
                            <Button
                              type="button"
                              onClick={() =>
                                void loadCloudDirs(remote.name, "")
                              }
                              variant="ghost"
                              size="sm"
                            >
                              {t("connections.browse")}
                            </Button>
                            <Button
                              type="button"
                              onClick={() =>
                                void scanCloud(remote.name, "", remote.provider)
                              }
                              variant="primary"
                              size="sm"
                            >
                              {t("connections.scan")}
                            </Button>
                          </div>
                        ))
                      ) : (
                        <p className="muted-copy">
                          {t("connections.noRemotes")}
                        </p>
                      )}
                    </div>
                    {cloud.data?.local_sync.length ? (
                      <LocalSyncList
                        folders={cloud.data.local_sync}
                        onScan={scanLocal}
                      />
                    ) : null}
                  </>
                )}
              </section>
            )}
          </div>

          <RemoteDirDialog
            open={dirOpen}
            onOpenChange={setDirOpen}
            title={
              dirMode === "ssh"
                ? t("connections.browseSshTitle")
                : t("connections.browseCloudTitle")
            }
            path={dirPath}
            entries={dirs}
            loading={dirLoading}
            error={dirError}
            onNavigate={(path) => {
              if (dirMode === "ssh") void loadSshDirs(path);
              else if (dirMode === "cloud" && cloudRemote)
                void loadCloudDirs(cloudRemote, path);
            }}
            onPick={(path) => void pickDir(path)}
          />
          <CloudConnectDialog
            open={Boolean(connectProvider)}
            provider={connectProvider ?? ""}
            onOpenChange={(open) => !open && setConnectProvider(null)}
            onFinished={async (remote) => {
              setConnectProvider(null);
              await cloud.refetch();
              await loadCloudDirs(remote, "");
            }}
          />
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

function LocalSyncList({
  folders,
  onScan,
}: {
  folders: LocalSync[];
  onScan: (path: string) => void;
}) {
  const { t } = useTranslation();
  return (
    <div className="cloud-local">
      <h3>{t("connections.localSync")}</h3>
      <p className="field-hint">{t("connections.localSyncHint")}</p>
      {folders.map((folder) => (
        <div className="cloud-remote-row" key={folder.path}>
          <span className="cloud-remote-mark" aria-hidden="true">
            <HardDrive size={16} />
          </span>
          <span className="cloud-remote-copy">
            <strong dir="ltr">{folder.name}</strong>
            <small>
              {providerLabel(folder.provider) === folder.name
                ? folder.path
                : providerLabel(folder.provider)}
            </small>
          </span>
          <Button
            type="button"
            onClick={() => onScan(folder.path)}
            variant="ghost"
            size="sm"
          >
            {t("connections.scan")}
          </Button>
        </div>
      ))}
    </div>
  );
}
