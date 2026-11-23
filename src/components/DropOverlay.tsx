import { useTranslation } from "react-i18next";
import { cn } from "@/lib/format";
import { usePresence } from "@/lib/usePresence";
import BrandIllustration from "./BrandIllustration";

export default function DropOverlay({ active }: { active: boolean }) {
  const { t } = useTranslation();
  const { present, leaving } = usePresence(active, 170);
  if (!present) return null;
  return (
    <div
      className={cn("drop-overlay", leaving && "is-leaving")}
      aria-hidden="true"
    >
      <div className="drop-card">
        <BrandIllustration kind="drop" />
        <strong>{t("drop.title")}</strong>
        <span>{t("drop.body")}</span>
      </div>
    </div>
  );
}
