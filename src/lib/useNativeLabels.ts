import { useTranslation } from "react-i18next";
import { modifierLabel } from "./platform";
import { useAppStore } from "./store";

export function useModifierLabel(): string {
  const platform = useAppStore((state) => state.platform);
  return modifierLabel(platform);
}

export function useRevealLabel(): string {
  const { t } = useTranslation();
  const platform = useAppStore((state) => state.platform);
  if (platform === "macos") return t("common.revealFinder");
  if (platform === "windows") return t("common.revealExplorer");
  return t("common.reveal");
}
