import { Fragment, useMemo } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { useTranslation } from "react-i18next";
import { useReturnFocus } from "@/lib/useReturnFocus";
import { useAppStore } from "@/lib/store";
import { useModifierLabel } from "@/lib/useNativeLabels";

import DialogHeader from "@/components/DialogHeader";
import DialogCloseButton from "@/components/DialogCloseButton";

export interface ShortcutItem {
  chords: string[][];
  key: string;
}

export interface ShortcutGroup {
  titleKey: string;
  items: ShortcutItem[];
}

export function buildShortcutGroups(mod: string): ShortcutGroup[] {
  return [
    {
      titleKey: "help.shortcutGlobal",
      items: [
        { chords: [[mod, "K"]], key: "shortcuts.search" },
        { chords: [[mod, "N"]], key: "shortcuts.newScan" },
        { chords: [[mod, "O"]], key: "shortcuts.openFolder" },
        { chords: [[mod, ","]], key: "shortcuts.settings" },
        { chords: [["F1"]], key: "shortcuts.help" },
        { chords: [["?"], [mod, "/"]], key: "shortcuts.shortcutSheet" },
        { chords: [["Esc"]], key: "shortcuts.close" },
      ],
    },
    {
      titleKey: "help.shortcutScan",
      items: [
        { chords: [["S"]], key: "shortcuts.sunburst" },
        { chords: [["T"]], key: "shortcuts.treemap" },
        { chords: [["L"]], key: "shortcuts.live" },
        { chords: [["Backspace"]], key: "shortcuts.zoomOut" },
        { chords: [[mod, "Shift", "C"]], key: "shortcuts.copyPath" },
        { chords: [["Delete"]], key: "shortcuts.trashRow" },
      ],
    },
    {
      titleKey: "help.shortcutSearch",
      items: [
        { chords: [["↑", "↓"]], key: "shortcuts.navigateResults" },
        { chords: [["Enter"]], key: "shortcuts.openResult" },
        { chords: [["Esc"]], key: "shortcuts.close" },
      ],
    },
    {
      titleKey: "help.shortcutCleanup",
      items: [{ chords: [[mod, "Enter"]], key: "shortcuts.reviewCleanup" }],
    },
  ];
}

export function ShortcutChords({ chords }: { chords: string[][] }) {
  return (
    <span className="shortcut-keys">
      {chords.map((keys, index) => (
        <Fragment key={keys.join("+")}>
          {index > 0 ? (
            <span className="shortcut-or" aria-hidden="true">
              /
            </span>
          ) : null}
          <span className="shortcut-chord">
            {keys.map((key) => (
              <kbd className="kbd" key={key}>
                {key}
              </kbd>
            ))}
          </span>
        </Fragment>
      ))}
    </span>
  );
}

export default function ShortcutSheet() {
  const { t } = useTranslation();
  const returnFocus = useReturnFocus();
  const open = useAppStore((state) => state.shortcutsOpen);
  const setOpen = useAppStore((state) => state.setShortcutsOpen);
  const mod = useModifierLabel();
  const groups = useMemo(() => buildShortcutGroups(mod), [mod]);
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
            actions={<DialogCloseButton />}
          />
          <div className="shortcut-groups">
            {groups.map((group) => (
              <section key={group.titleKey} className="shortcut-group">
                <h3>{t(group.titleKey)}</h3>
                {group.items.map((item) => (
                  <div className="shortcut-row" key={item.key}>
                    <span>{t(item.key)}</span>
                    <ShortcutChords chords={item.chords} />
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
