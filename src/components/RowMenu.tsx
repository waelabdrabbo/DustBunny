import * as DropdownMenu from "@radix-ui/react-dropdown-menu";
import { DotsThreeIcon } from "@phosphor-icons/react";
import { MenuEntries, type ContextMenuEntry } from "@/components/ContextMenu";
import IconButton from "@/components/IconButton";

/** A row's "more actions" button: the same entries as its context menu. */
export default function RowMenu({
  label,
  items,
  size,
  className,
  open,
  onOpenChange,
  triggerRef,
}: {
  label: string;
  items: ContextMenuEntry[];
  size?: "md" | "sm";
  className?: string;
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
  triggerRef?: (element: HTMLButtonElement | null) => void;
}) {
  return (
    <DropdownMenu.Root open={open} onOpenChange={onOpenChange}>
      <DropdownMenu.Trigger asChild>
        <IconButton
          ref={triggerRef}
          type="button"
          label={label}
          size={size}
          className={className}
        >
          <DotsThreeIcon size={16} />
        </IconButton>
      </DropdownMenu.Trigger>
      <DropdownMenu.Portal>
        <DropdownMenu.Content
          className="menu-content"
          align="end"
          sideOffset={6}
        >
          <MenuEntries
            items={items}
            item={DropdownMenu.Item}
            separator={DropdownMenu.Separator}
          />
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>
  );
}
