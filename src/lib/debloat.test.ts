import { describe, expect, it } from "vitest";
import {
  filterTweaks,
  pendingCount,
  presetSelection,
  recommendedSelection,
  sameSelection,
  selectionRequests,
  setTweakEnabled,
  toggleTweak,
} from "./debloat";
import type { DebloatPreset, DebloatTweak } from "./types";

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
});
