import { useMemo } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { X } from "lucide-react";
import { useTranslation } from "react-i18next";
import { useReturnFocus } from "@/lib/useReturnFocus";
import { useAppStore } from "@/lib/store";
import { useModifierLabel } from "@/lib/useNativeLabels";

import IconButton from "@/components/IconButton";
import DialogHeader from "@/components/DialogHeader";
function buildGroups(mod: string) {
  return [
    {
      titleKey: "help.shortcutGlobal",
      items: [
        { keys: [mod, "K"], key: "shortcuts.search" },
        { keys: [mod, "N"], key: "shortcuts.newScan" },
        { keys: [mod, "O"], key: "shortcuts.openFolder" },
        { keys: [mod, ","], key: "shortcuts.settings" },
        { keys: ["F1"], key: "shortcuts.help" },
        { keys: ["?"], key: "shortcuts.shortcutSheet" },
        { keys: [mod, "/"], key: "shortcuts.shortcutSheet" },
        { keys: ["Esc"], key: "shortcuts.close" },
      ],
    },
    {
      titleKey: "help.shortcutScan",
      items: [
        { keys: ["S"], key: "shortcuts.sunburst" },
        { keys: ["T"], key: "shortcuts.treemap" },
        { keys: ["L"], key: "shortcuts.live" },
        { keys: ["Backspace"], key: "shortcuts.zoomOut" },
        { keys: [mod, "Shift", "C"], key: "shortcuts.copyPath" },
        { keys: ["Delete"], key: "shortcuts.trashRow" },
      ],
    },
    {
      titleKey: "help.shortcutSearch",
      items: [
        { keys: ["↑", "↓"], key: "shortcuts.navigateResults" },
        { keys: ["Enter"], key: "shortcuts.openResult" },
        { keys: ["Esc"], key: "shortcuts.close" },
      ],
    },
    {
      titleKey: "help.shortcutCleanup",
      items: [{ keys: [mod, "Enter"], key: "shortcuts.reviewCleanup" }],
    },
  ];
}

export default function ShortcutSheet() {
  const { t } = useTranslation();
  const returnFocus = useReturnFocus();
  const open = useAppStore((state) => state.shortcutsOpen);
  const setOpen = useAppStore((state) => state.setShortcutsOpen);
  const mod = useModifierLabel();
  const groups = useMemo(() => buildGroups(mod), [mod]);
  return (
    <Dialog.Root open={open} onOpenChange={setOpen}>
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content
          className="dialog-content shortcuts-dialog"
          {...returnFocus}
        >
          <DialogHeader
            title={t("help.shortcutsTitle")}
            description={t("shortcuts.shortcutSheet")}
            actions={
              <Dialog.Close asChild>
                <IconButton label={t("common.close")}>
                  <X size={18} />
                </IconButton>
              </Dialog.Close>
            }
          />
          <div className="shortcut-groups">
            {groups.map((group) => (
              <section key={group.titleKey} className="shortcut-group">
                <h3>{t(group.titleKey)}</h3>
                {group.items.map((item) => (
                  <div className="shortcut-row" key={item.key}>
                    <span>{t(item.key)}</span>
                    <span className="shortcut-keys">
                      {item.keys.map((key) => (
                        <kbd className="kbd" key={key}>
                          {key}
                        </kbd>
                      ))}
                    </span>
                  </div>
                ))}
              </section>
            ))}
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
