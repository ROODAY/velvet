import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { debounce } from "./debounce";

describe("debounce", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it("calls once with the last arguments after a pause", () => {
    const fn = vi.fn();
    const d = debounce(fn, 150);
    d.call("a");
    vi.advanceTimersByTime(100);
    d.call("ab");
    vi.advanceTimersByTime(149);
    expect(fn).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1);
    expect(fn).toHaveBeenCalledExactlyOnceWith("ab");
  });

  it("flushes now, and a cancelled call never comes", () => {
    const fn = vi.fn();
    const d = debounce(fn, 150);
    d.call("x");
    d.flush();
    expect(fn).toHaveBeenCalledExactlyOnceWith("x");
    d.flush();
    expect(fn).toHaveBeenCalledTimes(1);
    d.call("y");
    d.cancel();
    vi.advanceTimersByTime(500);
    expect(fn).toHaveBeenCalledTimes(1);
  });
});
