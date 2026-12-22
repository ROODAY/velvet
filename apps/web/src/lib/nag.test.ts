import { expect, test } from "vitest";
import { nagChoices, nagLabel } from "./nag";

test("the four choices, and one set elsewhere in its place", () => {
  expect(nagChoices(null).map(nagLabel)).toEqual(["Every 5 min", "Every 15 min", "Every 30 min", "Every hour"]);
  expect(nagChoices(15)).toEqual([5, 15, 30, 60]);
  expect(nagChoices(20)).toEqual([5, 15, 20, 30, 60]);
  expect([90, 120].map(nagLabel)).toEqual(["Every 90 min", "Every 2 hours"]);
});
