import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { latestRoot } from "./paths.mjs";

/**
 * @param {string} id
 * @param {boolean} pass
 * @param {{phase?: number, expected?: unknown, actual?: unknown, selector?: string,
 *          target?: string, detail?: string, skipped?: boolean}} [options]
 */
export function check(id, pass, options = {}) {
  return {
    id,
    phase: options.phase ?? 0,
    pass: Boolean(pass),
    skipped: Boolean(options.skipped),
    expected: options.expected ?? null,
    actual: options.actual ?? null,
    selector: options.selector ?? null,
    target: options.target ?? null,
    detail: options.detail ?? null,
  };
}

export function skipped(id, options = {}) {
  return check(id, false, { ...options, skipped: true });
}

export function summarize(checks, phase = 99) {
  const enforced = checks.filter(
    (item) => !item.skipped && item.phase <= phase,
  );
  return {
    total: checks.length,
    passed: enforced.filter((item) => item.pass).length,
    failed: enforced.filter((item) => !item.pass).length,
    skipped: checks.filter((item) => item.skipped).length,
    notYetEnforced: checks.filter((item) => !item.skipped && item.phase > phase)
      .length,
  };
}

export function writeResult(name, payload) {
  mkdirSync(latestRoot, { recursive: true });
  const body = {
    command: name,
    generatedAt: new Date().toISOString(),
    ...payload,
  };
  writeFileSync(
    join(latestRoot, `${name}.json`),
    `${JSON.stringify(body, null, 2)}\n`,
  );
  return join(latestRoot, `${name}.json`);
}
