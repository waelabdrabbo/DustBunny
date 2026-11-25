import { MagnifyingGlassIcon } from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { useAppStore } from "@/lib/store";
import { useModifierLabel } from "@/lib/useNativeLabels";
import Kbd from "@/components/Kbd";

export default function SearchLauncher() {
  const { t } = useTranslation();
  const platform = useAppStore((state) => state.platform);
  const setSearchOpen = useAppStore((state) => state.setSearchOpen);
  const mod = useModifierLabel();

  return (
    <button
      type="button"
      className="search-launcher"
      aria-label={t("search.launcher")}
      aria-haspopup="dialog"
      aria-keyshortcuts={platform === "macos" ? "Meta+K" : "Control+K"}
      onClick={(event) =>
        setSearchOpen(true, event.detail > 0 ? "pointer" : "keyboard")
      }
    >
      <MagnifyingGlassIcon size={16} aria-hidden="true" />
      <span className="search-launcher-label" dir="auto">
        {t("common.search")}
      </span>
      <Kbd aria-hidden="true">{mod} K</Kbd>
    </button>
  );
}
