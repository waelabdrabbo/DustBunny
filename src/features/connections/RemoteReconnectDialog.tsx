import { useEffect, useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import {
  FolderOpen,
  KeyRound,
  Loader2,
  LockKeyhole,
  ShieldAlert,
  X,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { api } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { useAppStore } from "@/lib/store";
import type {
  ScanOrigin,
  SshAuthMethod,
  SshProbeResponse,
  SshTestRequest,
} from "@/lib/types";
import { defaultSshPort } from "@/lib/remote";
import { useRemoteScan } from "./useRemoteScan";
import "./connections.css";

interface FormState {
  host: string;
  port: string;
  user: string;
  root: string;
  method: SshAuthMethod;
  keyPath: string;
  password: string;
  passphrase: string;
}

function fromOrigin(origin: Extract<ScanOrigin, { kind: "ssh" }>): FormState {
  return {
    host: origin.host,
    port: String(origin.port),
    user: origin.user,
    root: origin.root,
    method: origin.auth,
    keyPath: origin.key_path ?? "",
    password: "",
    passphrase: "",
  };
}

function toRequest(form: FormState): SshTestRequest {
  return {
    host: form.host.trim(),
    port: defaultSshPort(form.port),
    user: form.user.trim(),
    root: form.root.trim(),
    method: form.method,
    path: form.method === "key" ? form.keyPath.trim() || undefined : undefined,
    passphrase:
      form.method === "key" ? form.passphrase || undefined : undefined,
    password: form.method === "password" ? form.password : undefined,
  };
}

export default function RemoteReconnectDialog() {
  const { t } = useTranslation();
  const origin = useAppStore((state) => state.reconnectOrigin);
  const close = useAppStore((state) => state.closeReconnect);
  const { start } = useRemoteScan();
  const sshOrigin = origin?.kind === "ssh" ? origin : null;
  const [form, setForm] = useState<FormState | null>(
    sshOrigin ? fromOrigin(sshOrigin) : null,
  );
  const [probe, setProbe] = useState<SshProbeResponse | null>(null);
  const [testing, setTesting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    setForm(sshOrigin ? fromOrigin(sshOrigin) : null);
    setProbe(null);
    setError(null);
  }, [sshOrigin]);

  const update = <K extends keyof FormState>(key: K, value: FormState[K]) => {
    setForm((current) => (current ? { ...current, [key]: value } : current));
    setProbe(null);
    setError(null);
  };

  const test = async (): Promise<SshProbeResponse | null> => {
    if (!form) return null;
    setTesting(true);
    setError(null);
    try {
      const result = await api.sshTest(toRequest(form));
      setProbe(result);
      if (
        result.status === "auth_failed" ||
        result.status === "unreachable" ||
        result.status === "no_sftp"
      ) {
        setError(result.message);
      }
      return result;
    } catch (err) {
      setError(errorMessage(err));
      return null;
    } finally {
      setTesting(false);
    }
  };

  const scan = async () => {
    if (!form) return;
    let current = probe;
    if (!current || current.status !== "ok") current = await test();
    if (!current || current.status !== "ok") return;
    const source = {
      kind: "ssh" as const,
      host: form.host.trim(),
      port: defaultSshPort(form.port),
      user: form.user.trim(),
      root: current.resolved_root,
      method: form.method,
      path:
        form.method === "key" ? form.keyPath.trim() || undefined : undefined,
      passphrase:
        form.method === "key" ? form.passphrase || undefined : undefined,
      password: form.method === "password" ? form.password : undefined,
    };
    const summary = await start(source);
    if (summary) close();
  };

  const challenge = probe?.status === "host_key_unknown" ? probe : null;
  const mismatch = probe?.status === "host_key_mismatch" ? probe : null;

  return (
    <Dialog.Root
      open={Boolean(sshOrigin)}
      onOpenChange={(open) => !open && close()}
    >
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content
          className="dialog-content reconnect-dialog"
          aria-describedby="reconnect-desc"
        >
          <div className="dialog-head">
            <div>
              <Dialog.Title className="dialog-title">
                {t("connections.reconnectTitle")}
              </Dialog.Title>
              <Dialog.Description id="reconnect-desc" className="dialog-desc">
                {t("connections.reconnectHint")}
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
          {form ? (
            <div className="connection-form">
              <div className="field-row">
                <label className="field-group">
                  <span className="field-label">{t("connections.host")}</span>
                  <input
                    className="field"
                    dir="ltr"
                    value={form.host}
                    onChange={(event) => update("host", event.target.value)}
                  />
                </label>
                <label className="field-group narrow-field">
                  <span className="field-label">{t("connections.port")}</span>
                  <input
                    className="field"
                    dir="ltr"
                    inputMode="numeric"
                    value={form.port}
                    onChange={(event) => update("port", event.target.value)}
                  />
                </label>
              </div>
              <label className="field-group">
                <span className="field-label">{t("connections.user")}</span>
                <input
                  className="field"
                  dir="ltr"
                  value={form.user}
                  onChange={(event) => update("user", event.target.value)}
                />
              </label>
              <label className="field-group">
                <span className="field-label">{t("connections.auth")}</span>
                <select
                  className="field"
                  value={form.method}
                  onChange={(event) =>
                    update("method", event.target.value as SshAuthMethod)
                  }
                >
                  <option value="agent">{t("connections.authAgent")}</option>
                  <option value="key">{t("connections.authKey")}</option>
                  <option value="password">
                    {t("connections.authPassword")}
                  </option>
                </select>
              </label>
              <label className="field-group">
                <span className="field-label">{t("connections.folder")}</span>
                <input
                  className="field"
                  dir="ltr"
                  value={form.root}
                  onChange={(event) => update("root", event.target.value)}
                />
              </label>
              {form.method === "password" ? (
                <label className="field-group">
                  <span className="field-label">
                    {t("connections.password")}
                  </span>
                  <input
                    className="field"
                    dir="ltr"
                    type="password"
                    autoComplete="current-password"
                    value={form.password}
                    onChange={(event) => update("password", event.target.value)}
                  />
                </label>
              ) : null}
              {form.method === "key" ? (
                <>
                  <label className="field-group">
                    <span className="field-label">
                      {t("connections.keyPath")}
                    </span>
                    <div className="field-with-action">
                      <input
                        className="field"
                        dir="ltr"
                        placeholder="~/.ssh/id_ed25519"
                        value={form.keyPath}
                        onChange={(event) =>
                          update("keyPath", event.target.value)
                        }
                      />
                      <button
                        type="button"
                        className="button ghost small"
                        onClick={async () => {
                          const path = await api.pickFile(
                            t("connections.chooseKey"),
                          );
                          if (path) update("keyPath", path);
                        }}
                      >
                        <FolderOpen size={15} />
                        {t("connections.chooseKey")}
                      </button>
                    </div>
                  </label>
                  <label className="field-group">
                    <span className="field-label">
                      {t("connections.passphrase")}
                    </span>
                    <input
                      className="field"
                      dir="ltr"
                      type="password"
                      value={form.passphrase}
                      onChange={(event) =>
                        update("passphrase", event.target.value)
                      }
                    />
                  </label>
                  {probe?.status === "passphrase_required" ? (
                    <p className="field-hint">
                      {t("connections.passphraseRequired")}
                    </p>
                  ) : null}
                </>
              ) : null}
              {challenge ? (
                <div className="connection-challenge">
                  <ShieldAlert size={18} />
                  <div>
                    <p>{t("connections.hostKeyUnknown")}</p>
                    <code dir="ltr">{challenge.fingerprint}</code>
                    <button
                      type="button"
                      className="button ghost small"
                      onClick={async () => {
                        try {
                          await api.sshTrust(challenge.token);
                          await test();
                        } catch (err) {
                          setError(errorMessage(err));
                        }
                      }}
                    >
                      {t("connections.trustHost")}
                    </button>
                  </div>
                </div>
              ) : null}
              {mismatch ? (
                <div className="connection-challenge danger">
                  <ShieldAlert size={18} />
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
            </div>
          ) : null}
          <div className="dialog-actions">
            <button
              type="button"
              className="button ghost"
              onClick={() => void test()}
              disabled={testing}
            >
              {testing ? (
                <Loader2 size={15} className="spin" />
              ) : (
                <KeyRound size={15} />
              )}
              {t("connections.test")}
            </button>
            <button
              type="button"
              className="button primary"
              onClick={() => void scan()}
              disabled={!form || testing}
            >
              <LockKeyhole size={15} />
              {t("connections.scan")}
            </button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
