import * as Dialog from "@radix-ui/react-dialog";
import type { ComponentPropsWithoutRef, ReactNode } from "react";
import { cn } from "@/lib/format";
import { useReturnFocus } from "@/lib/useReturnFocus";
import DialogCloseButton from "./DialogCloseButton";
import DialogHeader from "./DialogHeader";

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
  /** A dialog opened by a `Dialog.Trigger` gets Radix's own focus restore. */
  returnFocus?: boolean;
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
  returnFocus = true,
  className,
  onOpenAutoFocus,
  onCloseAutoFocus,
  children,
  ...rest
}: Props) {
  const focus = useReturnFocus();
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
        {title ? (
          <DialogHeader
            title={title}
            description={description}
            actions={
              headerActions === undefined ? (
                <DialogCloseButton />
              ) : (
                headerActions
              )
            }
          />
        ) : null}
        {children}
      </Dialog.Content>
    </Dialog.Portal>
  );
}
