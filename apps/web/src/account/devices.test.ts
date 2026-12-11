import { describe, expect, it } from "vitest";
import { agentEnv, expiresInText, scopesText, tokenExpiry, tokenExpiryText, tokenName } from "./devices";

describe("expiresInText", () => {
  it("counts whole minutes up, and ends at expiry", () => {
    expect(expiresInText(600_000)).toBe("Expires in 10 minutes");
    expect(expiresInText(599_000)).toBe("Expires in 10 minutes");
    expect(expiresInText(60_001)).toBe("Expires in 2 minutes");
    expect(expiresInText(60_000)).toBe("Expires in 1 minute");
    expect(expiresInText(1)).toBe("Expires in 1 minute");
    expect(expiresInText(0)).toBeNull();
    expect(expiresInText(-5)).toBeNull();
  });
});

describe("tokenName", () => {
  it("trims and takes 1 to 100 characters", () => {
    expect(tokenName("  agent ")).toBe("agent");
    expect(tokenName("é".repeat(100))).toBe("é".repeat(100));
    expect(tokenName("😀".repeat(100))).toBe("😀".repeat(100));
    for (const bad of ["", "   ", "x".repeat(101)]) expect(tokenName(bad)).toBeNull();
  });
});

describe("tokenExpiry", () => {
  const now = new Date(2026, 11, 11, 12, 0).getTime();
  it("maps the choices", () => {
    expect(tokenExpiry("never", "", now)).toBe("never");
    expect(tokenExpiry("30", "", now)).toEqual({ days: 30 });
    expect(tokenExpiry("90", "", now)).toEqual({ days: 90 });
  });
  it("starts a date's day on this device's clock, in the future only", () => {
    expect(tokenExpiry("date", "2026-12-12", now)).toEqual({ at_ms: new Date(2026, 11, 12).getTime() });
    expect(tokenExpiry("date", "2026-12-11", now)).toBeNull();
    expect(tokenExpiry("date", "", now)).toBeNull();
    expect(tokenExpiry("date", "12/12/2026", now)).toBeNull();
  });
});

describe("tokenExpiryText", () => {
  it("says never or the date", () => {
    expect(tokenExpiryText(null, "UTC")).toBe("Never expires");
    expect(tokenExpiryText(Date.UTC(2027, 0, 10), "UTC")).toBe("Expires Jan 10, 2027");
  });
});

describe("agentEnv", () => {
  it("is one setting a line", () => {
    expect(agentEnv({ token: "t0k", server: "https://x.test/sync", clientId: "c1", keyFormat: 2 })).toBe(
      "PRIO_SERVER=https://x.test/sync\nPRIO_TOKEN=t0k\nPRIO_CLIENT_ID=c1\nPRIO_KEY_FORMAT=2",
    );
  });
});

describe("scopesText", () => {
  it("lists sync first, in the form's order, unknown ones last", () => {
    expect(scopesText(["account:read", "pair", "sync"])).toBe("sync, account:read, pair");
    expect(scopesText(["future", "taskwarrior", "sync"])).toBe("sync, taskwarrior, future");
  });
});
