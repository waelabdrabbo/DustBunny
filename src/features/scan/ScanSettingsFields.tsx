import { useTranslation } from "react-i18next";
import FormField from "@/components/FormField";
import Switch from "@/components/Switch";
import type { Settings } from "@/lib/types";

interface Props {
  settings: Settings;
  update: <K extends keyof Settings>(key: K, value: Settings[K]) => void;
  showExcludeHint?: boolean;
}

/** The scanning options shared by Settings and the scan page's quick dialog. */
export default function ScanSettingsFields({
  settings,
  update,
  showExcludeHint = false,
}: Props) {
  const { t } = useTranslation();
  return (
    <>
      <div className="option-stack">
        <label className="switch-row">
          <span>{t("settings.includeHidden")}</span>
          <Switch
            checked={settings.include_hidden}
            onCheckedChange={(checked) => update("include_hidden", checked)}
          />
        </label>
        <label className="switch-row">
          <span>{t("settings.crossFilesystems")}</span>
          <Switch
            checked={settings.cross_filesystems}
            onCheckedChange={(checked) => update("cross_filesystems", checked)}
          />
        </label>
        <label className="switch-row">
          <span>{t("settings.liveUpdates")}</span>
          <Switch
            checked={settings.live_updates}
            onCheckedChange={(checked) => update("live_updates", checked)}
          />
        </label>
      </div>
      <div className="scan-exclude-block">
        <FormField label={t("settings.excludePatterns")}>
          <textarea
            className="field textarea"
            dir="ltr"
            rows={3}
            placeholder={"**/node_modules/**\n**/.git/objects/**"}
            value={settings.exclude_patterns.join("\n")}
            onChange={(event) =>
              update(
                "exclude_patterns",
                event.target.value
                  .split("\n")
                  .map((value) => value.trim())
                  .filter(Boolean),
              )
            }
          />
        </FormField>
        {showExcludeHint ? (
          <p className="field-hint">{t("settings.excludeHint")}</p>
        ) : null}
      </div>
    </>
  );
}
