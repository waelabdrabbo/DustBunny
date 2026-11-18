export interface SelectionState {
  ids: number[];
  /** The row a Shift-click extends from. */
  anchor: number | null;
}

export const EMPTY_SELECTION: SelectionState = { ids: [], anchor: null };

export type SelectMode = "replace" | "extend" | "toggle";

/** Selected row ids in list order, or the focused row when nothing is selected. */
export function effectiveIds(
  state: SelectionState,
  order: readonly number[],
  focused: number | undefined,
): number[] {
  if (state.ids.length > 0) {
    const chosen = new Set(state.ids);
    return order.filter((id) => chosen.has(id));
  }
  return focused === undefined ? [] : [focused];
}

/**
 * Click semantics: a plain click replaces the selection, Shift extends from the
 * anchor, and Cmd/Ctrl toggles one row.
 */
export function selectRow(
  state: SelectionState,
  order: readonly number[],
  id: number,
  mode: SelectMode,
): SelectionState {
  if (mode === "toggle") {
    if (!state.ids.includes(id)) {
      return { ids: [...state.ids, id], anchor: id };
    }
    const ids = state.ids.filter((current) => current !== id);
    return {
      ids,
      anchor: state.anchor === id ? (ids[0] ?? null) : state.anchor,
    };
  }
  if (mode === "extend") {
    const from = state.anchor === null ? -1 : order.indexOf(state.anchor);
    const to = order.indexOf(id);
    if (from < 0 || to < 0) return { ids: [id], anchor: id };
    const start = Math.min(from, to);
    const end = Math.max(from, to);
    return { ids: order.slice(start, end + 1), anchor: state.anchor };
  }
  return { ids: [id], anchor: id };
}

export function selectAll(order: readonly number[]): SelectionState {
  return { ids: [...order], anchor: order[0] ?? null };
}

/** Drops ids the folder no longer lists, and moves the anchor when it goes. */
export function pruneSelection(
  state: SelectionState,
  order: readonly number[],
): SelectionState {
  if (state.ids.length === 0) return state;
  const present = new Set(order);
  const ids = state.ids.filter((id) => present.has(id));
  if (ids.length === state.ids.length) return state;
  const anchor =
    state.anchor !== null && present.has(state.anchor)
      ? state.anchor
      : (ids[0] ?? null);
  return { ids, anchor };
}
