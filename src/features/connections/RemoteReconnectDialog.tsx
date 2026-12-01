import { useEffect, useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { FolderOpenIcon, ShieldWarningIcon } from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { api } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { useAppStore } from "@/lib/store";
import { useHeldValue } from "@/lib/useHeldValue";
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
import IconButton from "@/components/IconButton";
import FormField from "@/components/FormField";
import TextField from "@/components/TextField";
import Select from "@/components/Select";
import DialogShell from "@/components/DialogShell";
import { useFeedbackState } from "@/lib/feedback";
import DialogActions from "@/components/DialogActions";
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
  const feedback = useFeedbackState();
  const { start, starting } = useRemoteScan(feedback);
  const sshOrigin = origin?.kind === "ssh" ? origin : null;
  const [form, setForm] = useState<FormState | null>(
    sshOrigin ? fromOrigin(sshOrigin) : null,
  );
  const shownForm = useHeldValue(Boolean(sshOrigin), form);
  const [probe, setProbe] = useState<SshProbeResponse | null>(null);
  const [testing, setTesting] = useState(false);
  const [message, setMessage] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    setForm(sshOrigin ? fromOrigin(sshOrigin) : null);
    setProbe(null);
    setMessage(null);
    setError(null);
  }, [sshOrigin]);

  const update = <K extends keyof FormState>(key: K, value: FormState[K]) => {
    setForm((current) => (current ? { ...current, [key]: value } : current));
    setProbe(null);
    setMessage(null);
    setError(null);
  };

  const test = async (): Promise<SshProbeResponse | null> => {
    if (!form) return null;
    setTesting(true);
    setError(null);
    setMessage(null);
    try {
      const result = await api.sshTest(toRequest(form));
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
      <DialogShell
        title={t("connections.reconnectTitle")}
        description={t("connections.reconnectHint")}
        className="reconnect-dialog"
        feedback={feedback}
      >
        {shownForm ? (
          <form
            id="remote-reconnect-form"
            className="connection-form dialog-body"
            onSubmit={(event) => {
              event.preventDefault();
              void scan();
            }}
          >
            <div className="field-row">
              <TextField
                label={t("connections.host")}
                dir="ltr"
                value={shownForm.host}
                onChange={(event) => update("host", event.target.value)}
              />
              <TextField
                fieldClassName="narrow-field"
                label={t("connections.port")}
                numeric
                value={shownForm.port}
                onChange={(event) => update("port", event.target.value)}
              />
            </div>
            <TextField
              label={t("connections.user")}
              dir="ltr"
              value={shownForm.user}
              onChange={(event) => update("user", event.target.value)}
            />
            <FormField label={t("connections.auth")}>
              <Select
                value={shownForm.method}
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
              value={shownForm.root}
              onChange={(event) => update("root", event.target.value)}
            />
            {shownForm.method === "password" ? (
              <TextField
                label={t("connections.password")}
                dir="ltr"
                type="password"
                autoComplete="current-password"
                value={shownForm.password}
                onChange={(event) => update("password", event.target.value)}
              />
            ) : null}
            {shownForm.method === "key" ? (
              <>
                <TextField
                  label={t("connections.keyPath")}
                  dir="ltr"
                  placeholder="~/.ssh/id_ed25519"
                  value={shownForm.keyPath}
                  onChange={(event) => update("keyPath", event.target.value)}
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
                  value={shownForm.passphrase}
                  onChange={(event) => update("passphrase", event.target.value)}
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
            {message ? <p className="field-hint">{message}</p> : null}
            <p className="field-hint">{t("connections.readOnlyHint")}</p>
          </form>
        ) : null}
        <DialogActions>
          <Dialog.Close asChild>
            <Button
              type="button"
              variant="ghost"
              disabled={testing || starting}
            >
              {t("common.cancel")}
            </Button>
          </Dialog.Close>
          <Button
            type="button"
            onClick={() => void test()}
            loading={testing}
            disabled={
              !form ||
              testing ||
              starting ||
              !form.host.trim() ||
              !form.user.trim()
            }
          >
            {t("connections.test")}
          </Button>
          <Button
            type="submit"
            form="remote-reconnect-form"
            loading={starting}
            disabled={
              !form ||
              testing ||
              starting ||
              !form.host.trim() ||
              !form.user.trim()
            }
            variant="primary"
          >
            {t("connections.scan")}
          </Button>
        </DialogActions>
      </DialogShell>
    </Dialog.Root>
  );
}
