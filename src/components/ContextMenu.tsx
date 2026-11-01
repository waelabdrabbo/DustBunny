import * as ContextMenuPrimitive from "@radix-ui/react-context-menu";
import type { ComponentType, ReactElement, ReactNode } from "react";
import { cn } from "@/lib/format";

export type ContextMenuEntry =
  | { separator: true }
  | {
      separator?: false;
      label: string;
      icon?: ReactNode;
      onSelect: () => void;
      disabled?: boolean;
      danger?: boolean;
    };

interface MenuItemProps {
  className?: string;
  disabled?: boolean;
  onSelect?: (event: Event) => void;
  children?: ReactNode;
}

interface MenuEntriesProps {
  items: ContextMenuEntry[];
  item: ComponentType<MenuItemProps>;
  separator: ComponentType<{ className?: string }>;
}

/** Shared item rendering for dropdown and context menus. */
export function MenuEntries({
  items,
  item: Item,
  separator: Separator,
}: MenuEntriesProps) {
  return (
    <>
      {items.map((entry, index) =>
        entry.separator ? (
          <Separator key={`separator-${index}`} className="menu-separator" />
        ) : (
          <Item
            key={`item-${index}`}
            className={cn("menu-item", entry.danger && "danger")}
            disabled={entry.disabled}
            onSelect={entry.onSelect}
          >
            {entry.icon}
            {entry.label}
          </Item>
        ),
      )}
    </>
  );
}

interface Props {
  items: ContextMenuEntry[];
  children: ReactElement;
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
}

/** Wraps one row or card so a right-click opens the app menu at the pointer. */
export default function ContextMenu({
  items,
  children,
  open,
  onOpenChange,
}: Props) {
  return (
    <ContextMenuPrimitive.Root open={open} onOpenChange={onOpenChange}>
      <ContextMenuPrimitive.Trigger asChild>
        {children}
      </ContextMenuPrimitive.Trigger>
      <ContextMenuPrimitive.Portal>
        <ContextMenuPrimitive.Content className="menu-content">
          <MenuEntries
            items={items}
            item={ContextMenuPrimitive.Item}
            separator={ContextMenuPrimitive.Separator}
          />
        </ContextMenuPrimitive.Content>
      </ContextMenuPrimitive.Portal>
    </ContextMenuPrimitive.Root>
  );
}
