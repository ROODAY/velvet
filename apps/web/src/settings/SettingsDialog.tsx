import { Box, Button, Dialog, DialogActions, DialogContent, DialogTitle, MenuItem, TextField, Typography } from "@mui/material";
import { syncText, useNow } from "../app/SyncStatus";
import { useEngine, useSyncState } from "../state/EngineProvider";
import { usePrefs, type Prefs } from "../state/prefs";
import { ImportExport } from "./ImportExport";
import { KeyPanel } from "./KeyPanel";

const clock = (minutes: number): string => {
  const h = Math.floor(minutes / 60);
  return `${h % 12 || 12}:${String(minutes % 60).padStart(2, "0")} ${h < 12 ? "AM" : "PM"}`;
};

const OFF = "off";
const REMINDER_CHOICES = [6, 7, 8, 9, 10, 11, 12, 15, 18, 20].map((h) => h * 60);

function Section({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <Box component="section" aria-label={title} sx={{ display: "flex", flexDirection: "column", gap: 1.5 }}>
      <Typography component="h3" variant="subtitle2" color="text.secondary">
        {title}
      </Typography>
      {children}
    </Box>
  );
}

export function SettingsDialog({ open, onClose }: { open: boolean; onClose(): void }) {
  const engine = useEngine();
  const state = useSyncState();
  const now = useNow();
  const [prefs, setPrefs] = usePrefs();
  const choices = prefs.reminderMinutes !== null && !REMINDER_CHOICES.includes(prefs.reminderMinutes) ? [...REMINDER_CHOICES, prefs.reminderMinutes].sort((a, b) => a - b) : REMINDER_CHOICES;

  return (
    <Dialog open={open} onClose={onClose} fullWidth maxWidth="sm" aria-labelledby="settings-title">
      <DialogTitle id="settings-title">Settings</DialogTitle>
      <DialogContent sx={{ display: "flex", flexDirection: "column", gap: 3 }}>
        <Section title="Sync">
          <Box sx={{ display: "flex", alignItems: "center", gap: 2 }}>
            <Typography sx={{ flex: 1 }} color={state.status === "rejected" ? "error" : "text.primary"}>
              {syncText(state, now)}
            </Typography>
            <Button variant="outlined" disabled={!engine || state.status === "syncing"} onClick={() => void engine?.call({ op: "sync" }).catch((e: unknown) => console.error("sync failed", e))}>
              Sync now
            </Button>
          </Box>
          <KeyPanel />
        </Section>
        <Section title="This device">
          <TextField
            select
            label="Reminder time for date-only tasks"
            size="small"
            value={prefs.reminderMinutes === null ? OFF : String(prefs.reminderMinutes)}
            onChange={(e) => setPrefs({ reminderMinutes: e.target.value === OFF ? null : Number(e.target.value) })}
          >
            <MenuItem value={OFF}>Off</MenuItem>
            {choices.map((m) => (
              <MenuItem key={m} value={String(m)}>
                {clock(m)}
              </MenuItem>
            ))}
          </TextField>
          <TextField select label="Theme" size="small" value={prefs.theme} onChange={(e) => setPrefs({ theme: e.target.value as Prefs["theme"] })}>
            <MenuItem value="system">System</MenuItem>
            <MenuItem value="light">Light</MenuItem>
            <MenuItem value="dark">Dark</MenuItem>
          </TextField>
        </Section>
        <Section title="Data">
          <ImportExport />
        </Section>
      </DialogContent>
      <DialogActions>
        <Button onClick={onClose}>Close</Button>
      </DialogActions>
    </Dialog>
  );
}
