/** A Material Symbols glyph (self-hosted variable font, ligature names). Decorative: hidden from assistive tech. */
export function Icon({ name, size = 24 }: { name: string; size?: number }) {
  return (
    <span
      aria-hidden="true"
      style={{
        fontFamily: '"Material Symbols Outlined Variable"',
        fontWeight: 400,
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
