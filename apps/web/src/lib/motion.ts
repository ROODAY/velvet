/** Motion timings (ms) and curves, in one place so they can be tuned together. Google's, measured on its web app. */
export const MOTION = {
  /** Rows below a task that appeared slide down. */
  appear: 300,
  /** Rows below a task that left slide up. */
  disappear: 150,
  /** Rows that changed place slide to it. */
  reorder: 150,
  /** A completed row stays this long from the click. */
  hold: 500,
  /** The circle filling with a check. */
  check: 270,
  /** The inline editor's height opening and closing, and the rows below following it. */
  editor: 250,
  /** CSS `ease`. */
  ease: "cubic-bezier(0.25, 0.1, 0.25, 1)",
  editorEase: "cubic-bezier(0.4, 0, 0.2, 1)",
} as const;

/** Whether the system asks for less motion. Read at each use, so a change applies at once. */
export function reducedMotion(): boolean {
  return typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;
}
