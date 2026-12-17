import { useEffect, useLayoutEffect, useRef, type RefObject } from "react";
import { useDragState } from "../dnd/DragState";
import { MOTION, reducedMotion } from "../lib/motion";

/**
 * How far each row must slide (px, from where it is drawn to its new place) after a change, by id. `prev` and `next`
 * are the rows' places (tops relative to the list, without any slide) before and after it; `running` is how far each
 * row is drawn from its place by a slide still going on. Only rows whose place moved by a pixel or more get one: a new
 * row shows in place, and a row whose place didn't change keeps its slide.
 */
export function flipDeltas(prev: Map<string, number>, next: Map<string, number>, running: Map<string, number>): Map<string, number> {
  const out = new Map<string, number>();
  for (const [id, top] of next) {
    const old = prev.get(id);
    if (old === undefined || Math.abs(old - top) < 1) continue;
    out.set(id, old + (running.get(id) ?? 0) - top);
  }
  return out;
}

/**
 * The slide of what follows a list after a change that took the list's height from `prev` to `next` (px), while a
 * slide still going on draws it `drawn` px from its place: `undefined` when the height didn't change (a running slide
 * goes on), else how far to draw it from its new place, sliding to 0 (0: no slide, and a running one stops). Only when
 * the list has rows before and after the change (`rows`; an empty list's text shows at once) and its end is within a
 * screen of the viewport (`near`).
 */
export function afterSlide(prev: number, next: number, drawn: number, rows: boolean, near: boolean): number | undefined {
  if (Math.abs(prev - next) < 1) return undefined;
  const delta = prev + drawn - next;
  return rows && near && Math.abs(delta) >= 1 ? delta : 0;
}

type Timing = { duration: number; easing: string };

/** How far the first rows of an empty list slide down into place (px). */
const EMPTY_DROP = 32;

/** How long rows stay where a drop left them (ms) if the move never changes them; then they slide to their places. */
const DROP_HOLD = 1000;

/** Every mounted list, for `flipDrop`. */
const flippers = new Set<Flipper>();

/**
 * Call when a drag ends, before the drop is drawn: remembers where each row is drawn now (where dnd-kit's drag put it).
 * The drop's draw, which still has the old rows, keeps each row drawn there; once the move lands and the rows change,
 * they slide on from there to their new places (never back toward their old ones first).
 */
export function flipDrop(): void {
  for (const f of flippers) f.snapshot();
}

/**
 * Call once a drop's command has answered and the views have loaded: rows still kept where the drop left them (the
 * move changed nothing, or failed) slide to their places. A no-op when the rows have changed since.
 */
export function flipDropSettled(): void {
  for (const f of flippers) f.settle();
}

/** The nearest ancestor that scrolls vertically, which bounds what is "near" the screen. */
function scroller(el: HTMLElement): HTMLElement | null {
  for (let p = el.parentElement; p; p = p.parentElement) {
    const o = getComputedStyle(p).overflowY;
    if (o === "auto" || o === "scroll") return p;
  }
  return null;
}

/** One list's rows: their last measured places, their slides, and which of them are within a screen of the viewport. */
class Flipper {
  /** Each near row's place: its top relative to the list, without its slide. */
  private pos = new Map<string, number>();
  /** Every row's id at the last change; null before the first. */
  private ids: Set<string> | null = null;
  private slides = new Map<string, { el: HTMLElement; anim: Animation }>();
  /** Rows of `slides` kept where a drop left them (`update`'s `hold`), until the rows next change. */
  private holds = new Set<string>();
  /** Rows the IntersectionObserver reported within a screen of the viewport. A row it hasn't reported yet is in neither. */
  private near = new Set<HTMLElement>();
  private far = new WeakSet<HTMLElement>();
  private observed = new Set<HTMLElement>();
  /** `pos` holds where the rows were drawn when a drag ended (`flipDrop`), for the drop's draw to slide from. */
  dropped = false;
  private io: IntersectionObserver;
  private ro: ResizeObserver;
  paused = false;

  /** The scroller that bounds "near" (null: the viewport). */
  private root: HTMLElement | null;

  /** The list's height when last measured, without `after`'s slide; null before the first. */
  private height: number | null = null;
  private afterSlide: Animation | null = null;

  constructor(
    private list: HTMLElement,
    /** The box after the list, to the card's end (see `slideAfter`). */
    private after: RefObject<HTMLElement | null>,
  ) {
    this.root = scroller(list);
    this.io = new IntersectionObserver(
      (entries) => {
        const top = this.list.getBoundingClientRect().top;
        for (const { target, isIntersecting } of entries) {
          const el = target as HTMLElement;
          if (isIntersecting) {
            this.near.add(el);
            this.far.delete(el);
            if (!this.paused && el.isConnected) this.pos.set(el.dataset.flipId!, this.place(el, top));
          } else {
            this.near.delete(el);
            this.far.add(el);
            this.pos.delete(el.dataset.flipId!);
          }
        }
      },
      { root: this.root, rootMargin: "100% 0px" },
    );
    // A layout change that isn't a change of rows (the window resized, a title wrapping differently) moves rows
    // without a slide: remember their new places, or the next change would slide them from the old ones.
    this.ro = new ResizeObserver(() => {
      // The list's height is kept even during a drag, for `slideAfter`'s next change.
      if (this.paused) this.height = this.list.getBoundingClientRect().height;
      else this.remeasure();
    });
    this.ro.observe(list);
    flippers.add(this);
  }

  dispose() {
    this.io.disconnect();
    this.ro.disconnect();
    flippers.delete(this);
  }

  snapshot() {
    const top = this.list.getBoundingClientRect().top;
    this.pos = new Map();
    for (const el of this.near) if (el.isConnected) this.pos.set(el.dataset.flipId!, el.getBoundingClientRect().top - top - this.offset(el));
    this.dropped = true;
  }

  /**
   * The rows of `fresh` within a screen of the viewport, like the observer's. Rows are in page order, so the reading of
   * their places stops at the first one below that window.
   */
  private nearFresh(fresh: [string, HTMLElement][]): [string, HTMLElement][] {
    const r = this.root?.getBoundingClientRect() ?? { top: 0, bottom: innerHeight, height: innerHeight };
    const out: [string, HTMLElement][] = [];
    for (const [id, el] of fresh) {
      const box = el.getBoundingClientRect();
      if (box.top > r.bottom + r.height) break;
      if (box.bottom >= r.top - r.height) out.push([id, el]);
    }
    return out;
  }

  private track(id: string, el: HTMLElement, anim: Animation) {
    this.slides.set(id, { el, anim });
    this.holds.delete(id);
    anim.onfinish = () => {
      if (this.slides.get(id)?.anim !== anim) return;
      this.slides.delete(id);
      this.holds.delete(id);
    };
  }

  /** Rows kept where a drop left them slide from there to their places. */
  settle(timing: Timing = { duration: MOTION.reorder, easing: MOTION.ease }) {
    for (const id of this.holds) {
      const s = this.slides.get(id);
      if (!s) continue;
      const vis = s.el.isConnected ? this.offset(s.el) : 0;
      s.anim.cancel();
      this.slides.delete(id);
      if (Math.abs(vis) >= 1) this.track(id, s.el, s.el.animate([{ transform: `translateY(${vis}px)` }, { transform: "translateY(0)" }], timing));
    }
    this.holds.clear();
  }

  /** How far `el` is drawn from its place by its slide. */
  private offset(el: HTMLElement): number {
    const s = this.slides.get(el.dataset.flipId!);
    if (!s || s.el !== el || s.anim.playState !== "running") return 0;
    const t = getComputedStyle(el).transform;
    return t === "none" ? 0 : new DOMMatrixReadOnly(t).m42;
  }

  private place(el: HTMLElement, listTop: number): number {
    return el.getBoundingClientRect().top - listTop - this.offset(el);
  }

  /** Measures the near rows' places again, without sliding anything. */
  private remeasure() {
    const { top, height } = this.list.getBoundingClientRect();
    this.height = height;
    for (const el of this.near) if (el.isConnected) this.pos.set(el.dataset.flipId!, this.place(el, top));
  }

  /**
   * After a change: slides each near row whose place moved from where it is drawn now; with `animate` false it only
   * measures. With `hold` (a drop's draw, before its move lands) each such row is kept where it is drawn instead, until
   * the next change (or `settle`, or `DROP_HOLD` if neither comes).
   */
  update(editor: boolean, animate: boolean, hold = false) {
    // Read only once a row is measured: at the first measuring no row is near yet, and reading it would lay out the
    // page for nothing.
    let listTop: number | undefined;
    const els = this.list.querySelectorAll<HTMLElement>("[data-flip-id]");
    /** New rows the observer hasn't reported yet, in page order: not measured, but they may slide into an empty list. */
    const fresh: [string, HTMLElement][] = [];
    const ids = new Set<string>();
    const current = new Set<HTMLElement>();
    const next = new Map<string, number>();
    const running = new Map<string, number>();
    const byId = new Map<string, HTMLElement>();
    for (const el of els) {
      const id = el.dataset.flipId!;
      ids.add(id);
      current.add(el);
      if (!this.observed.has(el)) {
        this.observed.add(el);
        this.io.observe(el);
      }
      // Only rows the observer reported near are measured; it measures the others when they come near.
      if (!this.near.has(el)) {
        if (!this.far.has(el)) fresh.push([id, el]);
        continue;
      }
      const vis = this.offset(el);
      listTop ??= this.list.getBoundingClientRect().top;
      next.set(id, el.getBoundingClientRect().top - listTop - vis);
      running.set(id, vis);
      byId.set(id, el);
    }
    for (const el of this.observed)
      if (!current.has(el)) {
        this.observed.delete(el);
        this.near.delete(el);
        this.io.unobserve(el);
      }

    if (animate && this.ids !== null) {
      const prevIds = this.ids;
      const added = [...ids].some((id) => !prevIds.has(id));
      const removed = !added && [...prevIds].some((id) => !ids.has(id));
      const timing: Timing = editor
        ? { duration: MOTION.editor, easing: MOTION.editorEase }
        : { duration: added ? MOTION.appear : removed ? MOTION.disappear : MOTION.reorder, easing: MOTION.ease };
      // Into an empty list (the web's editor aside, whose typed row becomes the real one in place): the rows slide down.
      const isRow = (id: string) => !id.startsWith("heading:");
      if (!hold && this.after.current) this.slideAfter(this.after.current, timing, [...prevIds].some(isRow) && [...ids].some(isRow));
      if (!editor && ![...prevIds].some(isRow) && [...ids].some(isRow))
        for (const [id, el] of this.nearFresh(fresh)) {
          const anim = el.animate([{ transform: `translateY(-${EMPTY_DROP}px)` }, { transform: "translateY(0)" }], { duration: MOTION.appear, easing: MOTION.ease });
          this.track(id, el, anim);
        }
      for (const [id, delta] of flipDeltas(this.pos, next, running)) {
        const el = byId.get(id)!;
        this.slides.get(id)?.anim.cancel();
        this.slides.delete(id);
        this.holds.delete(id);
        if (Math.abs(delta) < 1) continue;
        if (!hold) {
          this.track(id, el, el.animate([{ transform: `translateY(${delta}px)` }, { transform: "translateY(0)" }], timing));
          continue;
        }
        // Kept at `delta` for `DROP_HOLD`, then (if nothing changed meanwhile) a slide of the usual length.
        const at = `translateY(${delta}px)`;
        const end = DROP_HOLD + MOTION.reorder;
        const keep = el.animate([{ transform: at }, { transform: at, offset: DROP_HOLD / end, easing: MOTION.ease }, { transform: "translateY(0)" }], { duration: end, easing: "linear" });
        this.track(id, el, keep);
        this.holds.add(id);
      }
      // Rows a drop kept in place that this change didn't move: they slide to their places from where they are.
      if (!hold) this.settle(timing);
    }
    for (const id of this.slides.keys())
      if (!ids.has(id)) {
        this.slides.delete(id);
        this.holds.delete(id);
      }
    this.pos = next;
    this.ids = ids;
    this.dropped = false;
  }

  /**
   * What follows the list (`after`, inside the card) slides with the rows by the change of the list's height (see
   * `afterSlide`): drawn where it was, and the card's end with it, by a bottom margin of the same size (one box's
   * margin: the rows aren't laid out again). `rows`: the list has rows before and after the change.
   */
  private slideAfter(el: HTMLElement, timing: Timing, rows: boolean) {
    if (this.height === null) return;
    const { height, bottom } = this.list.getBoundingClientRect();
    const s = this.afterSlide?.playState === "running" ? this.afterSlide : null;
    const t = s ? getComputedStyle(el).transform : "none";
    const drawn = t === "none" ? 0 : new DOMMatrixReadOnly(t).m42;
    const r = this.root?.getBoundingClientRect() ?? { top: 0, bottom: innerHeight, height: innerHeight };
    const delta = afterSlide(this.height, height, drawn, rows, bottom <= r.bottom + r.height && bottom >= r.top - r.height);
    this.height = height;
    if (delta === undefined) return;
    s?.cancel();
    this.afterSlide = null;
    if (delta === 0) return;
    this.afterSlide = el.animate(
      [
        { transform: `translateY(${delta}px)`, marginBottom: `${delta}px` },
        { transform: "translateY(0)", marginBottom: "0px" },
      ],
      timing,
    );
  }
}

const NO_AFTER: RefObject<HTMLElement | null> = { current: null };

type Draw = { deps: readonly unknown[]; editor: readonly unknown[]; dragging: boolean };

/**
 * Slides the rows (`[data-flip-id]` elements) inside `list` into place after each draw where `deps` or `editor`
 * changed: each row within a screen of the viewport whose place moved slides from where it was drawn to its new place.
 * The slide takes `MOTION.appear` when a row is new, else `MOTION.disappear` when one left, else `MOTION.reorder`; when
 * `editor` changed (an editor opened or closed), the editor's timing, so the rows below follow its height. `after`, the
 * box after the list to the card's end, slides with the rows by the change of the list's height, the card's end too.
 * Nothing slides during a drag, nor with reduced motion.
 */
export function useFlip(list: RefObject<HTMLElement | null>, deps: readonly unknown[], editor: readonly unknown[] = [], after: RefObject<HTMLElement | null> = NO_AFTER): void {
  const dragging = useDragState().kind !== null;
  const flipper = useRef<Flipper | null>(null);
  /** What the rows were measured for last. */
  const last = useRef<Draw | null>(null);
  /** The latest draw's. */
  const latest = useRef<Draw | null>(null);

  // Set up after the first draw rather than in it: nothing has moved yet, and finding the scroller reads styles, which
  // in that draw would style the whole page before it can show (90 ms on 2,000 rows).
  useEffect(() => {
    const el = list.current;
    if (!el) return;
    const f = new Flipper(el, after);
    flipper.current = f;
    const now = latest.current!;
    last.current = now;
    f.paused = now.dragging;
    if (!now.dragging) f.update(false, false);
    return () => {
      f.dispose();
      flipper.current = null;
    };
  }, [list, after]);

  // Every draw; only a change of `deps`, `editor` or the drag does something.
  useLayoutEffect(() => {
    latest.current = { deps, editor, dragging };
    const f = flipper.current;
    if (!f) return;
    const prev = last.current;
    const same = (a: readonly unknown[], b: readonly unknown[]) => a.length === b.length && a.every((x, i) => Object.is(x, b[i]));
    const editorChanged = prev !== null && !same(prev.editor, editor);
    if (prev !== null && same(prev.deps, deps) && !editorChanged && prev.dragging === dragging) return;
    last.current = { deps, editor, dragging };
    f.paused = dragging;
    if (dragging) return; // dnd-kit moves the rows; after the drop they slide on from where it left them (`flipDrop`)
    // The drop's own draw still has the rows from before the move: they stay where the drag left them until it lands.
    const dropDraw = prev !== null && prev.dragging && f.dropped && same(prev.deps, deps) && !editorChanged;
    f.update(editorChanged, prev !== null && (!prev.dragging || f.dropped) && !reducedMotion(), dropDraw);
  });
}
