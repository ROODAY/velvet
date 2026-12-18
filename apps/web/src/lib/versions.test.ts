import { describe, expect, it } from "vitest";
import { olderSide } from "./versions";

describe("olderSide", () => {
  it("is null for the same version", () => expect(olderSide("0.10.0", "0.10.0")).toBeNull());
  it.each([
    ["0.10.0", "0.10.1", "app"],
    ["0.9.1", "0.10.0", "app"],
    ["1.0.0", "0.10.9", "server"],
    ["0.10.1", "0.10.0", "server"],
    ["0.11.0-rc.1", "0.11.0", "app"],
  ])("app %s, server %s: %s is older", (app, server, older) => expect(olderSide(app, server)).toBe(older));
});
