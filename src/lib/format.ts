import { clsx, type ClassValue } from "clsx";

export function cn(...inputs: ClassValue[]): string {
  return clsx(inputs);
}

const UNITS = ["B", "KB", "MB", "GB", "TB", "PB"] as const;

// Intl formatter construction is expensive (tens of microseconds), and long
// lists format thousands of rows per mount. Locale/option shapes are few, so
// share one formatter per shape.
const numberFormats = new Map<string, Intl.NumberFormat>();
const dateFormats = new Map<string, Intl.DateTimeFormat>();
const relativeFormats = new Map<string, Intl.RelativeTimeFormat>();

/** A flat options object as a cache key, without a JSON pass per call. */
function optionsKey(options: object): string {
  let key = "";
  for (const name in options) {
    key += `${name}=${String((options as Record<string, unknown>)[name])};`;
  }
  return key;
}

function numberFormat(
  locale: string,
  options: Intl.NumberFormatOptions,
): Intl.NumberFormat {
  const key = `${locale}\u0000${optionsKey(options)}`;
  const cached = numberFormats.get(key);
  if (cached) return cached;
  const format = new Intl.NumberFormat(locale, options);
  numberFormats.set(key, format);
  return format;
}

function dateFormat(
  locale: string,
  options: Intl.DateTimeFormatOptions,
): Intl.DateTimeFormat {
  const key = `${locale}\u0000${optionsKey(options)}`;
  const cached = dateFormats.get(key);
  if (cached) return cached;
  const format = new Intl.DateTimeFormat(locale, options);
  dateFormats.set(key, format);
  return format;
}

/** Keep a numeric/technical string LTR inside RTL sentences. */
export function ltr(text: string): string {
  return `\u2066${text}\u2069`;
}

/** Keep a sign and its figure in one LTR run, so the sign leads in RTL text too. */
export function signedText(sign: string, text: string): string {
  return sign ? ltr(`${sign}${text}`) : text;
}

/** A value rounded to the number of fraction digits it will be shown with. */
function roundTo(value: number, digits: number): number {
  const scale = 10 ** digits;
  return Math.round(value * scale) / scale;
}

export function formatBytes(
  bytes: number,
  locale = "en",
  options: { digits?: number; compact?: boolean } = {},
): string {
  if (!Number.isFinite(bytes) || bytes <= 0) {
    return ltr(`0 ${UNITS[0]}`);
  }
  let value = bytes;
  let unit = 0;
  let digits = 0;
  // A value that rounds up to the next unit's threshold crosses it too, so a
  // size never reads "1,000 KB".
  for (;;) {
    digits =
      options.digits ??
      (value >= 100 ? 0 : value >= 10 ? 1 : unit === 0 ? 0 : 2);
    const rounded = roundTo(value, digits);
    if (rounded < 1000 || unit === UNITS.length - 1) {
      value = rounded;
      break;
    }
    value /= 1000;
    unit += 1;
  }
  const nf = numberFormat(locale, {
    maximumFractionDigits: digits,
    minimumFractionDigits: 0,
  });
  return ltr(`${nf.format(value)} ${UNITS[unit]}`);
}

export function formatPercent(
  fraction: number,
  locale = "en",
  digits = 1,
): string {
  if (!Number.isFinite(fraction)) return "0%";
  return ltr(
    numberFormat(locale, {
      style: "percent",
      maximumFractionDigits: digits,
      minimumFractionDigits: 0,
    }).format(fraction),
  );
}

export function formatCount(value: number, locale = "en"): string {
  return ltr(numberFormat(locale, { maximumFractionDigits: 0 }).format(value));
}

export function formatDate(
  iso: string | null | undefined,
  locale = "en",
  options: Intl.DateTimeFormatOptions = {
    year: "numeric",
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  },
): string {
  if (!iso) return "—";
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return iso;
  return dateFormat(locale, options).format(date);
}

function relativeFormat(locale: string): Intl.RelativeTimeFormat {
  const cached = relativeFormats.get(locale);
  if (cached) return cached;
  const format = new Intl.RelativeTimeFormat(locale, { numeric: "auto" });
  relativeFormats.set(locale, format);
  return format;
}

export function formatRelative(
  iso: string | null | undefined,
  locale = "en",
): string {
  if (!iso) return "—";
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return iso;
  return formatRelativeEpoch(date.getTime() / 1000, locale);
}

export function formatRelativeEpoch(
  epochSeconds: number,
  locale = "en",
): string {
  if (!Number.isFinite(epochSeconds) || epochSeconds <= 0) return "—";
  const diffSeconds = Math.round(epochSeconds - Date.now() / 1000);
  const rtf = relativeFormat(locale);
  const abs = Math.abs(diffSeconds);
  if (abs < 60) return rtf.format(diffSeconds, "second");
  if (abs < 3600) return rtf.format(Math.round(diffSeconds / 60), "minute");
  if (abs < 86400) return rtf.format(Math.round(diffSeconds / 3600), "hour");
  if (abs < 86400 * 30)
    return rtf.format(Math.round(diffSeconds / 86400), "day");
  if (abs < 86400 * 365)
    return rtf.format(Math.round(diffSeconds / (86400 * 30)), "month");
  return rtf.format(Math.round(diffSeconds / (86400 * 365)), "year");
}

export function formatDuration(ms: number): string {
  if (!Number.isFinite(ms) || ms < 0) return "—";
  const wholeMs = Math.round(ms);
  if (wholeMs < 1000) return ltr(`${wholeMs} ms`);
  // Choose the unit from the rounded value, so 59.96 s reads as 1m 00s
  // instead of 60.0 s.
  const tenths = Math.round(ms / 100);
  if (tenths < 600) return ltr(`${(tenths / 10).toFixed(1)} s`);
  const seconds = Math.round(ms / 1000);
  const minutes = Math.floor(seconds / 60);
  const rest = seconds % 60;
  return ltr(`${minutes}m ${rest.toString().padStart(2, "0")}s`);
}

export function formatSpeed(filesPerSecond: number, locale = "en"): string {
  return ltr(
    `${numberFormat(locale, { maximumFractionDigits: 0 }).format(Math.round(filesPerSecond))}/s`,
  );
}

/** Memory in binary units, so a 16 GB computer reads as 16 GB. */
export function formatMemory(bytes: number, locale = "en"): string {
  const megabytes = Math.max(0, Number.isFinite(bytes) ? bytes : 0) / 1024 ** 2;
  const rounded = Math.round(megabytes);
  if (rounded < 1000) return ltr(`${formatDigits(rounded, 0, locale)} MB`);
  return ltr(`${formatDigits(megabytes / 1024, 1, locale)} GB`);
}

function formatDigits(value: number, digits: number, locale: string): string {
  return numberFormat(locale, { maximumFractionDigits: digits }).format(value);
}

/** A transfer rate; a trickle reads as "<1 KB/s" instead of flickering. */
export function formatRate(bytesPerSecond: number, locale = "en"): string {
  if (!Number.isFinite(bytesPerSecond) || bytesPerSecond <= 0) {
    return ltr("0 KB/s");
  }
  if (bytesPerSecond < 1000) return ltr("<1 KB/s");
  return ltr(`${formatBytes(bytesPerSecond, locale)}/s`);
}

export function formatCelsius(celsius: number, locale = "en"): string {
  return ltr(`${formatDigits(celsius, 0, locale)}°C`);
}

/** The two largest units of a running time, e.g. "5 days, 7 hours". */
export function formatUptime(seconds: number, locale = "en"): string {
  const minutes = Math.max(0, Math.floor(seconds / 60));
  const days = Math.floor(minutes / 1440);
  const hours = Math.floor((minutes % 1440) / 60);
  const parts: [number, string][] =
    days > 0
      ? [
          [days, "day"],
          [hours, "hour"],
        ]
      : [
          [hours, "hour"],
          [minutes % 60, "minute"],
        ];
  const shown = parts.filter(([value]) => value > 0);
  return new Intl.ListFormat(locale, { type: "unit", style: "long" }).format(
    (shown.length > 0 ? shown : [[0, "minute"] as [number, string]]).map(
      ([value, unit]) =>
        numberFormat(locale, {
          style: "unit",
          unit,
          unitDisplay: "long",
        }).format(value),
    ),
  );
}

export function shortName(name: string): string {
  const clean = name.replace(/[\\/]+$/, "");
  const parts = clean.split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] || name;
}

/** A path segment without trailing separators; a bare `/` stays as it is. */
export function trimSeparators(label: string): string {
  return label.replace(/[\\/]+$/, "") || label;
}

export function parentPath(path: string): string {
  const clean = path.replace(/[\\/]+$/, "");
  const index = Math.max(clean.lastIndexOf("/"), clean.lastIndexOf("\\"));
  if (index < 0) return "";
  if (index === 0) return clean.slice(0, 1);
  return clean.slice(0, index);
}

export function compactPath(path: string, max = 56): string {
  if (path.length <= max) return path;
  const absolute = /^[\\/]/.test(path);
  const parts = path.split(/[\\/]+/).filter(Boolean);
  if (parts.length <= 2) return path;
  const first = parts[0] ?? "";
  const last = parts.slice(-2).join("/");
  return `${absolute ? "/" : ""}${first}/…/${last}`;
}

function pathSegments(path: string): string[] {
  return path.split(/[\\/]+/).filter(Boolean);
}

/**
 * Whether `path` is `dir` itself or inside it. Whole segments are compared, so
 * `…/Library Cache` is not inside `…/Library`, and either separator counts.
 */
export function isUnder(path: string, dir: string): boolean {
  if (!path || !dir) return false;
  const dirParts = pathSegments(dir);
  const pathParts = pathSegments(path);
  if (dirParts.length > pathParts.length) return false;
  return dirParts.every((part, index) => part === pathParts[index]);
}

/** A path with the home directory folded to `~`, so a location stays short. */
export function tildePath(
  path: string,
  home: string | null | undefined,
): string {
  if (!home || !path) return path;
  if (!isUnder(path, home)) return path;
  const rest = pathSegments(path).slice(pathSegments(home).length).join("/");
  return rest ? `~/${rest}` : "~";
}

export function percentOf(value: number, total: number): number {
  if (!total) return 0;
  return Math.min(1, Math.max(0, value / total));
}

export function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

export function dirForLocale(locale: string): "rtl" | "ltr" {
  return ["ar", "he", "fa", "ur"].some((prefix) =>
    locale.toLowerCase().startsWith(prefix),
  )
    ? "rtl"
    : "ltr";
}

export function pluralize(count: number, one: string, other: string): string {
  return count === 1 ? one : other;
}
