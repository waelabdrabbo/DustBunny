import * as Dialog from "@radix-ui/react-dialog";
import {
  useEffect,
  type ComponentPropsWithoutRef,
  type ReactNode,
} from "react";
import { cn } from "@/lib/format";
import {
  FeedbackProvider,
  useFeedback,
  useFeedbackState,
  type FeedbackApi,
} from "@/lib/feedback";
import { useReturnFocus } from "@/lib/useReturnFocus";
import DialogCloseButton from "./DialogCloseButton";
import DialogHeader from "./DialogHeader";
import InlineFeedback from "./InlineFeedback";

type ContentProps = Omit<
  ComponentPropsWithoutRef<typeof Dialog.Content>,
  "title" | "children"
>;

interface Props extends ContentProps {
  /** Renders the shared title band; omit when the body draws its own title. */
  title?: string;
  description?: string;
  /** Controls beside the title; defaults to the close button. */
  headerActions?: ReactNode;
  /** Disables the close button and blocks Escape/outside clicks while work runs. */
  busy?: boolean;
  /** A dialog opened by a `Dialog.Trigger` gets Radix's own focus restore. */
  returnFocus?: boolean;
  /** Opening focuses the first text field; `false` focuses the dialog itself. */
  focusField?: boolean;
  /**
   * The dialog's own slot, for a component that defines its mutations beside
   * this shell; the shell clears it whenever the dialog closes.
   */
  feedback?: FeedbackApi;
  children: ReactNode;
}

/**
 * The one modal frame inside a `Dialog.Root`: portal, overlay, content,
 * focus restore and, when titled, the shared header with its close control.
 */
export default function DialogShell({
  title,
  description,
  headerActions,
  busy = false,
  returnFocus = true,
  focusField = true,
  feedback,
  className,
  onOpenAutoFocus,
  onCloseAutoFocus,
  onEscapeKeyDown,
  onPointerDownOutside,
  children,
  ...rest
}: Props) {
  const focus = useReturnFocus({ focusField });
  const owned = useFeedbackState();
  const scope = feedback ?? owned;
  const describedBy =
    title && !description && !("aria-describedby" in rest)
      ? { "aria-describedby": undefined }
      : null;

  return (
    <Dialog.Portal>
      <Dialog.Overlay className="dialog-overlay" />
      <Dialog.Content
        className={cn("dialog-content", className)}
        {...describedBy}
        {...rest}
        onEscapeKeyDown={(event) => {
          onEscapeKeyDown?.(event);
          if (busy) event.preventDefault();
        }}
        onPointerDownOutside={(event) => {
          onPointerDownOutside?.(event);
          if (busy) event.preventDefault();
        }}
        onOpenAutoFocus={(event) => {
          onOpenAutoFocus?.(event);
          if (returnFocus && !event.defaultPrevented) {
            focus.onOpenAutoFocus(event);
          }
        }}
        onCloseAutoFocus={(event) => {
          onCloseAutoFocus?.(event);
          if (returnFocus && !event.defaultPrevented) {
            focus.onCloseAutoFocus(event);
          }
        }}
      >
        <FeedbackProvider value={scope}>
          {title ? (
            <DialogHeader
              title={title}
              description={description}
              actions={
                headerActions === undefined ? (
                  <DialogCloseButton disabled={busy} />
                ) : (
                  headerActions
                )
              }
            />
          ) : null}
          <DialogFeedback />
          {children}
        </FeedbackProvider>
      </Dialog.Content>
    </Dialog.Portal>
  );
}

/**
 * The dialog's own feedback, directly under its title band. It lives inside
 * the content, which unmounts on close while the shell itself stays mounted.
 */
function DialogFeedback() {
  const { feedback, dismiss, clear } = useFeedback();
  useEffect(() => clear, [clear]);
  return (
    <InlineFeedback variant="dialog" feedback={feedback} onDismiss={dismiss} />
  );
}
