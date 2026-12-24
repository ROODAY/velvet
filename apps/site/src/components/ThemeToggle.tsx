"use client";
import { useState } from "react";
import { IconButton, ListItemIcon, ListItemText, Menu, MenuItem, Tooltip } from "@mui/material";
import { useColorScheme } from "@mui/material/styles";
import DarkModeOutlined from "@mui/icons-material/DarkModeOutlined";
import LightModeOutlined from "@mui/icons-material/LightModeOutlined";
import SettingsBrightnessOutlined from "@mui/icons-material/SettingsBrightnessOutlined";
import Check from "@mui/icons-material/Check";

type Mode = "system" | "light" | "dark";
const OPTIONS: { mode: Mode; label: string; icon: React.ReactNode }[] = [
  { mode: "system", label: "System", icon: <SettingsBrightnessOutlined /> },
  { mode: "light", label: "Light", icon: <LightModeOutlined /> },
  { mode: "dark", label: "Dark", icon: <DarkModeOutlined /> },
];

/** System / light / dark, remembered in localStorage by MUI (read back before paint by InitColorSchemeScript). */
export function ThemeToggle() {
  const { mode, setMode } = useColorScheme();
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  // `mode` is undefined until mounted; show the system icon until then.
  const current = OPTIONS.find((o) => o.mode === mode) ?? OPTIONS[0];
  return (
    <>
      <Tooltip title="Theme">
        <IconButton
          aria-label={`Theme: ${current.label}`}
          aria-haspopup="menu"
          aria-expanded={anchor ? "true" : undefined}
          onClick={(e) => setAnchor(e.currentTarget)}
          color="inherit"
        >
          {current.icon}
        </IconButton>
      </Tooltip>
      <Menu anchorEl={anchor} open={anchor !== null} onClose={() => setAnchor(null)} anchorOrigin={{ vertical: "bottom", horizontal: "right" }} transformOrigin={{ vertical: "top", horizontal: "right" }}>
        {OPTIONS.map((o) => (
          <MenuItem
            key={o.mode}
            selected={o.mode === mode}
            onClick={() => {
              setMode(o.mode);
              setAnchor(null);
            }}
          >
            <ListItemIcon>{o.icon}</ListItemIcon>
            <ListItemText>{o.label}</ListItemText>
            {o.mode === mode && <Check fontSize="small" sx={{ ml: 2 }} />}
          </MenuItem>
        ))}
      </Menu>
    </>
  );
}
