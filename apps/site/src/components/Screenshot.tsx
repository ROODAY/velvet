"use client";
import Image, { type StaticImageData } from "next/image";
import { Box, type SxProps, type Theme } from "@mui/material";

const fade = { transition: "opacity 400ms ease", "@media (prefers-reduced-motion: reduce)": { transition: "none" } };

/**
 * The light and dark versions of a screenshot, stacked; the colour-scheme class on <html> picks one, and switching
 * themes cross-fades them. Only the light image carries the alt text, so screen readers announce it once.
 */
export function Screenshot({ light, dark, alt, sizes, priority, sx }: { light: StaticImageData; dark: StaticImageData; alt: string; sizes: string; priority?: boolean; sx?: SxProps<Theme> }) {
  return (
    <Box sx={[{ position: "relative", overflow: "hidden", "& img": { display: "block", width: "100%", height: "auto" } }, ...(Array.isArray(sx) ? sx : [sx])]}>
      <Box sx={(t) => ({ ...fade, opacity: 1, ...t.applyStyles("dark", { opacity: 0 }) })}>
        <Image src={light} alt={alt} sizes={sizes} priority={priority} placeholder="empty" />
      </Box>
      <Box sx={(t) => ({ ...fade, position: "absolute", inset: 0, opacity: 0, ...t.applyStyles("dark", { opacity: 1 }) })} aria-hidden>
        <Image src={dark} alt="" sizes={sizes} priority={priority} placeholder="empty" />
      </Box>
    </Box>
  );
}
