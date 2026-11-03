/**
 * One hue per category. Slot zero is the app's accent, so the largest branch
 * always reads as DustBunny rather than as a random chart colour.
 */
export const chartPalette = [
  "#26825C",
  "#BE4FA1",
  "#E3BA2D",
  "#FF8C6E",
  "#FF3659",
  "#408596",
  "#C6241D",
] as const;

export const chartPalettes = {
  dark: chartPalette,
  light: chartPalette,
} as const;

/** Used space no file accounts for is never given a hue of its own. */
export const hiddenFills = {
  dark: "#46514B",
  light: "#C3CBC6",
} as const;

export function hiddenFill(theme: string): string {
  return theme === "light" ? hiddenFills.light : hiddenFills.dark;
}

/** A remainder is dimmed so it still reads as a summary beside a shared hue. */
export const REMAINDER_ALPHA = 0.9;

/**
 * A branch's hue as it appears at a given depth.
 *
 * Children are brighter variations of their parent, never a new category and
 * never darker: each ring steps one shade toward white so the eye can follow a
 * family inward without re-reading the legend.
 */
export function familyFill(base: string, level: number, theme: string): string {
  if (level <= 0) return base;
  const step = theme === "light" ? 0.12 : 0.16;
  return blendOver("#FFFFFF", base, Math.min(0.55, step * level));
}

/**
 * The base hue a chart node is painted with, before depth is applied.
 *
 * Hidden space stays neutral because no file accounts for it, and a generated
 * remainder borrows the palette's last slot so it reads as a summary instead of
 * as another folder. Only real branches get their own hue.
 */
export function chartBase(
  node: { id: number; is_other: boolean },
  branch: number,
  palette: readonly string[],
  theme: string,
): string {
  if (node.id < 0 && !node.is_other) return hiddenFill(theme);
  if (node.is_other || branch < 0) {
    return palette[palette.length - 1] ?? palette[0] ?? "#26825C";
  }
  return palette[branch % palette.length] ?? palette[0] ?? "#26825C";
}

export function paletteFor(theme: string): readonly string[] {
  return theme === "light" ? chartPalettes.light : chartPalettes.dark;
}

export function hexToRgb(hex: string): [number, number, number] {
  const value = hex.replace("#", "");
  return [
    Number.parseInt(value.slice(0, 2), 16),
    Number.parseInt(value.slice(2, 4), 16),
    Number.parseInt(value.slice(4, 6), 16),
  ];
}

export function rgb(hex: string, alpha = 1): string {
  const [r, g, b] = hexToRgb(hex);
  return `rgba(${r}, ${g}, ${b}, ${alpha})`;
}

export function brighten(hex: string, factor = 1.2): string {
  const channels = hexToRgb(hex).map((channel) =>
    Math.min(255, Math.round(channel * factor)),
  );
  return `#${channels
    .map((channel) => channel.toString(16).padStart(2, "0"))
    .join("")}`;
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
  const mixed = fill.map((channel, index) => Math.round(channel * alpha + base[index]! * (1 - alpha)));
  return `#${mixed.map((channel) => channel.toString(16).padStart(2, "0")).join("")}`;
}

const CHART_INK_DARK = "#000000";
const CHART_INK_LIGHT = "#FFFFFF";

/** The label ink with the higher contrast on a fill, not a luminance guess. */
export function inkFor(hex: string): string {
  return contrastRatio(hex, CHART_INK_DARK) >= contrastRatio(hex, CHART_INK_LIGHT)
    ? CHART_INK_DARK
    : CHART_INK_LIGHT;
}
