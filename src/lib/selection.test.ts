import { describe, expect, it } from "vitest";
import {
  EMPTY_SELECTION,
  effectiveIds,
  pruneSelection,
  selectAll,
  selectRow,
} from "./selection";

const order = [10, 20, 30, 40, 50];

describe("selectRow", () => {
  it("replaces the selection on a plain click", () => {
    const state = selectRow({ ids: [10], anchor: 10 }, order, 40, "replace");
    expect(state).toEqual({ ids: [40], anchor: 40 });
  });

  it("extends from the anchor in both directions", () => {
    const down = selectRow({ ids: [20], anchor: 20 }, order, 40, "extend");
    expect(down.ids).toEqual([20, 30, 40]);
    expect(down.anchor).toBe(20);

    const up = selectRow({ ids: [20], anchor: 20 }, order, 10, "extend");
    expect(up.ids).toEqual([10, 20]);
  });

  it("falls back to a single row when the anchor left the list", () => {
    const state = selectRow({ ids: [99], anchor: 99 }, order, 30, "extend");
    expect(state).toEqual({ ids: [30], anchor: 30 });
  });

  it("toggles one row without touching the anchor", () => {
    const added = selectRow({ ids: [10, 20], anchor: 10 }, order, 40, "toggle");
    expect(added).toEqual({ ids: [10, 20, 40], anchor: 40 });

    const removed = selectRow(added, order, 20, "toggle");
    expect(removed).toEqual({ ids: [10, 40], anchor: 40 });
  });

  it("moves the anchor when the anchored row is deselected", () => {
    const state = selectRow({ ids: [10, 20], anchor: 10 }, order, 10, "toggle");
    expect(state).toEqual({ ids: [20], anchor: 20 });
  });

  it("selects everything without changing the anchor's meaning", () => {
    expect(selectAll(order)).toEqual({ ids: order, anchor: 10 });
  });
});

describe("effectiveIds", () => {
  it("returns the selection in list order", () => {
    const ids = effectiveIds({ ids: [40, 10], anchor: 40 }, order, 30);
    expect(ids).toEqual([10, 40]);
  });

  it("falls back to the focused row", () => {
    expect(effectiveIds(EMPTY_SELECTION, order, 30)).toEqual([30]);
    expect(effectiveIds(EMPTY_SELECTION, order, undefined)).toEqual([]);
  });
});

describe("pruneSelection", () => {
  it("keeps a selection the new listing still contains", () => {
    const state = { ids: [10, 20], anchor: 10 };
    expect(pruneSelection(state, order)).toBe(state);
  });

  it("drops rows the folder no longer lists", () => {
    expect(pruneSelection({ ids: [10, 20], anchor: 20 }, [10, 30])).toEqual({
      ids: [10],
      anchor: 10,
    });
  });

  it("clears the anchor when nothing survives", () => {
    expect(pruneSelection({ ids: [99], anchor: 99 }, order)).toEqual({
      ids: [],
      anchor: null,
    });
  });
});
