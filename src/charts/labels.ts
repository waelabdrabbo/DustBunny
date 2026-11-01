/** The width a horizontal label may use inside a sunburst wedge. */
export function labelRoom(span: number, thickness: number, radius: number): number {
  if (span < 0.22 || thickness < 24) return 0;
  const chord = 2 * radius * Math.sin(Math.min(span, Math.PI) / 2);
  return Math.min(chord * 0.82, thickness * 2.1, 110);
}
