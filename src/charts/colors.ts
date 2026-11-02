export const chartPalettes = {
  dark: [
    "#7900FF",
    "#7AC7C4",
    "#E0A458",
    "#F28C7E",
    "#A8A29A",
    "#6F6A62",
  ],
  light: [
    "#7900FF",
    "#1D7A78",
    "#9E5F00",
    "#B4493C",
    "#6F6A62",
    "#9A948B",
  ],
} as const;

export type ChartTheme = keyof typeof chartPalettes;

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

const CHART_INK_DARK = "#101319";
const CHART_INK_LIGHT = "#F7F7F7";

/** The label ink with the higher contrast on a fill, not a luminance guess. */
export function inkFor(hex: string): string {
  return contrastRatio(hex, CHART_INK_DARK) >= contrastRatio(hex, CHART_INK_LIGHT)
    ? CHART_INK_DARK
    : CHART_INK_LIGHT;
}
