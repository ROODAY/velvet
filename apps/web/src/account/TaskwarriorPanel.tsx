import { Box, Typography } from "@mui/material";
import { CopyButton } from "./CopyButton";

/** One Taskwarrior setting: its name, its value and Copy. */
export function Setting({ name, value }: { name: string; value: string }) {
  return (
    <Box component="li" sx={{ display: "flex", alignItems: "center", gap: 1 }}>
      <Box sx={{ flex: 1, minWidth: 0 }}>
        <Typography variant="body2" sx={{ fontFamily: "monospace" }}>
          {name}
        </Typography>
        <Typography variant="body2" color="text.secondary" sx={{ fontFamily: "monospace", overflowWrap: "anywhere" }}>
          {value}
        </Typography>
      </Box>
      <CopyButton text={value} />
    </Box>
  );
}
