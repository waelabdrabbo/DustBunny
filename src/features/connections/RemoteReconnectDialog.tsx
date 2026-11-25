import { useEffect, useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import {
  FolderOpenIcon,
  KeyIcon,
  LockKeyIcon,
  ShieldWarningIcon,
} from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { useReturnFocus } from "@/lib/useReturnFocus";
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
import TextField from "@/components/TextField";
import Select from "@/components/Select";
import Spinner from "@/components/Spinner";
import DialogHeader from "@/components/DialogHeader";
import DialogCloseButton from "@/components/DialogCloseButton";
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
  const returnFocus = useReturnFocus();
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
          {...returnFocus}
        >
          <DialogHeader
            title={t("connections.reconnectTitle")}
            description={t("connections.reconnectHint")}
            actions={<DialogCloseButton />}
          />
          {form ? (
            <div className="connection-form dialog-body">
              <div className="field-row">
                <TextField
                  label={t("connections.host")}
                  dir="ltr"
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
                    { value: "password", label: t("connections.authPassword") },
                  ]}
                  aria-label={t("connections.auth")}
                />
              </FormField>
              <TextField
                label={t("connections.folder")}
                dir="ltr"
                value={form.root}
                onChange={(event) => update("root", event.target.value)}
              />
              {form.method === "password" ? (
                <TextField
                  label={t("connections.password")}
                  dir="ltr"
                  type="password"
                  autoComplete="current-password"
                  value={form.password}
                  onChange={(event) => update("password", event.target.value)}
                />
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
                        <FolderOpenIcon size={15} />
                        {t("connections.chooseKey")}
                      </Button>
                    </div>
                  </FormField>
                  <TextField
                    label={t("connections.passphrase")}
                    dir="ltr"
                    type="password"
                    value={form.passphrase}
                    onChange={(event) =>
                      update("passphrase", event.target.value)
                    }
                  />
                  {probe?.status === "passphrase_required" ? (
                    <p className="field-hint">
                      {t("connections.passphraseRequired")}
                    </p>
                  ) : null}
                </>
              ) : null}
              {challenge ? (
                <div className="connection-challenge">
                  <ShieldWarningIcon size={18} />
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
                  <ShieldWarningIcon size={18} />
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
            <Dialog.Close asChild>
              <Button type="button" variant="ghost">
                {t("common.cancel")}
              </Button>
            </Dialog.Close>
            <Button
              type="button"
              onClick={() => void test()}
              disabled={testing}
              variant="ghost"
            >
              {testing ? <Spinner size={15} /> : <KeyIcon size={15} />}
              {t("connections.test")}
            </Button>
            <Button
              type="button"
              onClick={() => void scan()}
              disabled={!form || testing}
              variant="primary"
            >
              <LockKeyIcon size={15} />
              {t("connections.scan")}
            </Button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
