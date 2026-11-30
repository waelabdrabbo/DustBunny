import type { TFunction } from "i18next";
import type {
  DebloatBaselineView,
  DebloatChangeRequest,
  DebloatHistoryRecord,
  DebloatPreset,
  DebloatRestart,
  DebloatRisk,
  DebloatTweak,
} from "./types";

export type DebloatSelection = Record<string, boolean>;

export type DebloatStatusFilter = "all" | "enabled" | "optimized" | "pending";

/** The overview query the page and the startup prefetch share. */
export const debloatOverviewQuery = {
  queryKey: ["debloat"],
  staleTime: 5 * 60_000,
} as const;

export const riskKey: Record<DebloatRisk, string> = {
  low: "debloat.risk.low",
  medium: "debloat.risk.medium",
  high: "debloat.risk.high",
};

export const capabilityLabelKey: Record<string, string> = {
  launchd: "debloat.capability.launchd",
  spotlight: "debloat.capability.spotlight",
  sip: "debloat.capability.sip",
  admin: "debloat.capability.admin",
  powershell: "debloat.capability.powershell",
  winget: "debloat.capability.winget",
  defender: "debloat.capability.defender",
  firewall: "debloat.capability.firewall",
  uac: "debloat.capability.uac",
  systemd: "debloat.capability.systemd",
  desktop: "debloat.capability.desktop",
  package_manager: "debloat.capability.package_manager",
  flatpak: "debloat.capability.flatpak",
};

const stateLabelKeys: Record<string, string> = {
  Enabled: "debloat.state.enabled",
  Disabled: "debloat.state.disabled",
  Applied: "debloat.state.applied",
  "Not installed": "debloat.state.notInstalled",
  "Indexing on": "debloat.state.indexingOn",
  "Indexing off": "debloat.state.indexingOff",
  Default: "debloat.state.default",
  Off: "debloat.state.off",
  On: "debloat.state.on",
  Installed: "debloat.state.installed",
  Removed: "debloat.state.removed",
  Automatic: "debloat.state.automatic",
  Manual: "debloat.state.manual",
  "Not present": "debloat.state.notPresent",
  "Starts with Windows": "debloat.state.startsAtLogin",
  "Partially applied": "debloat.state.partial",
  Unverified: "debloat.state.unverified",
  Capped: "debloat.state.capped",
  Custom: "debloat.state.custom",
  Cleaned: "debloat.state.cleaned",
};

export function stateLabelKey(label: string): string | null {
  return stateLabelKeys[label] ?? null;
}

export function localizedState(t: TFunction, label: string): string {
  const key = stateLabelKey(label);
  return key ? t(key) : label;
}

export const restartKey: Record<DebloatRestart, string> = {
  none: "debloat.restart.none",
  explorer: "debloat.restart.explorer",
  log_out: "debloat.restart.logOut",
  restart: "debloat.restart.restart",
};

export function categoryLabelKey(id: string): string {
  return `debloat.categories.${id}`;
}

export interface CategoryGroup<T> {
  category: string;
  items: T[];
}

/** Splits items into their categories, keeping first-appearance order. */
export function groupByCategory<T>(
  items: readonly T[],
  categoryOf: (item: T) => string,
): CategoryGroup<T>[] {
  const groups: CategoryGroup<T>[] = [];
  const index = new Map<string, CategoryGroup<T>>();
  for (const item of items) {
    const category = categoryOf(item);
    let group = index.get(category);
    if (!group) {
      group = { category, items: [] };
      index.set(category, group);
      groups.push(group);
    }
    group.items.push(item);
  }
  return groups;
}

export function matchesTweak(
  tweak: DebloatTweak,
  query: string,
  category: string | null,
): boolean {
  if (category && tweak.category !== category) return false;
  const needle = query.trim().toLowerCase();
  if (!needle) return true;
  return [
    tweak.name,
    tweak.summary,
    tweak.description,
    tweak.side_effect,
    tweak.state_label,
  ]
    .join("\n")
    .toLowerCase()
    .includes(needle);
}

export function filterTweaks(
  tweaks: DebloatTweak[],
  query: string,
  category: string | null,
): DebloatTweak[] {
  return tweaks.filter((tweak) => matchesTweak(tweak, query, category));
}

export function localizedTweakCopy(t: TFunction, tweak: DebloatTweak) {
  const base = `debloat.catalog.${tweak.id}`;
  return {
    name: t(`${base}.name`, { defaultValue: tweak.name }),
    summary: t(`${base}.summary`, { defaultValue: tweak.summary }),
    description: t(`${base}.description`, { defaultValue: tweak.description }),
    benefit: t(`${base}.benefit`, { defaultValue: tweak.benefit }),
    side_effect: t(`${base}.side_effect`, { defaultValue: tweak.side_effect }),
  };
}

export function isPostureEligible(tweak: DebloatTweak): boolean {
  return (
    tweak.available &&
    tweak.risk !== "high" &&
    !tweak.consent_required &&
    !tweak.apply_enables
  );
}

export function isTweakApplied(tweak: DebloatTweak): boolean {
  return tweak.apply_enables ? tweak.enabled === true : tweak.enabled === false;
}

export function matchesStatus(
  tweak: DebloatTweak,
  status: DebloatStatusFilter,
  selection: DebloatSelection,
): boolean {
  switch (status) {
    case "enabled":
      return (
        tweak.available && tweak.enabled !== null && !isTweakApplied(tweak)
      );
    case "optimized":
      return tweak.available && isTweakApplied(tweak);
    case "pending":
      return tweak.id in selection;
    default:
      return true;
  }
}

export function selectionRequests(
  selection: DebloatSelection,
): DebloatChangeRequest[] {
  return Object.entries(selection).map(([id, enabled]) => ({ id, enabled }));
}

export function pendingCount(selection: DebloatSelection): number {
  return Object.keys(selection).length;
}

export function toggleTweak(
  selection: DebloatSelection,
  tweak: DebloatTweak,
): DebloatSelection {
  if (!tweak.available || tweak.enabled === null) return selection;
  const current = selection[tweak.id] ?? tweak.enabled;
  const desired = !current;
  const next: DebloatSelection = { ...selection };
  if (desired === tweak.enabled) {
    delete next[tweak.id];
  } else {
    next[tweak.id] = desired;
  }
  return next;
}

export function setTweakEnabled(
  selection: DebloatSelection,
  tweak: DebloatTweak,
  enabled: boolean,
): DebloatSelection {
  const next: DebloatSelection = { ...selection };
  if (tweak.enabled === enabled) {
    delete next[tweak.id];
  } else {
    next[tweak.id] = enabled;
  }
  return next;
}

export function presetSelection(
  preset: DebloatPreset,
  tweaks: DebloatTweak[],
): DebloatSelection {
  const byId = new Map(tweaks.map((tweak) => [tweak.id, tweak]));
  const next: DebloatSelection = {};
  for (const id of preset.tweak_ids) {
    const tweak = byId.get(id);
    if (!tweak || !tweak.available || tweak.enabled === null) continue;
    const target = Boolean(tweak.apply_enables);
    if (tweak.enabled === target) continue;
    next[id] = target;
  }
  return next;
}

export function sameSelection(
  left: DebloatSelection,
  right: DebloatSelection,
): boolean {
  const leftKeys = Object.keys(left).sort();
  const rightKeys = Object.keys(right).sort();
  if (leftKeys.length !== rightKeys.length) return false;
  return leftKeys.every(
    (key, index) => key === rightKeys[index] && left[key] === right[key],
  );
}

export function recommendedSelection(tweaks: DebloatTweak[]): DebloatSelection {
  const next: DebloatSelection = {};
  for (const tweak of tweaks) {
    if (
      tweak.available &&
      tweak.enabled === true &&
      tweak.preset === "essential"
    ) {
      next[tweak.id] = false;
    }
  }
  return next;
}

export function historyStatusKey(status: string): string {
  switch (status) {
    case "partial":
      return "debloat.historyStatus.partial";
    case "failed":
      return "debloat.historyStatus.failed";
    case "preview":
      return "debloat.historyStatus.preview";
    default:
      return "debloat.historyStatus.completed";
  }
}

export function historyKindKey(kind: string): string {
  switch (kind) {
    case "restore":
      return "debloat.historyKind.restore";
    case "restore_all":
      return "debloat.historyKind.restoreAll";
    default:
      return "debloat.historyKind.apply";
  }
}

export function itemStatusKey(status: string): string {
  switch (status) {
    case "changed":
      return "debloat.itemStatus.changed";
    case "already":
      return "debloat.itemStatus.already";
    case "failed":
      return "debloat.itemStatus.failed";
    case "preview":
      return "debloat.itemStatus.preview";
    default:
      return "debloat.itemStatus.skipped";
  }
}

export function tweakSelectionLabel(
  tweak: DebloatTweak,
  desired: boolean | undefined,
): "change" | "none" {
  if (desired === undefined) return "none";
  return desired === tweak.enabled ? "none" : "change";
}

export type HistoryItemRestoreState = "restorable" | "restored" | "none";

export interface HistoryRecordRestoreState {
  restorableIds: string[];
  allRestored: boolean;
  items: Map<string, HistoryItemRestoreState>;
}

export function historyRestoreStates(
  history: DebloatHistoryRecord[],
  baseline: DebloatBaselineView[],
): Map<string, HistoryRecordRestoreState> {
  const baselineIds = new Set(baseline.map((entry) => entry.tweak_id));
  const latestByTweak = new Map<string, DebloatHistoryRecord["kind"]>();
  const result = new Map<string, HistoryRecordRestoreState>();

  for (const record of history) {
    const items = new Map<string, HistoryItemRestoreState>();
    const restorableIds: string[] = [];
    let changedCount = 0;
    let restoredCount = 0;

    for (const item of record.items) {
      if (
        record.kind !== "apply" ||
        record.dry_run ||
        item.status !== "changed"
      ) {
        items.set(item.tweak_id, "none");
        continue;
      }
      changedCount += 1;
      const newer = latestByTweak.get(item.tweak_id);
      if (
        newer === "restore" ||
        newer === "restore_all" ||
        !baselineIds.has(item.tweak_id)
      ) {
        items.set(item.tweak_id, "restored");
        restoredCount += 1;
      } else if (newer === "apply") {
        items.set(item.tweak_id, "none");
      } else {
        items.set(item.tweak_id, "restorable");
        restorableIds.push(item.tweak_id);
      }
    }

    if (!record.dry_run) {
      for (const item of record.items) {
        if (item.status === "changed" && !latestByTweak.has(item.tweak_id)) {
          latestByTweak.set(item.tweak_id, record.kind);
        }
      }
    }

    result.set(record.id, {
      restorableIds,
      allRestored: changedCount > 0 && restoredCount === changedCount,
      items,
    });
  }

  return result;
}
