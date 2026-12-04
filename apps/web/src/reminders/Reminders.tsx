import { Alert, Button } from "@mui/material";
import { usePrefs } from "../state/prefs";
import { requestNotificationPermission, useNotificationPermission, useReminders } from "./useReminders";

/** Runs the reminder scheduler and shows the "Turn on reminders" banner while permission has not been asked. */
export function Reminders() {
  useReminders();
  const [prefs, setPrefs] = usePrefs();
  const permission = useNotificationPermission();
  if (permission !== "default" || prefs.reminderMinutes === null || prefs.remindersBannerDismissed) return null;
  return (
    <Alert
      severity="info"
      icon={false}
      action={
        <>
          <Button color="inherit" size="small" onClick={() => void requestNotificationPermission()}>
            Turn on reminders
          </Button>
          <Button color="inherit" size="small" onClick={() => setPrefs({ remindersBannerDismissed: true })}>
            Dismiss
          </Button>
        </>
      }
    >
      Get a notification when a task is due, while Prio is open in a tab.
    </Alert>
  );
}
