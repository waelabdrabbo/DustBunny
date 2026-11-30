const KNOWN = new Set([
  "permission_denied",
  "not_found",
  "invalid_path",
  "io",
  "busy",
  "remote",
  "ssh",
  "data_corrupt",
  "unsupported_format",
]);

/** The sentence key for a failed scan, chosen by its error code. */
export function scanFailureKey(code: string | null | undefined): string {
  return `scan.failure.${code && KNOWN.has(code) ? code : "generic"}`;
}
