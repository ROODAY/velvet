import { useEffect, useLayoutEffect } from "react";

/** A keyboard move that re-parents or re-orders an element loses its focus; this gives it back once it re-renders. */
let pending: { key: string; until: number; next: HTMLElement | null } | null = null;

/** `next` takes the focus instead when the element goes away. */
export function requestFocus(key: string, next: HTMLElement | null = null): void {
  pending = { key, until: Date.now() + 3000, next };
}

/**
 * Call from a component that renders again when its element moves; `key` identifies the element (a task id,
 * "card:<list>") and `find` returns it.
 */
export function useRestoreFocus(key: string, find: () => HTMLElement | null): void {
  useLayoutEffect(() => {
    const el = find();
    if (!pending || pending.key !== key || !el) return;
    if (Date.now() > pending.until) pending = null;
    else if (document.activeElement === el) return; // not moved yet: keep waiting
    else {
      // Focus fell to the body when the element moved: take it back. Focus put elsewhere on purpose stays there.
      if (document.activeElement === document.body || document.activeElement === null) el.focus();
      pending = null;
    }
  });
  // Gone, and not drawn anew elsewhere (which has taken the focus by now).
  useEffect(
    () => () => {
      if (!pending || pending.key !== key || !pending.next) return;
      if (Date.now() <= pending.until && document.activeElement === document.body) pending.next.focus();
      pending = null;
    },
    [key],
  );
}

const rowsOf = (from: Element): HTMLElement[] => {
  const card = from.closest("[data-testid=list-card]");
  return card ? Array.from(card.querySelectorAll<HTMLElement>("[data-focus-row]")) : [];
};

export type Step = "prev" | "next" | "first" | "last";

/** The row `step` away from `from` within its card (itself when there is none). */
export function neighbourRow(from: HTMLElement, step: Step): HTMLElement {
  const all = rowsOf(from);
  const i = all.indexOf(from);
  if (all.length === 0 || i < 0) return from;
  return all[step === "first" ? 0 : step === "last" ? all.length - 1 : step === "prev" ? Math.max(0, i - 1) : Math.min(all.length - 1, i + 1)];
}

/** The row to take focus when `from` leaves its position (completed, deleted): the next one, else the previous. */
export function successorRow(from: HTMLElement): HTMLElement | null {
  const all = rowsOf(from);
  const i = all.indexOf(from);
  return all[i + 1] ?? all[i - 1] ?? null;
}

export function focusSidebar(): void {
  const nav = document.querySelector<HTMLElement>("nav[aria-label=Sidebar]");
  (nav?.querySelector<HTMLElement>("a[aria-current=page]") ?? nav?.querySelector<HTMLElement>("a, button, input"))?.focus();
}

/** First task of the first card, or its header when it has none. */
export function focusMainPanel(): void {
  const card = document.querySelector("[data-testid=list-card]");
  (card?.querySelector<HTMLElement>("[data-focus-row][tabindex='0']") ?? card?.querySelector<HTMLElement>("[data-focus-row]") ?? card?.querySelector<HTMLElement>("[data-card-header]"))?.focus();
}

/** True when typing goes into a field: shortcuts must leave the key alone. */
export function isTextEntry(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  return target.isContentEditable || target.closest("input, textarea, select, [contenteditable=true]") !== null;
}
