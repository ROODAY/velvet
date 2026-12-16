import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { createStartupSync } from "./startupSync";

beforeEach(() => void vi.useFakeTimers());
afterEach(() => void vi.useRealTimers());

test("requests before the first view make one sync, once it was answered", () => {
  const sync = vi.fn();
  const s = createStartupSync(sync);
  s.request();
  s.request();
  expect(sync).not.toHaveBeenCalled();
  s.viewed();
  expect(sync).toHaveBeenCalledTimes(1);
  vi.advanceTimersByTime(60_000);
  expect(sync).toHaveBeenCalledTimes(1);
});

test("a page that never asks for a view gets its sync after a moment", () => {
  const sync = vi.fn();
  createStartupSync(sync);
  vi.advanceTimersByTime(1499);
  expect(sync).not.toHaveBeenCalled();
  vi.advanceTimersByTime(1);
  expect(sync).toHaveBeenCalledTimes(1);
});

test("after startup every request syncs, and views don't", () => {
  const sync = vi.fn();
  const s = createStartupSync(sync);
  s.viewed();
  s.request();
  s.viewed();
  expect(sync).toHaveBeenCalledTimes(2);
});

test("a sync the person asked for takes the startup sync's place", () => {
  const sync = vi.fn();
  const s = createStartupSync(sync);
  s.done();
  s.viewed();
  vi.advanceTimersByTime(60_000);
  expect(sync).not.toHaveBeenCalled();
  s.request();
  expect(sync).toHaveBeenCalledTimes(1);
});
