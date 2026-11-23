/**
 * The chart's colour is a position, not a category: a cool gradient sampled
 * across the visible branches. It starts at the brand cyan, runs through
 * azure, indigo and violet, and ends at lavender, so a scan with many folders
 * never repeats a colour and the largest branch still reads as DustBunny.
 */
const gradientStops = [
  { hue: 209, chroma: 0.118 },
  { hue: 224, chroma: 0.118 },
  { hue: 239, chroma: 0.12 },
  { hue: 253, chroma: 0.12 },
  { hue: 266, chroma: 0.115 },
  { hue: 278, chroma: 0.1 },
  { hue: 288, chroma: 0.09 },
] as const;

/** Contrast against the card, brightest allowed per stop (light) or minimum (dark). */
const lightTargets = [5.15, 5.05, 5.0, 4.95, 4.95, 4.95, 4.95] as const;
const darkTargets = [6.6, 7.0, 7.4, 7.8, 8.0, 7.8, 7.4] as const;

/** Two cool neutrals: a folded remainder and space no file accounts for. */
export const chartNeutrals = {
  dark: { other: "#8a97a8", hidden: "#758397" },
  light: { other: "#5b6a80", hidden: "#69717e" },
} as const;

/** The card the chart is painted on; seams close against it, never darken it. */
export const chartSurfaces = {
  dark: "#181b20",
  light: "#ffffff",
} as const;

/** Used space no file accounts for is never given a hue of its own. */
export const hiddenFills = {
  dark: chartNeutrals.dark.hidden,
  light: chartNeutrals.light.hidden,
} as const;

export function chartSurface(theme: string): string {
  return theme === "light" ? chartSurfaces.light : chartSurfaces.dark;
}

export function hiddenFill(theme: string): string {
  return theme === "light" ? hiddenFills.light : hiddenFills.dark;
}

export function neutralFill(theme: string, slot: "other" | "hidden"): string {
  return theme === "light"
    ? chartNeutrals.light[slot]
    : chartNeutrals.dark[slot];
}

/** A remainder is dimmed so it still reads as a summary beside a shared hue. */
export const REMAINDER_ALPHA = 0.9;

/**
 * A branch's hue as it appears at a given depth.
 *
 * Every child steps toward white so the rings read as one family getting
 * lighter outward, the way a sunburst's nested detail is usually drawn.
 */
export function familyFill(base: string, level: number, theme: string): string {
  if (level <= 0) return base;
  const step = theme === "light" ? 0.12 : 0.14;
  return blendOver("#FFFFFF", base, Math.min(0.5, step * level));
}

/**
 * The base hue a chart node is painted with, before depth is applied.
 *
 * Hidden space and a generated remainder share the neutral slots because
 * neither is a folder with its own identity. Only real branches get a hue.
 */
export function chartBase(
  node: { id: number; is_other: boolean },
  branch: number,
  palette: readonly string[],
  theme: string,
): string {
  if (node.id < 0 && !node.is_other) return hiddenFill(theme);
  if (node.is_other || branch < 0) return neutralFill(theme, "other");
  return palette[branch] ?? palette[palette.length - 1] ?? "#0BB8CD";
}

const gradientCache = new Map<string, readonly string[]>();

/**
 * Sample the gradient once per branch count. Branch zero is the largest
 * folder, so it takes the green end; the tail walks toward lavender.
 */
export function paletteFor(theme: string, count: number): readonly string[] {
  const size = Math.max(1, Math.round(count));
  const key = `${theme}:${size}`;
  const cached = gradientCache.get(key);
  if (cached) return cached;
  const palette = Array.from({ length: size }, (_, index) =>
    gradientSample(theme, size === 1 ? 0 : index / (size - 1)),
  );
  gradientCache.set(key, palette);
  return palette;
}

function gradientSample(theme: string, t: number): string {
  const position = t * (gradientStops.length - 1);
  const left = Math.min(Math.floor(position), gradientStops.length - 2);
  const fraction = position - left;
  const start = gradientStops[left]!;
  const end = gradientStops[left + 1]!;
  const hue = start.hue + (end.hue - start.hue) * fraction;
  const chroma = start.chroma + (end.chroma - start.chroma) * fraction;
  const targets = theme === "light" ? lightTargets : darkTargets;
  const target =
    targets[left]! + (targets[left + 1]! - targets[left]!) * fraction;
  return fitToCard(theme, hue, chroma, target);
}

/**
 * Find the lightness whose fill meets the card's contrast target, pulling
 * chroma back into gamut first. Light takes the brightest passing value,
 * dark the dimmest, so neither theme washes out.
 */
function fitToCard(
  theme: string,
  hue: number,
  chroma: number,
  target: number,
): string {
  let width = chroma;
  const card = chartSurface(theme);
  for (let attempt = 0; attempt < 24; attempt += 1) {
    let lower = 0.3;
    let upper = 0.95;
    for (let step = 0; step < 36; step += 1) {
      const middle = (lower + upper) / 2;
      const ratio = contrastRatio(oklchToHex(middle, width, hue), card);
      if (theme === "light" ? ratio > target : ratio < target) {
        lower = middle;
      } else {
        upper = middle;
      }
    }
    const lightness = theme === "light" ? lower : upper;
    if (inGamut(lightness, width, hue) || width <= 0.02) {
      return oklchToHex(lightness, width, hue);
    }
    width -= 0.004;
  }
  return oklchToHex(0.6, 0.02, hue);
}

function oklchToHex(lightness: number, chroma: number, hue: number): string {
  const radians = (hue * Math.PI) / 180;
  return oklabToHex(
    lightness,
    chroma * Math.cos(radians),
    chroma * Math.sin(radians),
  );
}

function oklabToHex(lightness: number, a: number, b: number): string {
  const l = (lightness + 0.3963377774 * a + 0.2158037573 * b) ** 3;
  const m = (lightness - 0.1055613458 * a - 0.0638541728 * b) ** 3;
  const s = (lightness - 0.0894841775 * a - 1.291485548 * b) ** 3;
  const linear = [
    4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
    -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
    -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
  ];
  const channels = linear.map((value) => {
    const clipped = Math.max(0, Math.min(1, value));
    return clipped <= 0.0031308
      ? 12.92 * clipped
      : 1.055 * clipped ** (1 / 2.4) - 0.055;
  });
  return `#${channels
    .map((value) =>
      Math.round(value * 255)
        .toString(16)
        .padStart(2, "0"),
    )
    .join("")}`;
}

function inGamut(lightness: number, chroma: number, hue: number): boolean {
  const radians = (hue * Math.PI) / 180;
  const a = chroma * Math.cos(radians);
  const b = chroma * Math.sin(radians);
  const l = (lightness + 0.3963377774 * a + 0.2158037573 * b) ** 3;
  const m = (lightness - 0.1055613458 * a - 0.0638541728 * b) ** 3;
  const s = (lightness - 0.0894841775 * a - 1.291485548 * b) ** 3;
  const linear = [
    4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
    -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
    -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
  ];
  return linear.every((value) => value >= -0.002 && value <= 1.002);
}

const rgbCache = new Map<string, readonly [number, number, number]>();
const brightenCache = new Map<string, string>();
const inkCache = new Map<string, string>();

export function hexToRgb(hex: string): [number, number, number] {
  const cached = rgbCache.get(hex);
  if (cached) return [cached[0], cached[1], cached[2]];
  const value = hex.replace("#", "");
  const tuple: readonly [number, number, number] = [
    Number.parseInt(value.slice(0, 2), 16),
    Number.parseInt(value.slice(2, 4), 16),
    Number.parseInt(value.slice(4, 6), 16),
  ];
  rgbCache.set(hex, tuple);
  return [tuple[0], tuple[1], tuple[2]];
}

export function rgb(hex: string, alpha = 1): string {
  const cached = rgbCache.get(hex);
  const [r, g, b] = cached ?? hexToRgb(hex);
  return `rgba(${r}, ${g}, ${b}, ${alpha})`;
}

export function brighten(hex: string, factor = 1.2): string {
  const key = `${hex}:${factor}`;
  const cached = brightenCache.get(key);
  if (cached) return cached;
  const channels = hexToRgb(hex).map((channel) =>
    Math.min(255, Math.round(channel * factor)),
  );
  const result = `#${channels.map((channel) => channel.toString(16).padStart(2, "0")).join("")}`;
  brightenCache.set(key, result);
  return result;
}

export function luminance(hex: string): number {
  const [r, g, b] = hexToRgb(hex).map((channel) => {
    const value = channel / 255;
    return value <= 0.03928 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
  }) as [number, number, number];
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

export function contrastRatio(a: string, b: string): number {
  const first = luminance(a);
  const second = luminance(b);
  const lighter = Math.max(first, second);
  const darker = Math.min(first, second);
  return (lighter + 0.05) / (darker + 0.05);
}

export function blendOver(hex: string, surface: string, alpha: number): string {
  const fill = hexToRgb(hex);
  const base = hexToRgb(surface);
  const mixed = fill.map((channel, index) =>
    Math.round(channel * alpha + base[index]! * (1 - alpha)),
  );
  return `#${mixed.map((channel) => channel.toString(16).padStart(2, "0")).join("")}`;
}

const CHART_INK_DARK = "#000000";
const CHART_INK_LIGHT = "#FFFFFF";

/** The label ink with the higher contrast on a fill, not a luminance guess. */
export function inkFor(hex: string): string {
  const cached = inkCache.get(hex);
  if (cached) return cached;
  const ink =
    contrastRatio(hex, CHART_INK_DARK) >= contrastRatio(hex, CHART_INK_LIGHT)
      ? CHART_INK_DARK
      : CHART_INK_LIGHT;
  inkCache.set(hex, ink);
  return ink;
}

/** Canvas cannot read CSS custom properties; these mirror the theme tokens. */
export const chartCenterInks = {
  dark: {
    disc: "#111316",
    title: "#f0f2f5",
    meta: "#98a0ad",
    ring: "rgba(240, 242, 245, 0.14)",
  },
  light: {
    disc: "#f6f7f9",
    title: "#0d203a",
    meta: "#525d6d",
    ring: "rgba(13, 32, 58, 0.12)",
  },
} as const;

export function centerInks(theme: string) {
  return theme === "light" ? chartCenterInks.light : chartCenterInks.dark;
}
