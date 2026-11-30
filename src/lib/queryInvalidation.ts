import type { QueryClient, QueryKey } from "@tanstack/react-query";

/** Leading-plus-trailing window for coalesced invalidations. */
const WINDOW_MS = 400;

interface Queued {
  queryKey: QueryKey;
  /** Every caller was a progress tick: let a fetch already running finish. */
  keepRunning: boolean;
}

export interface InvalidateOptions {
  /**
   * Leave a fetch already in flight alone instead of cancelling it and
   * starting over. A stream of ticks would otherwise abandon every walk the
   * backend started and never let one land.
   */
  keepRunning?: boolean;
}

interface Pending {
  keys: Map<string, Queued>;
  timer: ReturnType<typeof setTimeout> | null;
  lastRun: number;
}

const pendingByClient = new WeakMap<QueryClient, Pending>();

function stateFor(client: QueryClient): Pending {
  const existing = pendingByClient.get(client);
  if (existing) return existing;
  const created: Pending = { keys: new Map(), timer: null, lastRun: 0 };
  pendingByClient.set(client, created);
  return created;
}

function run(client: QueryClient, state: Pending) {
  state.timer = null;
  state.lastRun = Date.now();
  const keys = [...state.keys.values()];
  state.keys.clear();
  for (const { queryKey, keepRunning } of keys) {
    if (keepRunning) {
      void client.invalidateQueries({ queryKey }, { cancelRefetch: false });
    } else {
      void client.invalidateQueries({ queryKey });
    }
  }
}

function queue(state: Pending, queryKey: QueryKey, keepRunning = false) {
  const id = JSON.stringify(queryKey);
  const existing = state.keys.get(id);
  state.keys.set(id, {
    queryKey,
    keepRunning: keepRunning && (existing?.keepRunning ?? true),
  });
}

/**
 * Invalidate a query now, then at most once per window while callers keep
 * asking. The trailing pass is what makes a burst of events land as one
 * refetch instead of a refetch per event.
 */
export function invalidateSoon(client: QueryClient, queryKey: QueryKey) {
  const state = stateFor(client);
  const now = Date.now();
  if (now - state.lastRun >= WINDOW_MS) {
    queue(state, queryKey);
    run(client, state);
    return;
  }
  queue(state, queryKey);
  if (state.timer) return;
  const wait = Math.max(0, state.lastRun + WINDOW_MS - now);
  state.timer = setTimeout(() => run(client, state), wait);
}

export function invalidateSoonMany(
  client: QueryClient,
  queryKeys: readonly QueryKey[],
  options: InvalidateOptions = {},
) {
  if (queryKeys.length === 0) return;
  const state = stateFor(client);
  for (const queryKey of queryKeys) {
    queue(state, queryKey, options.keepRunning);
  }
  const now = Date.now();
  if (now - state.lastRun >= WINDOW_MS) {
    run(client, state);
    return;
  }
  if (state.timer) return;
  const wait = Math.max(0, state.lastRun + WINDOW_MS - now);
  state.timer = setTimeout(() => run(client, state), wait);
}

/** Run any coalesced invalidation immediately, e.g. before a forced refetch. */
export function flushInvalidations(client: QueryClient) {
  const state = pendingByClient.get(client);
  if (!state) return;
  if (state.timer) {
    clearTimeout(state.timer);
    state.timer = null;
  }
  if (state.keys.size > 0) run(client, state);
}

/** Drop a scheduled pass without running it, for teardown. */
export function discardInvalidations(client: QueryClient) {
  const state = pendingByClient.get(client);
  if (!state?.timer) return;
  clearTimeout(state.timer);
  state.timer = null;
  state.keys.clear();
}
