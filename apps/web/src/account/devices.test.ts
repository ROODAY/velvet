import { describe, expect, it } from "vitest";
import { PAIR_LIFETIME_MS, agentEnv, expiresInText, pairLeftMs, scopesText, tokenExpiry, tokenExpiryText, tokenName, ymd } from "./devices";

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
  it("maps the choices; a date goes with the zone, for the core to resolve", () => {
    expect(tokenExpiry("never", "", "UTC")).toBe("never");
    expect(tokenExpiry("30", "", "UTC")).toEqual({ days: 30 });
    expect(tokenExpiry("90", "", "UTC")).toEqual({ days: 90 });
    expect(tokenExpiry("date", "2027-01-31", "America/Los_Angeles")).toEqual({ date: "2027-01-31", tz: "America/Los_Angeles" });
    expect(tokenExpiry("date", "", "UTC")).toBeNull();
  });
});

describe("ymd", () => {
  it("is the local date as YYYY-MM-DD", () => {
    expect(ymd(new Date(2027, 0, 5, 23, 59).getTime())).toBe("2027-01-05");
  });
});

describe("tokenExpiryText", () => {
  it("says never or the date", () => {
    expect(tokenExpiryText(null, "UTC")).toBe("Never expires");
    expect(tokenExpiryText(Date.UTC(2027, 0, 10), "UTC")).toBe("Expires Jan 10, 2027, 12:00 AM");
    expect(tokenExpiryText(Date.UTC(2027, 0, 10, 20, 5), "America/Los_Angeles")).toBe("Expires Jan 10, 2027, 12:05 PM");
  });
});

describe("agentEnv", () => {
  it("is one setting a line", () => {
    expect(agentEnv({ token: "t0k", server: "https://x.test/sync", clientId: "c1", keyFormat: 2 })).toBe(
      "VELVET_SERVER=https://x.test/sync\nVELVET_TOKEN=t0k\nVELVET_CLIENT_ID=c1\nVELVET_KEY_FORMAT=2",
    );
  });
});

describe("scopesText", () => {
  it("lists sync first, in the form's order, unknown ones last", () => {
    expect(scopesText(["account:read", "pair", "sync"])).toBe("sync, account:read, pair");
    expect(scopesText(["future", "tokens:write", "sync"])).toBe("sync, tokens:write, future");
  });
});

describe("pairLeftMs", () => {
  it("counts the code's lifetime down from when it arrived, never more than the pairing lifetime", () => {
    expect(PAIR_LIFETIME_MS).toBe(600_000);
    expect(pairLeftMs(1_000, 1_000)).toBe(600_000);
    expect(pairLeftMs(1_000, 301_000)).toBe(300_000);
    expect(pairLeftMs(1_000, 601_000)).toBe(0);
    // A page clock that went backwards can't lengthen it.
    expect(pairLeftMs(1_000, 0)).toBe(600_000);
  });
});
