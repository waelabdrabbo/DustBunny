import { FolderDown } from "lucide-react";
import { useTranslation } from "react-i18next";

export default function DropOverlay({ active }: { active: boolean }) {
  const { t } = useTranslation();
  if (!active) return null;
  return (
    <div className="drop-overlay" aria-hidden="true">
      <div className="drop-card">
        <FolderDown size={30} />
        <strong>{t("drop.title")}</strong>
        <span>{t("drop.body")}</span>
      </div>
    </div>
  );
}
