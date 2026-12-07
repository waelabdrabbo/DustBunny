import { useEffect, useRef, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import * as Dialog from "@radix-ui/react-dialog";
import {
  ArrowsClockwiseIcon,
  CheckIcon,
  CloudIcon,
  CopyIcon,
  FolderOpenIcon,
  HardDriveIcon,
  HardDrivesIcon,
  TerminalWindowIcon,
} from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router-dom";
import { api, isTauri } from "@/lib/api";
import { copyText } from "@/lib/clipboard";
import { errorMessage } from "@/lib/errors";
import { useFeedbackState } from "@/lib/feedback";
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

import BrandIllustration from "@/components/BrandIllustration";
import Button from "@/components/Button";
import FormField from "@/components/FormField";
import TextField from "@/components/TextField";
import Select from "@/components/Select";
import Tabs from "@/components/Tabs";
import IconButton from "@/components/IconButton";
import DialogCloseButton from "@/components/DialogCloseButton";
import LoadingState from "@/components/LoadingState";
import DialogShell from "@/components/DialogShell";
import RowMark from "@/components/RowMark";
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

const installCommand = navigator.platform.toLowerCase().includes("win")
  ? "winget install Rclone.Rclone"
  : navigator.platform.toLowerCase().includes("mac")
    ? "brew install rclone"
    : "sudo apt install rclone";

export default function RemoteScanDialog({
  open,
  onOpenChange,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const feedback = useFeedbackState();
  const { start, starting } = useRemoteScan(feedback);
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
  // Only the newest folder request may fill the listing: a slow answer for a
  // folder the user already left must not replace the one they are looking at.
  const dirRequest = useRef(0);
  const [cloudRemote, setCloudRemote] = useState<{
    name: string;
    provider?: string | null;
  } | null>(null);
  const [connectProvider, setConnectProvider] = useState<string | null>(null);
  const [commandCopied, setCommandCopied] = useState(false);
  const clearFeedback = feedback.clear;

  useEffect(() => {
    if (!commandCopied) return;
    const timer = window.setTimeout(() => setCommandCopied(false), 1800);
    return () => window.clearTimeout(timer);
  }, [commandCopied]);

  const copyInstallCommand = async () => {
    if (!(await copyText(installCommand))) return;
    setCommandCopied(true);
  };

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
    if (summary) handleOpenChange(false);
  };

  const scanCloud = async (
    remote: string,
    path: string,
    provider?: string | null,
  ) => {
    const summary = await start({ kind: "cloud", remote, path, provider });
    if (summary) handleOpenChange(false);
  };

  const loadSshDirs = async (path: string) => {
    const request = ++dirRequest.current;
    setDirMode("ssh");
    setDirOpen(true);
    setDirLoading(true);
    setDirError(null);
    try {
      const response = await api.sshDirs(sshRequest(form), path);
      if (dirRequest.current !== request) return;
      setDirPath(response.path);
      setDirs(response.dirs);
    } catch (err) {
      if (dirRequest.current !== request) return;
      setDirError(errorMessage(err));
    } finally {
      if (dirRequest.current === request) setDirLoading(false);
    }
  };

  const loadCloudDirs = async (
    remote: string,
    path: string,
    provider?: string | null,
  ) => {
    const request = ++dirRequest.current;
    setDirMode("cloud");
    setCloudRemote({ name: remote, provider });
    setDirOpen(true);
    setDirLoading(true);
    setDirError(null);
    try {
      const response = await api.cloudBrowse(remote, path);
      if (dirRequest.current !== request) return;
      setDirPath(path);
      setDirs(response);
    } catch (err) {
      if (dirRequest.current !== request) return;
      setDirError(errorMessage(err));
    } finally {
      if (dirRequest.current === request) setDirLoading(false);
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
      await scanCloud(cloudRemote.name, path, cloudRemote.provider);
    }
  };

  const scanLocal = async (path: string) => {
    try {
      const summary = await api.startScan({ roots: [path], save: true });
      if (summary) {
        handleOpenChange(false);
        navigate(`/scan/${summary.id}`);
      }
    } catch (err) {
      setError(errorMessage(err));
    }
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
    clearFeedback();
  }, [clearFeedback, open]);

  const handleOpenChange = (next: boolean) => {
    if (!next && connectProvider) {
      void api
        .cloudConnectCancel()
        .catch((error) => console.warn("cloud connect cancel failed", error));
    }
    if (!next) feedback.clear();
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
      <DialogShell
        title={t("connections.title")}
        headerActions={
          <div className="remote-scan-head-actions">
            {mode === "cloud" && cloud.data?.installed !== false ? (
              <IconButton
                size="sm"
                label={t("connections.checkAgain")}
                onClick={() => void cloud.refetch()}
              >
                <ArrowsClockwiseIcon />
              </IconButton>
            ) : null}
            <DialogCloseButton />
          </div>
        }
        className="remote-scan-dialog"
        feedback={feedback}
      >
        <Tabs
          className="remote-scan-tabs"
          items={[
            {
              value: "ssh",
              label: t("connections.sshTitle"),
              icon: <HardDrivesIcon size={15} aria-hidden="true" />,
            },
            {
              value: "cloud",
              label: t("connections.cloudTitle"),
              icon: <CloudIcon size={15} aria-hidden="true" />,
            },
          ]}
          value={mode}
          onChange={(value) => setMode(value as "ssh" | "cloud")}
          label={t("connections.title")}
          idPrefix="remote-scan-tab"
          controlsId={(value) => `remote-scan-panel-${value}`}
        />
        <div className="remote-scan-body dialog-body">
          {mode === "ssh" ? (
            <section
              id="remote-scan-panel-ssh"
              role="tabpanel"
              aria-labelledby="remote-scan-tab-ssh"
              className="connection-section"
            >
              <p className="remote-scan-hint">{t("connections.sshHint")}</p>
              <form
                className="connection-form"
                onSubmit={(event) => {
                  event.preventDefault();
                  void scanSsh();
                }}
              >
                <div className="field-row">
                  <TextField
                    label={t("connections.host")}
                    dir="ltr"
                    autoComplete="off"
                    placeholder="server.example.com"
                    value={form.host}
                    onChange={(event) => update("host", event.target.value)}
                  />
                  <TextField
                    fieldClassName="narrow-field"
                    label={t("connections.port")}
                    numeric
                    value={form.port}
                    onChange={(event) => update("port", event.target.value)}
                  />
                </div>
                <TextField
                  label={t("connections.user")}
                  dir="ltr"
                  autoComplete="username"
                  value={form.user}
                  onChange={(event) => update("user", event.target.value)}
                />
                <FormField label={t("connections.auth")}>
                  <Select
                    value={form.method}
                    onValueChange={(value) =>
                      update("method", value as SshAuthMethod)
                    }
                    options={[
                      { value: "agent", label: t("connections.authAgent") },
                      { value: "key", label: t("connections.authKey") },
                      {
                        value: "password",
                        label: t("connections.authPassword"),
                      },
                    ]}
                    aria-label={t("connections.auth")}
                  />
                </FormField>
                {form.method === "key" ? (
                  <>
                    <TextField
                      label={t("connections.keyPath")}
                      dir="ltr"
                      value={form.keyPath}
                      placeholder="~/.ssh/id_ed25519"
                      onChange={(event) =>
                        update("keyPath", event.target.value)
                      }
                      action={
                        <IconButton
                          type="button"
                          size="sm"
                          label={t("connections.chooseKey")}
                          onClick={async () => {
                            const path = await api.pickFile(
                              t("connections.chooseKey"),
                            );
                            if (path) update("keyPath", path);
                          }}
                        >
                          <FolderOpenIcon />
                        </IconButton>
                      }
                    />
                    <TextField
                      label={t("connections.passphrase")}
                      dir="ltr"
                      type="password"
                      autoComplete="current-password"
                      value={form.passphrase}
                      onChange={(event) =>
                        update("passphrase", event.target.value)
                      }
                    />
                  </>
                ) : null}
                {form.method === "password" ? (
                  <TextField
                    label={t("connections.password")}
                    hint={t("connections.passwordHint")}
                    dir="ltr"
                    type="password"
                    autoComplete="current-password"
                    value={form.password}
                    onChange={(event) => update("password", event.target.value)}
                  />
                ) : null}
                <TextField
                  label={t("connections.folder")}
                  dir="ltr"
                  placeholder={t("connections.folderPlaceholder")}
                  value={form.root}
                  onChange={(event) => update("root", event.target.value)}
                  action={
                    <IconButton
                      type="button"
                      size="sm"
                      label={t("connections.browse")}
                      onClick={() => void browseSsh()}
                    >
                      <FolderOpenIcon />
                    </IconButton>
                  }
                />
                {challenge ? (
                  <div className="connection-challenge">
                    <TerminalWindowIcon size={18} aria-hidden="true" />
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
                    <TerminalWindowIcon size={18} aria-hidden="true" />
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
                    loading={testing}
                    disabled={
                      testing ||
                      starting ||
                      !form.host.trim() ||
                      !form.user.trim()
                    }
                    onClick={() => void test()}
                  >
                    {t("connections.test")}
                  </Button>
                  <Button
                    type="submit"
                    loading={starting}
                    disabled={
                      testing ||
                      starting ||
                      !form.host.trim() ||
                      !form.user.trim()
                    }
                    variant="primary"
                  >
                    {t("connections.scan")}
                  </Button>
                </div>
                <p className="field-hint">{t("connections.readOnlyHint")}</p>
              </form>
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
                <LoadingState rows={3} label={t("common.loading")} />
              ) : cloud.isError ? (
                <p className="form-error" role="alert">
                  {errorMessage(cloud.error)}
                </p>
              ) : cloud.data && !cloud.data.installed ? (
                <>
                  <div className="cloud-missing">
                    <BrandIllustration
                      kind="cloud-missing"
                      className="cloud-missing-illustration"
                    />
                    <div className="cloud-missing-copy">
                      <p className="cloud-missing-title">
                        {t("connections.rcloneMissing")}
                      </p>
                      <p className="field-hint">
                        {t("connections.rcloneInstallHint")}
                      </p>
                      <div className="cloud-missing-command">
                        <code dir="ltr">{installCommand}</code>
                        <IconButton
                          label={t("connections.copyInstallCommand")}
                          size="sm"
                          onClick={() => void copyInstallCommand()}
                        >
                          {commandCopied ? <CheckIcon /> : <CopyIcon />}
                        </IconButton>
                      </div>
                    </div>
                    <div className="cloud-missing-actions">
                      <Button
                        type="button"
                        size="sm"
                        variant="ghost"
                        onClick={() => void cloud.refetch()}
                      >
                        {t("connections.checkAgain")}
                      </Button>
                      <Button
                        type="button"
                        size="sm"
                        variant="ghost"
                        onClick={() =>
                          void api
                            .openUrl("https://rclone.org/install/")
                            .catch((err) => setError(errorMessage(err)))
                        }
                      >
                        {t("connections.rcloneGuide")}
                      </Button>
                    </div>
                  </div>
                  {cloud.data?.local_sync.length ? (
                    <LocalSyncList
                      folders={cloud.data.local_sync}
                      onScan={scanLocal}
                    />
                  ) : null}
                  <p className="field-hint">{t("connections.readOnlyHint")}</p>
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
                        {t("connections.connectProvider", {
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
                          <RowMark className="cloud-remote-mark">
                            <CloudIcon size={16} />
                          </RowMark>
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
                              void loadCloudDirs(
                                remote.name,
                                "",
                                remote.provider,
                              )
                            }
                            variant="ghost"
                            size="sm"
                            disabled={starting}
                          >
                            {t("connections.browse")}
                          </Button>
                          <Button
                            type="button"
                            onClick={() =>
                              void scanCloud(remote.name, "", remote.provider)
                            }
                            variant="default"
                            size="sm"
                            disabled={starting}
                          >
                            {t("connections.scan")}
                          </Button>
                        </div>
                      ))
                    ) : (
                      <p className="muted-copy">{t("connections.noRemotes")}</p>
                    )}
                  </div>
                  {cloud.data?.local_sync.length ? (
                    <LocalSyncList
                      folders={cloud.data.local_sync}
                      onScan={scanLocal}
                    />
                  ) : null}
                  <p className="field-hint">{t("connections.readOnlyHint")}</p>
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
              void loadCloudDirs(cloudRemote.name, path, cloudRemote.provider);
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
      </DialogShell>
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
      <div className="cloud-remotes">
        {folders.map((folder) => (
          <div className="cloud-remote-row" key={folder.path}>
            <RowMark className="cloud-remote-mark">
              <HardDriveIcon size={16} />
            </RowMark>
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
    </div>
  );
}
