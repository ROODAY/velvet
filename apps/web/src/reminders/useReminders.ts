import { useCallback, useEffect, useState, useSyncExternalStore } from "react";
import type { Reminder } from "../core/generated/Reminder";
import type { TaskItem } from "../core/generated/TaskItem";
import type { When } from "../core/generated/When";
import { navigate } from "../app/routes";
import { localTz, todayYmd, whenLabel } from "../lib/dateLabels";
import { listId } from "../lib/listKey";
import { useEngine } from "../state/EngineProvider";
import { currentPrefs, usePrefs } from "../state/prefs";
import { useSnack } from "../tasks/Snackbar";
import { requestOpenTask } from "./openTask";
import { LATE_WINDOW_MS, planReminders, pruneShown, type ReminderPlan, type ShownMap } from "./scheduler";
import { loadShown, saveShown } from "./shown";

const LOCK_NAME = "velvet-reminders";
const HORIZON_MS = 24 * 3_600_000;
const REPLAN_EVERY_MS = 3_600_000;

export type Permission = NotificationPermission | "unsupported";

const permissionListeners = new Set<() => void>();
const permissionSnapshot = (): Permission => (typeof Notification === "undefined" ? "unsupported" : Notification.permission);

function subscribePermission(cb: () => void): () => void {
  permissionListeners.add(cb);
  // The user can change the permission in the browser's own settings: look again when the tab regains focus.
  window.addEventListener("focus", cb);
  return () => {
    permissionListeners.delete(cb);
    window.removeEventListener("focus", cb);
  };
}

/** The Notification permission, or "unsupported" where the API does not exist. */
export function useNotificationPermission(): Permission {
  return useSyncExternalStore(subscribePermission, permissionSnapshot);
}

/** Asks the browser for permission (call only from a user action). */
export async function requestNotificationPermission(): Promise<void> {
  if (typeof Notification === "undefined") return;
  try {
    await Notification.requestPermission();
  } finally {
    permissionListeners.forEach((l) => l());
  }
}

function show(r: Reminder, key: string, late: boolean, nowMs: number): void {
  const tz = localTz();
  const fireMs = Date.parse(r.fire_at);
  const when: When = r.all_day ? { AllDay: todayYmd(new Date(fireMs), tz) } : { At: r.fire_at };
  const label = whenLabel(when, new Date(nowMs), tz);
  const body = late ? `Late: ${label}` : label;
  const n = new Notification(r.title, { tag: key, body });
  n.onclick = () => {
    window.focus();
    n.close();
    window.dispatchEvent(new CustomEvent("velvet:open-task", { detail: r.task }));
  };
}

/**
 * Reminders while this tab is open. Only the tab holding the Web Lock schedules: it plans from the core's
 * reminders for the next 24 h (and any under an hour late), re-plans on every change and hourly, and
 * remembers what it showed in localStorage so another tab taking over does not repeat it.
 */
export function useReminders(): void {
  const engine = useEngine();
  const snack = useSnack();
  const [prefs, setPrefs] = usePrefs();
  const permission = useNotificationPermission();
  const [holdsLock, setHoldsLock] = useState(false);
  const leader = holdsLock || !navigator.locks;
  const minutes = prefs.reminderMinutes;

  // The lock is held for the tab's lifetime; waiting tabs queue and the next one takes over when this one closes.
  useEffect(() => {
    if (typeof Notification === "undefined") return;
    if (!navigator.locks) return; // no Web Locks: this tab schedules on its own
    const abort = new AbortController();
    let release: (() => void) | undefined;
    navigator.locks
      .request(LOCK_NAME, { signal: abort.signal }, () => {
        setHoldsLock(true);
        return new Promise<void>((resolve) => {
          release = resolve;
        });
      })
      .catch(() => undefined); // aborted while still waiting
    return () => {
      abort.abort();
      release?.();
      setHoldsLock(false);
    };
  }, []);

  useEffect(() => {
    if (!engine || !leader || permission !== "granted") return;
    let stopped = false;
    let seq = 0;
    let timers: ReturnType<typeof setTimeout>[] = [];
    const clearTimers = () => {
      timers.forEach(clearTimeout);
      timers = [];
    };

    const replan = async () => {
      const mine = ++seq;
      const from = Date.now() - LATE_WINDOW_MS;
      let list: Reminder[];
      try {
        list = await engine.call<Reminder[]>({ op: "reminders", fromMs: from, toMs: from + LATE_WINDOW_MS + HORIZON_MS, allDayMinutes: minutes });
      } catch (e) {
        console.error("reminders failed", e);
        return;
      }
      if (stopped || mine !== seq) return;
      clearTimers();
      const now = Date.now();
      let shown: ShownMap;
      let plan: ReminderPlan;
      try {
        shown = await pruneShown(engine, loadShown(), now);
        plan = await planReminders(engine, list, now, shown);
      } catch (e) {
        console.error("reminder plan failed", e);
        return;
      }
      if (stopped || mine !== seq) return;
      for (const { reminder: r, key, late } of plan.fire_now) {
        shown[key] = Date.parse(r.fire_at);
        try {
          show(r, key, late, now);
        } catch (e) {
          console.error("notification failed", e);
        }
      }
      saveShown(shown);
      // A timer re-plans rather than showing its own reminder: a task completed or moved meanwhile is not announced.
      // One timer, for the earliest pending reminder (simultaneous ones are shown together by the re-plan).
      if (plan.timers.length > 0) timers = [setTimeout(() => void replan(), Math.min(...plan.timers.map((t) => t.in_ms)))];
    };

    void replan();
    const off = engine.on((ev) => {
      if (ev.type === "change") void replan();
    });
    const hourly = setInterval(() => void replan(), REPLAN_EVERY_MS);
    // A sleeping machine skips timers: look again when the tab comes back.
    const onVisible = () => {
      if (document.visibilityState === "visible") void replan();
    };
    document.addEventListener("visibilitychange", onVisible);
    return () => {
      stopped = true;
      off();
      clearInterval(hourly);
      document.removeEventListener("visibilitychange", onVisible);
      clearTimers();
    };
  }, [engine, leader, permission, minutes]);

  // A clicked notification: go to the task's list with its editor open.
  const openTask = useCallback(
    async (id: string) => {
      if (!engine) return;
      let task: TaskItem | null;
      try {
        task = await engine.call<TaskItem | null>({ op: "task", taskId: id });
      } catch {
        task = null;
      }
      if (!task) {
        snack("That task no longer exists");
        return;
      }
      const lid = listId(task.list);
      const hidden = currentPrefs().hiddenLists;
      if (hidden.includes(lid)) setPrefs({ hiddenLists: hidden.filter((h) => h !== lid) });
      navigate({ page: "board" });
      requestOpenTask(task.id, task.list, () => snack("Couldn't find that task"));
    },
    [engine, snack, setPrefs],
  );
  useEffect(() => {
    const on = (e: Event) => void openTask((e as CustomEvent<string>).detail);
    window.addEventListener("velvet:open-task", on);
    return () => window.removeEventListener("velvet:open-task", on);
  }, [openTask]);
}
