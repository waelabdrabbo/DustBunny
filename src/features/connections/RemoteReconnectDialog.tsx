import { useEffect, useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import {
  FolderOpen,
  KeyRound,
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

import Button from "@/components/Button";
import FormField from "@/components/FormField";
import IconButton from "@/components/IconButton";
import Spinner from "@/components/Spinner";
import DialogHeader from "@/components/DialogHeader";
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
          <DialogHeader
            title={t("connections.reconnectTitle")}
            description={t("connections.reconnectHint")}
            descriptionId="reconnect-desc"
            actions={
              <Dialog.Close asChild>
                <IconButton label={t("common.close")}>
                  <X size={18} />
                </IconButton>
              </Dialog.Close>
            }
          />
          {form ? (
            <div className="connection-form">
              <div className="field-row">
                <FormField label={t("connections.host")}>
                  <input
                    className="field"
                    dir="ltr"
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
                  <option value="agent">{t("connections.authAgent")}</option>
                  <option value="key">{t("connections.authKey")}</option>
                  <option value="password">
                    {t("connections.authPassword")}
                  </option>
                </select>
              </FormField>
              <FormField label={t("connections.folder")}>
                <input
                  className="field"
                  dir="ltr"
                  value={form.root}
                  onChange={(event) => update("root", event.target.value)}
                />
              </FormField>
              {form.method === "password" ? (
                <FormField label={t("connections.password")}>
                  <input
                    className="field"
                    dir="ltr"
                    type="password"
                    autoComplete="current-password"
                    value={form.password}
                    onChange={(event) => update("password", event.target.value)}
                  />
                </FormField>
              ) : null}
              {form.method === "key" ? (
                <>
                  <FormField label={t("connections.keyPath")}>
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
                  <FormField label={t("connections.passphrase")}>
                    <input
                      className="field"
                      dir="ltr"
                      type="password"
                      value={form.passphrase}
                      onChange={(event) =>
                        update("passphrase", event.target.value)
                      }
                    />
                  </FormField>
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
            <Button
              type="button"
              onClick={() => void test()}
              disabled={testing}
              variant="ghost"
            >
              {testing ? <Spinner size={15} /> : <KeyRound size={15} />}
              {t("connections.test")}
            </Button>
            <Button
              type="button"
              onClick={() => void scan()}
              disabled={!form || testing}
              variant="primary"
            >
              <LockKeyhole size={15} />
              {t("connections.scan")}
            </Button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
