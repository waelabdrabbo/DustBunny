export const chartPalettes = {
  dark: [
    "#F4B860",
    "#7AC7C4",
    "#B8A1F0",
    "#F28C7E",
    "#9CCB86",
    "#7FA7F5",
    "#E8A0C0",
    "#C7B299",
  ],
  light: [
    "#B06D00",
    "#1D7A78",
    "#6A54B8",
    "#BE4D3E",
    "#4F7F3D",
    "#3D63C7",
    "#A63C6E",
    "#786650",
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

export function luminance(hex: string): number {
  const [r, g, b] = hexToRgb(hex).map((channel) => {
    const value = channel / 255;
    return value <= 0.03928 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
  }) as [number, number, number];
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

export function inkFor(hex: string): string {
  return luminance(hex) > 0.45 ? "#101319" : "#F7F4EC";
}
