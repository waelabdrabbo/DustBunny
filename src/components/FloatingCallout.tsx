import * as Popover from "@radix-ui/react-popover";
import { CheckCircleIcon } from "@phosphor-icons/react";
import { useLayoutEffect, useRef, useState } from "react";
import { holdHandlers, type FeedbackItem } from "@/lib/feedback";
import TextButton from "./TextButton";

export type CalloutAnchor = "previous" | "parent";
export type CalloutPlacement = "start" | "center" | "end";

interface Props {
  feedback: FeedbackItem;
  /**
   * What the callout points at when the pressed control is gone: the element
   * before the slot (a control or a row), or the slot's container.
   */
  anchor?: CalloutAnchor;
  /** The edge of that fallback anchor the callout lines up with. */
  placement?: CalloutPlacement;
  /**
   * `parent` for a section, where the callout points at the pressed control
   * when it sits there; `anchor` for a row, where it floats beside the row
   * on its starting side, or below it when that side has no room.
   */
  scope?: "parent" | "anchor";
  onDismiss?: () => void;
}

const ROW_START = 48;
const SIDE_GAP = 12;
const EDGE = 8;

function fallbackElement(mark: HTMLElement, anchor: CalloutAnchor) {
  if (anchor === "previous") {
    return mark.previousElementSibling ?? mark.parentElement;
  }
  return mark.parentElement;
}

/**
 * A confirmation that floats beside the control that caused it, or beside its
 * row or section when that control is gone, without moving anything around
 * it. Inside a dialog it stays in that dialog's layer, where its action
 * remains reachable.
 */
export default function FloatingCallout({
  feedback,
  anchor = "previous",
  placement = "start",
  scope = "parent",
  onDismiss,
}: Props) {
  const markRef = useRef<HTMLSpanElement>(null);
  const [content, setContent] = useState<HTMLDivElement | null>(null);
  const targetRef = useRef<Element | null>(null);
  const rowStartRef = useRef(false);
  const [host, setHost] = useState<HTMLElement | null>(null);
  const [fromOrigin, setFromOrigin] = useState(false);
  const [beside, setBeside] = useState(false);
  const [rtl, setRtl] = useState(false);
  const [hiddenId, setHiddenId] = useState<number | null>(null);
  const isRow = scope === "anchor";

  const virtualRef = useRef({
    getBoundingClientRect: () => {
      const target = targetRef.current;
      if (!target) return new DOMRect();
      const rect = target.getBoundingClientRect();
      if (!rowStartRef.current) return rect;
      const width = Math.min(ROW_START, rect.width);
      const x =
        getComputedStyle(target).direction === "rtl"
          ? rect.right - width
          : rect.left;
      return new DOMRect(x, rect.top, width, rect.height);
    },
  });

  useLayoutEffect(() => {
    const mark = markRef.current;
    if (!mark) return;
    const fallback = fallbackElement(mark, anchor);
    const origin = feedback.origin;
    const area = mark.parentElement;
    const usable = Boolean(
      !isRow &&
      origin?.isConnected &&
      area &&
      area !== origin &&
      area.contains(origin),
    );
    targetRef.current = usable ? origin! : fallback;
    setFromOrigin(usable);
    setRtl(getComputedStyle(mark).direction === "rtl");
    setHost(
      mark.closest<HTMLElement>('[role="dialog"], [role="alertdialog"]') ??
        document.body,
    );
  }, [anchor, feedback.origin, isRow]);

  useLayoutEffect(() => {
    const row = targetRef.current;
    if (!isRow || !host || !row || !content) return;
    const rect = row.getBoundingClientRect();
    const bounds =
      host === document.body
        ? new DOMRect(0, 0, window.innerWidth, window.innerHeight)
        : host.getBoundingClientRect();
    const room = rtl ? bounds.right - rect.right : rect.left - bounds.left;
    const fits = room >= content.offsetWidth + SIDE_GAP + EDGE;
    rowStartRef.current = !fits;
    setBeside(fits);
  }, [content, host, isRow, rtl, feedback.id]);

  const side = beside ? (rtl ? "right" : "left") : "bottom";
  const align = beside ? "center" : fromOrigin ? "center" : placement;

  return (
    <>
      <span
        ref={markRef}
        className="floating-callout-mark"
        aria-hidden="true"
      />
      <Popover.Root open={host !== null && hiddenId !== feedback.id}>
        <Popover.Anchor virtualRef={virtualRef} />
        <Popover.Portal container={host}>
          <Popover.Content
            ref={setContent}
            className="floating-callout"
            role="status"
            side={side}
            align={align}
            sideOffset={6}
            collisionPadding={EDGE}
            avoidCollisions={!beside}
            hideWhenDetached
            updatePositionStrategy="always"
            onOpenAutoFocus={(event) => event.preventDefault()}
            onCloseAutoFocus={(event) => event.preventDefault()}
            onEscapeKeyDown={() => {
              setHiddenId(feedback.id);
              onDismiss?.();
            }}
            {...holdHandlers(feedback)}
          >
            <CheckCircleIcon
              size={14}
              aria-hidden="true"
              className="floating-callout-icon"
            />
            <span className="floating-callout-text">
              {feedback.title ? <strong>{feedback.title}</strong> : null}
              {feedback.title && feedback.message ? " " : null}
              {feedback.message ? <span>{feedback.message}</span> : null}
            </span>
            {feedback.action ? (
              <TextButton
                type="button"
                className="floating-callout-action"
                onClick={feedback.action.onClick}
              >
                {feedback.action.label}
              </TextButton>
            ) : null}
            <Popover.Arrow
              className="floating-callout-arrow"
              width={12}
              height={6}
            />
          </Popover.Content>
        </Popover.Portal>
      </Popover.Root>
    </>
  );
}
