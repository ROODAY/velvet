/** A Material Symbols glyph (self-hosted variable font with the FILL axis, ligature names). Decorative: hidden from assistive tech. */
export function Icon({ name, size = 24, fill = false }: { name: string; size?: number; fill?: boolean }) {
  return (
    <span
      aria-hidden="true"
      style={{
        fontFamily: '"Material Symbols Outlined Variable"',
        fontWeight: 400,
        fontVariationSettings: fill ? '"FILL" 1' : '"FILL" 0',
        fontSize: size,
        lineHeight: 1,
        fontFeatureSettings: '"liga"',
        letterSpacing: "normal",
        textTransform: "none",
        whiteSpace: "nowrap",
        display: "inline-block",
        userSelect: "none",
      }}
    >
      {name}
    </span>
  );
}
