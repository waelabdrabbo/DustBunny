import * as Dialog from "@radix-ui/react-dialog";
import type { ReactNode } from "react";
import { cn } from "@/lib/format";

interface Props {
  title: string;
  description?: string;
  descriptionId?: string;
  /** The close control and any extra dialog-level action. */
  actions?: ReactNode;
  className?: string;
}

/**
 * The shared dialog title band. Imported by Radix Dialog surfaces only; the
 * alert dialog keeps its own title because it uses a different primitive.
 */
export default function DialogHeader({
  title,
  description,
  descriptionId,
  actions,
  className,
}: Props) {
  return (
    <div className={cn("dialog-head", className)}>
      <div>
        <Dialog.Title className="dialog-title">{title}</Dialog.Title>
        {description ? (
          <Dialog.Description id={descriptionId} className="dialog-desc">
            {description}
          </Dialog.Description>
        ) : null}
      </div>
      {actions}
    </div>
  );
}
