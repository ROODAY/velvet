import { Box, Dialog, DialogContent, DialogTitle, IconButton, Typography } from "@mui/material";
import { Icon } from "../app/Icon";
import { SHORTCUTS } from "./shortcuts";

export function ShortcutsDialog({ open, onClose }: { open: boolean; onClose(): void }) {
  return (
    <Dialog open={open} onClose={onClose} scroll="paper" aria-labelledby="shortcuts-title" slotProps={{ paper: { sx: { width: 480, maxWidth: "100%", borderRadius: 3 } } }}>
      <DialogTitle id="shortcuts-title" sx={{ display: "flex", alignItems: "center", fontSize: 20 }}>
        <Box component="span" sx={{ flex: 1 }}>
          Keyboard shortcuts
        </Box>
        <IconButton aria-label="Close" onClick={onClose} size="small">
          <Icon name="close" size={20} />
        </IconButton>
      </DialogTitle>
      <DialogContent>
        {SHORTCUTS.map((section) => (
          <Box key={section.title} component="section" aria-label={section.title} sx={{ mb: 2 }}>
            <Typography component="h3" sx={{ fontSize: 12, fontWeight: 500, mb: 0.5 }}>
              {section.title}
            </Typography>
            {section.items.map((item) => (
              <Box key={item.label} sx={{ display: "flex", justifyContent: "space-between", gap: 2, py: 0.75, borderBottom: "1px solid", borderColor: "divider", fontSize: 12 }}>
                <span>{item.label}</span>
                <span>{item.keys}</span>
              </Box>
            ))}
          </Box>
        ))}
      </DialogContent>
    </Dialog>
  );
}
