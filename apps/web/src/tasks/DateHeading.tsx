import { Typography } from "@mui/material";
import type { Heading } from "../core/generated/Heading";
import { headingLabel } from "../lib/dateLabels";

/** A date, deadline or priority group's title: plain text in document order, not focusable. */
export function DateHeading({ heading, now, tz }: { heading: Heading; now: Date; tz: string }) {
  const label = headingLabel(heading, now, tz);
  return (
    <Typography
      data-flip-id={`heading:${JSON.stringify(heading)}`}
      data-testid="date-heading"
      sx={{ pl: 2, pt: 1.5, pb: 0.5, fontSize: 12, fontWeight: 500, color: heading === "Past" ? "error.main" : heading === "Today" ? "primary.main" : "text.secondary" }}
    >
      {label}
    </Typography>
  );
}
