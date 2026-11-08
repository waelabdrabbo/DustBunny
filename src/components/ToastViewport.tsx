import { X } from "lucide-react";
import { useTranslation } from "react-i18next";
import { useAppStore } from "@/lib/store";
import { cn } from "@/lib/format";

import IconButton from "@/components/IconButton";
export default function ToastViewport() {
  const { t } = useTranslation();
  const toasts = useAppStore((state) => state.toasts);
  const dismiss = useAppStore((state) => state.dismissToast);
  if (toasts.length === 0) return null;
  return (
    <div className="toast-viewport" role="region" aria-live="polite">
      {toasts.map((toast) => (
        <div key={toast.id} className={cn("toast", `toast-${toast.tone}`)}>
          <div className="toast-copy">
            <strong>{toast.title}</strong>
            {toast.message ? <span>{toast.message}</span> : null}
          </div>
          <IconButton
            type="button"
            size="sm"
            onClick={() => dismiss(toast.id)}
            label={t("common.dismiss")}
          >
            <X size={14} />
          </IconButton>
        </div>
      ))}
    </div>
  );
}
