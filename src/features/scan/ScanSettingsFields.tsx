import { useState, type KeyboardEvent } from "react";
import {
  CheckIcon,
  FolderIcon,
  FolderPlusIcon,
  FunnelSimpleIcon,
  XIcon,
} from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import Button from "@/components/Button";
import { ChipButton } from "@/components/Chip";
import IconButton from "@/components/IconButton";
import Switch from "@/components/Switch";
import TextField from "@/components/TextField";
import { api } from "@/lib/api";
import { cn } from "@/lib/format";
import type { Settings } from "@/lib/types";

interface Props {
  settings: Settings;
  update: <K extends keyof Settings>(key: K, value: Settings[K]) => void;
  showExcludeHint?: boolean;
}

const EXCLUDE_PRESETS = [
  "node_modules",
  ".git",
  "target",
  ".venv",
  "*.log",
] as const;

function matchesPreset(pattern: string, preset: string): boolean {
  return (
    pattern === preset ||
    pattern === `**/${preset}` ||
    pattern === `**/${preset}/**`
  );
}

function isFolderLikePattern(pattern: string): boolean {
  return (
    pattern.startsWith("/") ||
    pattern.startsWith("~/") ||
    /^[A-Za-z]:[/\\]/.test(pattern)
  );
}

function hasInvalidGlobSyntax(pattern: string): boolean {
  let inBracket = false;
  let braceDepth = 0;
  let escaped = false;
  for (let index = 0; index < pattern.length; index += 1) {
    const ch = pattern[index];
    if (escaped) {
      escaped = false;
      continue;
    }
    if (ch === "\\") {
      escaped = true;
      continue;
    }
    if (inBracket) {
      if (ch === "]") inBracket = false;
      continue;
    }
    if (ch === "[") {
      inBracket = true;
    } else if (ch === "{") {
      braceDepth += 1;
    } else if (ch === "}") {
      if (braceDepth === 0) return true;
      braceDepth -= 1;
    }
  }
  return inBracket || braceDepth !== 0;
}

/** The scanning options shared by Settings and the scan page's quick dialog. */
export default function ScanSettingsFields({
  settings,
  update,
  showExcludeHint = false,
}: Props) {
  const { t } = useTranslation();
  const [draft, setDraft] = useState("");
  const [error, setError] = useState<string | null>(null);

  const addPatterns = (rawItems: string[]) => {
    const cleaned = rawItems.map((item) => item.trim()).filter(Boolean);
    if (cleaned.length === 0) return;
    const bad = cleaned.find((item) => hasInvalidGlobSyntax(item));
    if (bad) {
      setError(t("settings.excludeInvalidPattern"));
      return;
    }
    const existing = new Set(settings.exclude_patterns);
    const additions = cleaned.filter((item) => !existing.has(item));
    if (additions.length > 0) {
      update("exclude_patterns", [...settings.exclude_patterns, ...additions]);
    }
    setDraft("");
    setError(null);
  };

  const commitDraft = () => {
    addPatterns(draft.split(/\r?\n/));
  };

  const handleKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key !== "Enter") return;
    event.preventDefault();
    commitDraft();
  };

  const togglePreset = (preset: string) => {
    const active = settings.exclude_patterns.some((item) =>
      matchesPreset(item, preset),
    );
    if (active) {
      update(
        "exclude_patterns",
        settings.exclude_patterns.filter(
          (item) => !matchesPreset(item, preset),
        ),
      );
    } else {
      update("exclude_patterns", [...settings.exclude_patterns, preset]);
    }
    setError(null);
  };

  const removePattern = (target: string) => {
    update(
      "exclude_patterns",
      settings.exclude_patterns.filter((item) => item !== target),
    );
  };

  const pickFolder = async () => {
    const folder = await api.pickFolder(t("settings.excludeAddFolder"));
    if (folder) addPatterns([folder]);
  };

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
        <div className="settings-row-head">
          <div className="settings-row-copy">
            <span className="settings-row-title">
              {t("settings.excludePatterns")}
            </span>
            {showExcludeHint ? (
              <p className="field-hint">{t("settings.excludeHint")}</p>
            ) : null}
          </div>
          <IconButton
            type="button"
            size="sm"
            label={t("settings.excludeAddFolder")}
            onClick={() => void pickFolder()}
          >
            <FolderPlusIcon />
          </IconButton>
        </div>

        <div
          className="scan-exclude-presets"
          role="group"
          aria-label={t("settings.excludePresetsLabel")}
        >
          {EXCLUDE_PRESETS.map((preset) => {
            const active = settings.exclude_patterns.some((item) =>
              matchesPreset(item, preset),
            );
            return (
              <ChipButton
                key={preset}
                className={cn("scan-exclude-preset", active && "is-active")}
                aria-pressed={active}
                dir="ltr"
                onClick={() => togglePreset(preset)}
              >
                {active ? <CheckIcon size={12} aria-hidden="true" /> : null}
                <span>{preset}</span>
              </ChipButton>
            );
          })}
        </div>

        <div className="scan-exclude-add">
          <TextField
            fieldClassName="scan-exclude-field"
            label={t("settings.excludePatterns")}
            dir="ltr"
            placeholder={t("settings.excludePlaceholder")}
            value={draft}
            onChange={(event) => {
              setDraft(event.target.value);
              if (error) setError(null);
            }}
            onKeyDown={handleKeyDown}
          />
          <Button
            type="button"
            size="sm"
            disabled={!draft.trim()}
            onClick={commitDraft}
          >
            {t("settings.excludeAdd")}
          </Button>
        </div>

        {error ? (
          <p className="form-error" role="alert">
            {error}
          </p>
        ) : null}

        {settings.exclude_patterns.length > 0 ? (
          <div className="root-picker is-bounded scan-exclude-list">
            {settings.exclude_patterns.map((pattern) => {
              const Icon = isFolderLikePattern(pattern)
                ? FolderIcon
                : FunnelSimpleIcon;
              return (
                <div className="root-row" key={pattern}>
                  <span className="scan-exclude-entry">
                    <Icon
                      size={14}
                      className="scan-exclude-icon"
                      aria-hidden="true"
                    />
                    <span className="root-path" dir="ltr">
                      {pattern}
                    </span>
                  </span>
                  <IconButton
                    type="button"
                    size="sm"
                    label={t("settings.excludeRemove", { pattern })}
                    onClick={() => removePattern(pattern)}
                  >
                    <XIcon size={14} />
                  </IconButton>
                </div>
              );
            })}
          </div>
        ) : null}
      </div>
    </>
  );
}
