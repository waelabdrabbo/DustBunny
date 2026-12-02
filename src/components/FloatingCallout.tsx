import { CheckCircleIcon } from "@phosphor-icons/react";
import { useEffect, useId, useState, useSyncExternalStore } from "react";
import { createPortal } from "react-dom";
import { holdHandlers, type FeedbackItem } from "@/lib/feedback";
import { cn } from "@/lib/format";
import { usePresence } from "@/lib/usePresence";
import TextButton from "./TextButton";

export type CalloutAnchor = "previous" | "parent";
export type CalloutPlacement = "start" | "center" | "end";

interface Props {
  feedback: FeedbackItem | null;
  anchor?: CalloutAnchor;
  placement?: CalloutPlacement;
  scope?: "parent" | "anchor";
  onDismiss?: () => void;
}

const EXIT_MS = 190;

let seq = 0;
const activeToasts = new Map<string, number>();
const listeners = new Set<() => void>();
let activeOwner: string | null = null;

function recomputeOwner() {
  let winner: string | null = null;
  let highest = -1;
  for (const [owner, order] of activeToasts) {
    if (order > highest) {
      highest = order;
      winner = owner;
    }
  }
  if (winner === activeOwner) return;
  activeOwner = winner;
  for (const listener of listeners) listener();
}

function registerToast(owner: string) {
  activeToasts.set(owner, ++seq);
  recomputeOwner();
}

function unregisterToast(owner: string) {
  if (!activeToasts.delete(owner)) return;
  recomputeOwner();
}

function subscribeToast(listener: () => void) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

function getActiveOwner() {
  return activeOwner;
}

/**
 * Global bottom-center dark pill for transient success confirmations.
 * Only the most recent confirmation stays visible, and exit plays a slide-down
 * animation before unmounting.
 */
export default function FloatingCallout({ feedback, onDismiss }: Props) {
  const owner = useId();
  const [dismissedId, setDismissedId] = useState<number | null>(null);
  const [retained, setRetained] = useState<FeedbackItem | null>(feedback);
  const currentOwner = useSyncExternalStore(subscribeToast, getActiveOwner);

  const feedbackId = feedback?.id ?? null;
  const active = feedback !== null && dismissedId !== feedback.id;

  useEffect(() => {
    if (!active || !feedback) {
      unregisterToast(owner);
      return;
    }
    setRetained(feedback);
    registerToast(owner);
    return () => unregisterToast(owner);
  }, [active, feedback, feedbackId, owner]);

  const open = active && (currentOwner === null || currentOwner === owner);
  const { present, leaving } = usePresence(open, EXIT_MS);
  const closing = !open && (present || leaving);
  const shown = open ? feedback : closing ? retained : null;

  useEffect(() => {
    if (!open || !feedback) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      setDismissedId(feedback.id);
      onDismiss?.();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [open, feedback, onDismiss]);

  if (!present || !shown) return null;

  return createPortal(
    <div className="toast-viewport">
      <div
        key={shown.id}
        className={cn("floating-callout", closing && "is-leaving")}
        role="status"
        aria-live="polite"
        data-state={closing ? "closed" : "open"}
        {...holdHandlers(open ? shown : null)}
      >
        <CheckCircleIcon
          size={15}
          weight="fill"
          aria-hidden="true"
          className="floating-callout-icon"
        />
        <span className="floating-callout-text">
          {shown.title ? <strong>{shown.title}</strong> : null}
          {shown.title && shown.message ? " " : null}
          {shown.message ? <span>{shown.message}</span> : null}
        </span>
        {shown.action ? (
          <TextButton
            type="button"
            className="floating-callout-action"
            onClick={shown.action.onClick}
          >
            {shown.action.label}
          </TextButton>
        ) : null}
      </div>
    </div>,
    document.body,
  );
}
