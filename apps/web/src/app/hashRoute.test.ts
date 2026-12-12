import { describe, expect, it } from "vitest";
import { parseHashRoute } from "./hashRoute";

describe("parseHashRoute", () => {
  it("reads a verify link", () => {
    expect(parseHashRoute("#/verify?token=abc-123_x")).toEqual({ page: "verify", token: "abc-123_x" });
  });

  it("reads a reset link", () => {
    expect(parseHashRoute("#/reset?token=t0k")).toEqual({ page: "reset", token: "t0k" });
  });

  it("reads a signup link with and without an invite", () => {
    expect(parseHashRoute("#/signup?invite=code1")).toEqual({ page: "signup", invite: "code1" });
    expect(parseHashRoute("#/signup")).toEqual({ page: "signup", invite: null });
    expect(parseHashRoute("#/signup?invite=")).toEqual({ page: "signup", invite: null });
  });

  it("is null for a verify or reset link without a token", () => {
    expect(parseHashRoute("#/verify")).toBeNull();
    expect(parseHashRoute("#/verify?token=")).toBeNull();
    expect(parseHashRoute("#/reset?other=1")).toBeNull();
  });

  it("is null for no route", () => {
    expect(parseHashRoute("")).toBeNull();
    expect(parseHashRoute("#")).toBeNull();
    expect(parseHashRoute("#/")).toBeNull();
    expect(parseHashRoute("#/starred")).toBeNull();
    expect(parseHashRoute("#verify?token=a")).toBeNull();
  });

  it("ignores extra parameters", () => {
    expect(parseHashRoute("#/verify?utm=x&token=abc&more=1")).toEqual({ page: "verify", token: "abc" });
    expect(parseHashRoute("#/signup?ref=mail&invite=c")).toEqual({ page: "signup", invite: "c" });
  });

  it("decodes an encoded parameter", () => {
    expect(parseHashRoute("#/reset?token=a%2Bb")).toEqual({ page: "reset", token: "a+b" });
  });
});
