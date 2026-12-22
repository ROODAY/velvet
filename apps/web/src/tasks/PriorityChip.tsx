import { useTheme } from "@mui/material";
import { Icon } from "../app/Icon";
import { isOwnPriority, priorityColour, priorityLabel } from "../lib/priority";
import "./chips.css";

/**
 * A task's priority: a filled flag and "High", "Medium" or "Low" in its colour; one of the user's own (Taskwarrior) has
 * an outlined flag and its own text, in the grey of the line it is on.
 */
export function PriorityChip({ priority }: { priority: string }) {
  const colour = priorityColour(useTheme().custom.priority, priority);
  const label = priorityLabel(priority);
  const own = isOwnPriority(priority);
  return (
    <span className="velvet-chip" data-testid="priority-chip" role="img" aria-label={`Priority ${own ? label : label.toLowerCase()}`} style={colour === undefined ? undefined : { color: colour, borderColor: colour }}>
      <Icon name="flag" fill={!own} size={14} />
      <span className="velvet-chip-text">{label}</span>
    </span>
  );
}
