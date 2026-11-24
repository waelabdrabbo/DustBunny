import { useTranslation } from "react-i18next";
import FormField from "@/components/FormField";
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
        <label className="check-row">
          <input
            type="checkbox"
            checked={settings.include_hidden}
            onChange={(event) => update("include_hidden", event.target.checked)}
          />
          <span>{t("settings.includeHidden")}</span>
        </label>
        <label className="check-row">
          <input
            type="checkbox"
            checked={settings.cross_filesystems}
            onChange={(event) =>
              update("cross_filesystems", event.target.checked)
            }
          />
          <span>{t("settings.crossFilesystems")}</span>
        </label>
        <label className="check-row">
          <input
            type="checkbox"
            checked={settings.live_updates}
            onChange={(event) => update("live_updates", event.target.checked)}
          />
          <span>{t("settings.liveUpdates")}</span>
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
