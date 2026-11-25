import { useEffect, useRef, useState } from "react";
import { XIcon } from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { useAppStore, type Toast } from "@/lib/store";
import { useReducedMotion } from "@/lib/useReducedMotion";
import { cn } from "@/lib/format";

import IconButton from "@/components/IconButton";
import TextButton from "@/components/TextButton";

type RenderedToast = Toast & { leaving: boolean };

const EXIT_MS = 220;

export default function ToastViewport() {
  const { t } = useTranslation();
  const toasts = useAppStore((state) => state.toasts);
  const dismiss = useAppStore((state) => state.dismissToast);
  const pause = useAppStore((state) => state.pauseToast);
  const resume = useAppStore((state) => state.resumeToast);
  const reduced = useReducedMotion();
  const [rendered, setRendered] = useState<RenderedToast[]>(() =>
    toasts.map((toast) => ({ ...toast, leaving: false })),
  );
  const timers = useRef(new Map<number, number>());

  useEffect(() => {
    setRendered((current) => {
      const active = new Map(toasts.map((toast) => [toast.id, toast]));
      const seen = new Set<number>();
      const next = current.map((item) => {
        seen.add(item.id);
        const toast = active.get(item.id);
        return toast
          ? { ...toast, leaving: false }
          : { ...item, leaving: true };
      });
      for (const toast of toasts) {
        if (!seen.has(toast.id)) next.push({ ...toast, leaving: false });
      }
      return next;
    });
  }, [toasts]);

  useEffect(() => {
    for (const item of rendered) {
      if (!item.leaving || timers.current.has(item.id)) continue;
      if (reduced) {
        setRendered((current) =>
          current.filter((toast) => toast.id !== item.id),
        );
        continue;
      }
      const timer = window.setTimeout(() => {
        timers.current.delete(item.id);
        setRendered((current) =>
          current.filter((toast) => toast.id !== item.id),
        );
      }, EXIT_MS);
      timers.current.set(item.id, timer);
    }
  }, [rendered, reduced]);

  useEffect(() => {
    const pending = timers.current;
    return () => {
      for (const timer of pending.values()) window.clearTimeout(timer);
      pending.clear();
    };
  }, []);

  if (rendered.length === 0) return null;

  const assertive = rendered.some((toast) => toast.tone === "danger");

  return (
    <div
      className="toast-viewport"
      role="region"
      aria-live={assertive ? "assertive" : "polite"}
    >
      {rendered.map((toast) => (
        <div
          key={toast.id}
          className={cn("toast-slot", toast.leaving && "is-leaving")}
          aria-hidden={toast.leaving || undefined}
          inert={toast.leaving || undefined}
        >
          <div
            className={cn("toast", `toast-${toast.tone}`)}
            role={toast.tone === "danger" ? "alert" : undefined}
            onMouseEnter={() => pause(toast.id)}
            onMouseLeave={() => resume(toast.id)}
            onFocusCapture={() => pause(toast.id)}
            onBlurCapture={(event) => {
              if (event.currentTarget.contains(event.relatedTarget as Node)) {
                return;
              }
              resume(toast.id);
            }}
          >
            <div className="toast-copy">
              <strong>{toast.title}</strong>
              {toast.message ? <span>{toast.message}</span> : null}
            </div>
            {toast.action ? (
              <TextButton
                type="button"
                className="toast-action"
                onClick={() => {
                  toast.action?.onClick();
                  dismiss(toast.id);
                }}
              >
                {toast.action.label}
              </TextButton>
            ) : null}
            <IconButton
              type="button"
              size="sm"
              onClick={() => dismiss(toast.id)}
              label={t("common.dismiss")}
            >
              <XIcon size={14} />
            </IconButton>
          </div>
        </div>
      ))}
    </div>
  );
}
