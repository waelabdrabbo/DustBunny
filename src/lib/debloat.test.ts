import { describe, expect, it } from "vitest";
import {
  filterTweaks,
  groupByCategory,
  historyRestoreStates,
  matchesStatus,
  pendingCount,
  presetSelection,
  recommendedSelection,
  sameSelection,
  selectionRequests,
  setTweakEnabled,
  toggleTweak,
} from "./debloat";
import type {
  DebloatBaselineView,
  DebloatHistoryItem,
  DebloatHistoryRecord,
  DebloatPreset,
  DebloatTweak,
} from "./types";

const tweak = (overrides: Partial<DebloatTweak>): DebloatTweak => ({
  id: "tweak",
  category: "telemetry",
  name: "Tweak",
  summary: "Summary",
  description: "Description",
  benefit: "Benefit",
  side_effect: "Trade-off",
  risk: "low",
  preset: "essential",
  consent_required: false,
  requires_admin: false,
  restart: "none",
  available: true,
  unavailable_reason: null,
  enabled: true,
  partial: false,
  state_label: "Enabled",
  can_enable: true,
  can_disable: true,
  enable_blocked_reason: null,
  managed: false,
  ...overrides,
});

const diagnostic = tweak({
  id: "diag",
  name: "Diagnostic reporting",
  summary: "Stops diagnostics",
  description: "Stops the diagnostics daemon.",
  enabled: true,
});
const siri = tweak({
  id: "siri",
  category: "siri_ai",
  name: "Siri agent",
  summary: "Stops Siri",
  enabled: true,
  preset: "balanced",
  risk: "medium",
});
const unavailable = tweak({
  id: "unavailable",
  name: "Absent service",
  available: false,
  unavailable_reason: "Not present",
  enabled: null,
});
const alreadyDisabled = tweak({
  id: "off",
  name: "Already off",
  enabled: false,
  can_enable: false,
});

const preset: DebloatPreset = {
  id: "balanced",
  label: "Balanced",
  description: "Balanced",
  tweak_ids: ["diag", "siri", "unavailable", "off"],
  available_count: 4,
};

describe("debloat selection helpers", () => {
  it("filters by name, summary, description, and category", () => {
    const tweaks = [diagnostic, siri, unavailable];
    expect(filterTweaks(tweaks, "siri", null).map((item) => item.id)).toEqual([
      "siri",
    ]);
    expect(
      filterTweaks(tweaks, "diagnostics daemon", null).map((item) => item.id),
    ).toEqual(["diag"]);
    expect(filterTweaks(tweaks, "", "siri_ai").map((item) => item.id)).toEqual([
      "siri",
    ]);
    expect(filterTweaks(tweaks, "absent", null).map((item) => item.id)).toEqual(
      ["unavailable"],
    );
  });

  it("toggles a pending change and clears it when it returns to the live state", () => {
    const first = toggleTweak({}, diagnostic);
    expect(pendingCount(first)).toBe(1);
    expect(first).toEqual({ diag: false });
    expect(toggleTweak(first, diagnostic)).toEqual({});
    expect(setTweakEnabled({}, diagnostic, true)).toEqual({});
    expect(setTweakEnabled({}, diagnostic, false)).toEqual({ diag: false });
  });

  it("does not toggle unavailable or unverified rows", () => {
    expect(toggleTweak({}, unavailable)).toEqual({});
  });

  it("builds a preset from available, currently enabled items only", () => {
    expect(
      presetSelection(preset, [diagnostic, siri, unavailable, alreadyDisabled]),
    ).toEqual({
      diag: false,
      siri: false,
    });
  });

  it("builds a recommended selection from essential items still on", () => {
    expect(recommendedSelection([diagnostic, siri, unavailable])).toEqual({
      diag: false,
    });
  });

  it("compares selections without depending on key order", () => {
    expect(sameSelection({ a: false, b: true }, { b: true, a: false })).toBe(
      true,
    );
    expect(sameSelection({ a: false }, { a: false, b: false })).toBe(false);
    expect(sameSelection({ a: false }, { a: true })).toBe(false);
  });

  it("serializes pending changes for the backend", () => {
    expect(selectionRequests({ siri: false, diag: true })).toEqual([
      { id: "siri", enabled: false },
      { id: "diag", enabled: true },
    ]);
  });

  it("filters tweaks by live or pending status", () => {
    const selection = { diag: false };
    expect(matchesStatus(diagnostic, "all", selection)).toBe(true);
    expect(matchesStatus(diagnostic, "enabled", selection)).toBe(true);
    expect(matchesStatus(diagnostic, "optimized", selection)).toBe(false);
    expect(matchesStatus(diagnostic, "pending", selection)).toBe(true);
    expect(matchesStatus(alreadyDisabled, "optimized", selection)).toBe(true);
    expect(matchesStatus(alreadyDisabled, "enabled", selection)).toBe(false);
    expect(matchesStatus(unavailable, "enabled", selection)).toBe(false);
    expect(matchesStatus(unavailable, "optimized", selection)).toBe(false);
    expect(matchesStatus(unavailable, "pending", selection)).toBe(false);
  });
});

const makeHistoryItem = (
  tweakId: string,
  status: DebloatHistoryItem["status"] = "changed",
): DebloatHistoryItem => ({
  tweak_id: tweakId,
  name: tweakId,
  category: "telemetry",
  risk: "low",
  before_label: "Enabled",
  after_label: "Disabled",
  status,
  message: "",
  tweak: {
    id: tweakId,
    platform: "macos",
    category: "telemetry",
    name: tweakId,
    summary: "Summary",
    description: "Description",
    benefit: "Benefit",
    side_effect: "Trade-off",
    risk: "low",
    preset: "essential",
    consent_required: false,
    requires_admin: false,
    restart: "none",
    min_version: null,
    max_version: null,
    operation: {},
  },
  before_state: {},
  after_state: null,
});

const makeRecord = (
  id: string,
  kind: DebloatHistoryRecord["kind"],
  items: DebloatHistoryItem[],
  dryRun = false,
): DebloatHistoryRecord => ({
  id,
  kind,
  started_at: "2026-01-01T10:00:00Z",
  finished_at: "2026-01-01T10:00:05Z",
  platform: "macos",
  os_name: "macOS 27.2",
  dry_run: dryRun,
  status: "completed",
  items,
  warnings: [],
  requires_restart: "none",
  requested: items.length,
});

const makeBaseline = (tweakId: string): DebloatBaselineView => ({
  tweak_id: tweakId,
  name: tweakId,
  captured_at: "2026-01-01T10:00:00Z",
});

describe("historyRestoreStates", () => {
  it("marks restored apply items as restored and hides run restore", () => {
    const restoreRun = makeRecord("r2", "restore", [makeHistoryItem("diag")]);
    const applyRun = makeRecord("r1", "apply", [makeHistoryItem("diag")]);
    const states = historyRestoreStates([restoreRun, applyRun], []);

    expect(states.get("r2")?.restorableIds).toEqual([]);
    expect(states.get("r1")?.restorableIds).toEqual([]);
    expect(states.get("r1")?.allRestored).toBe(true);
    expect(states.get("r1")?.items.get("diag")).toBe("restored");
  });

  it("keeps only unrestored baseline items restorable on a partial restore", () => {
    const restoreDiag = makeRecord("r2", "restore", [makeHistoryItem("diag")]);
    const applyBoth = makeRecord("r1", "apply", [
      makeHistoryItem("diag"),
      makeHistoryItem("siri"),
    ]);
    const states = historyRestoreStates(
      [restoreDiag, applyBoth],
      [makeBaseline("siri")],
    );

    expect(states.get("r1")?.allRestored).toBe(false);
    expect(states.get("r1")?.restorableIds).toEqual(["siri"]);
    expect(states.get("r1")?.items.get("diag")).toBe("restored");
    expect(states.get("r1")?.items.get("siri")).toBe("restorable");
  });

  it("lets only the newest apply own restore when re-applied and ignores dry runs or failed items", () => {
    const dryRun = makeRecord("r4", "apply", [makeHistoryItem("diag")], true);
    const newerApply = makeRecord("r3", "apply", [
      makeHistoryItem("diag"),
      makeHistoryItem("siri", "failed"),
    ]);
    const restoreDiag = makeRecord("r2", "restore", [makeHistoryItem("diag")]);
    const olderApply = makeRecord("r1", "apply", [makeHistoryItem("diag")]);
    const states = historyRestoreStates(
      [dryRun, newerApply, restoreDiag, olderApply],
      [makeBaseline("diag")],
    );

    expect(states.get("r4")?.restorableIds).toEqual([]);
    expect(states.get("r3")?.restorableIds).toEqual(["diag"]);
    expect(states.get("r3")?.items.get("diag")).toBe("restorable");
    expect(states.get("r3")?.items.get("siri")).toBe("none");
    expect(states.get("r1")?.restorableIds).toEqual([]);
    expect(states.get("r1")?.items.get("diag")).toBe("none");
  });
});

describe("groupByCategory", () => {
  it("keeps first-appearance order and groups later items with their category", () => {
    const items = [
      { id: "a", category: "telemetry" },
      { id: "b", category: "siri_ai" },
      { id: "c", category: "telemetry" },
      { id: "d", category: "background" },
    ];

    const groups = groupByCategory(items, (item) => item.category);

    expect(groups.map((group) => group.category)).toEqual([
      "telemetry",
      "siri_ai",
      "background",
    ]);
    expect(groups[0]!.items.map((item) => item.id)).toEqual(["a", "c"]);
    expect(groups[1]!.items.map((item) => item.id)).toEqual(["b"]);
  });

  it("returns no groups for an empty list", () => {
    expect(groupByCategory([], () => "telemetry")).toEqual([]);
  });
});
