import { Box, IconButton, Typography } from "@mui/material";
import { Icon } from "./Icon";

function Logo() {
  return (
    <svg width="28" height="28" viewBox="0 0 28 28" aria-hidden="true">
      <circle cx="14" cy="14" r="12" fill="none" stroke="currentColor" strokeWidth="2.5" />
      <path d="M8.5 14.5l3.8 3.8 7.2-7.6" fill="none" stroke="currentColor" strokeWidth="2.5" strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  );
}

export function TopBar({ onMenu }: { onMenu: () => void }) {
  return (
    <Box component="header" sx={{ height: 48, display: "flex", alignItems: "center", px: 1, gap: 0.5, flexShrink: 0 }}>
      <IconButton aria-label="Main menu" onClick={onMenu}>
        <Icon name="menu" />
      </IconButton>
      <Box sx={{ display: "flex", alignItems: "center", gap: 1, color: "primary.main", ml: 0.5 }}>
        <Logo />
        <Typography component="span" sx={{ fontSize: 20, color: "text.primary" }}>
          Prio
        </Typography>
      </Box>
      <Box sx={{ flex: 1 }} />
      {/* Task 10 wires the real sync status here. */}
      <IconButton aria-label="Sync status">
        <Icon name="cloud" />
      </IconButton>
      <IconButton aria-label="Settings">
        <Icon name="settings" />
      </IconButton>
    </Box>
  );
}
