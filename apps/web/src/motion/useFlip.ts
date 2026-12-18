import { useEffect, useLayoutEffect, useRef, type RefObject } from "react";
import type { TaskNode } from "../core/generated/TaskNode";
import { useDragState } from "../dnd/DragState";
import { MOTION, reducedMotion } from "../lib/motion";
import { idsOf } from "./held";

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

/** Every mounted list, for `flipDrop`. */
const flippers = new Set<Flipper>();

/**
 * Call when a drag ends, before the drop is drawn: remembers where each row is drawn now (where dnd-kit's drag put it),
 * so that the drop's draw slides it on from there to its place.
 */
export function flipDrop(): void {
  for (const f of flippers) f.snapshot();
}

/** The nearest ancestor that scrolls vertically, which bounds what is "near" the screen. */
function scroller(el: HTMLElement): HTMLElement | null {
  for (let p = el.parentElement; p; p = p.parentElement) {
    const o = getComputedStyle(p).overflowY;
    if (o === "auto" || o === "scroll") return p;
  }
  return null;
}

/** One list's rows: their last measured places and their slides. Only the rows near the screen are drawn (`VirtualRows`). */
class Flipper {
  /** Each drawn row's place: its top relative to the list, without its slide. */
  private pos = new Map<string, number>();
  /** Every task's id at the last change, drawn or not; null before the first. */
  private ids: Set<string> | null = null;
  private slides = new Map<string, { el: HTMLElement; anim: Animation }>();
  /** `pos` holds where the rows were drawn when a drag ended (`flipDrop`), for the drop's draw to slide from. */
  dropped = false;
  private mo: MutationObserver;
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
    // Rows drawn since the last change (scrolled to): remember their places, for the next one to slide them from.
    this.mo = new MutationObserver(() => {
      if (this.paused) return;
      let top: number | undefined;
      const pos = new Map<string, number>();
      for (const el of this.rows()) pos.set(el.dataset.flipId!, this.pos.get(el.dataset.flipId!) ?? this.place(el, (top ??= this.list.getBoundingClientRect().top)));
      this.pos = pos;
    });
    this.mo.observe(list, { childList: true });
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
    this.mo.disconnect();
    this.ro.disconnect();
    flippers.delete(this);
  }

  snapshot() {
    const top = this.list.getBoundingClientRect().top;
    this.pos = new Map();
    for (const el of this.rows()) this.pos.set(el.dataset.flipId!, el.getBoundingClientRect().top - top - this.offset(el));
    this.dropped = true;
  }

  private rows() {
    return this.list.querySelectorAll<HTMLElement>("[data-flip-id]");
  }

  private track(id: string, el: HTMLElement, anim: Animation) {
    this.slides.set(id, { el, anim });
    anim.onfinish = () => {
      if (this.slides.get(id)?.anim === anim) this.slides.delete(id);
    };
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
    for (const el of this.rows()) this.pos.set(el.dataset.flipId!, this.place(el, top));
  }

  /**
   * After a change to the tasks `ids`: slides each row near the screen whose place moved from where it is drawn now; with
   * `animate` false it only measures.
   */
  update(ids: Set<string>, editor: boolean, animate: boolean) {
    let listTop: number | undefined;
    const r = this.root?.getBoundingClientRect() ?? { top: 0, bottom: innerHeight, height: innerHeight };
    const next = new Map<string, number>();
    const running = new Map<string, number>();
    /** Rows within a screen of the viewport: the others (kept drawn for the keyboard, say) only get measured. */
    const near = new Map<string, HTMLElement>();
    const drawn = new Set<string>();
    for (const el of this.rows()) {
      const id = el.dataset.flipId!;
      const box = el.getBoundingClientRect();
      const vis = this.offset(el);
      listTop ??= this.list.getBoundingClientRect().top;
      drawn.add(id);
      next.set(id, box.top - listTop - vis);
      running.set(id, vis);
      if (box.top - vis < r.bottom + r.height && box.bottom - vis > r.top - r.height) near.set(id, el);
    }

    if (animate && this.ids !== null) {
      const prevIds = this.ids;
      const added = [...ids].some((id) => !prevIds.has(id));
      const removed = !added && [...prevIds].some((id) => !ids.has(id));
      const timing: Timing = editor
        ? { duration: MOTION.editor, easing: MOTION.editorEase }
        : { duration: added ? MOTION.appear : removed ? MOTION.disappear : MOTION.reorder, easing: MOTION.ease };
      // Into an empty list (the web's editor aside, whose typed row becomes the real one in place): the rows slide down.
      if (this.after.current) this.slideAfter(this.after.current, timing, prevIds.size > 0 && ids.size > 0);
      if (!editor && prevIds.size === 0 && ids.size > 0)
        for (const [id, el] of near) {
          const anim = el.animate([{ transform: `translateY(-${EMPTY_DROP}px)` }, { transform: "translateY(0)" }], { duration: MOTION.appear, easing: MOTION.ease });
          this.track(id, el, anim);
        }
      for (const [id, delta] of flipDeltas(this.pos, next, running)) {
        const el = near.get(id);
        this.slides.get(id)?.anim.cancel();
        this.slides.delete(id);
        if (!el || Math.abs(delta) < 1) continue;
        this.track(id, el, el.animate([{ transform: `translateY(${delta}px)` }, { transform: "translateY(0)" }], timing));
      }
    }
    for (const id of this.slides.keys())
      if (!drawn.has(id)) this.slides.delete(id);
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

type Draw = { tasks: readonly TaskNode[]; editor: readonly unknown[]; dragging: boolean };

/**
 * Slides the rows (`[data-flip-id]` elements) inside `list` into place after each draw where `tasks` or `editor`
 * changed: each row within a screen of the viewport whose place moved slides from where it was drawn to its new place.
 * The slide takes `MOTION.appear` when a row is new, else `MOTION.disappear` when one left, else `MOTION.reorder`; when
 * `editor` changed (an editor opened or closed), the editor's timing, so the rows below follow its height. `after`, the
 * box after the list to the card's end, slides with the rows by the change of the list's height, the card's end too.
 * Nothing slides during a drag, nor with reduced motion.
 */
export function useFlip(list: RefObject<HTMLElement | null>, tasks: readonly TaskNode[], editor: readonly unknown[] = [], after: RefObject<HTMLElement | null> = NO_AFTER): void {
  const dragging = useDragState().kind !== null;
  const flipper = useRef<Flipper | null>(null);
  /** What the rows were measured for last. */
  const last = useRef<Draw | null>(null);
  /** The latest draw's. */
  const latest = useRef<Draw | null>(null);

  // Set up after the first draw rather than in it: nothing has moved yet.
  useEffect(() => {
    const el = list.current;
    if (!el) return;
    const f = new Flipper(el, after);
    flipper.current = f;
    const now = latest.current!;
    last.current = now;
    f.paused = now.dragging;
    if (!now.dragging) f.update(idsOf(now.tasks), false, false);
    return () => {
      f.dispose();
      flipper.current = null;
    };
  }, [list, after]);

  // Every draw; only a change of `tasks`, `editor` or the drag does something.
  useLayoutEffect(() => {
    latest.current = { tasks, editor, dragging };
    const f = flipper.current;
    if (!f) return;
    const prev = last.current;
    const same = (a: readonly unknown[], b: readonly unknown[]) => a.length === b.length && a.every((x, i) => Object.is(x, b[i]));
    const editorChanged = prev !== null && !same(prev.editor, editor);
    if (prev !== null && prev.tasks === tasks && !editorChanged && prev.dragging === dragging) return;
    last.current = { tasks, editor, dragging };
    f.paused = dragging;
    if (dragging) return; // dnd-kit moves the rows; after the drop they slide on from where it left them (`flipDrop`)
    f.update(idsOf(tasks), editorChanged, prev !== null && (!prev.dragging || f.dropped) && !reducedMotion());
  });
}
