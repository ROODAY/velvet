import { describe, expect, it } from "vitest";
import { webDeviceName } from "./deviceName";

describe("webDeviceName", () => {
  const cases: [string, string, string][] = [
    [
      "Chrome on Windows",
      "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36",
      "Velvet web on Chrome, Windows",
    ],
    [
      "Edge on Windows",
      "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36 Edg/158.0.0.0",
      "Velvet web on Edge, Windows",
    ],
    ["Firefox on Linux", "Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0", "Velvet web on Firefox, Linux"],
    [
      "Safari on macOS",
      "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15",
      "Velvet web on Safari, macOS",
    ],
    [
      "Chrome on Android",
      "Mozilla/5.0 (Linux; Android 15; Pixel 9) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Mobile Safari/537.36",
      "Velvet web on Chrome, Android",
    ],
    [
      "Safari on iOS",
      "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1",
      "Velvet web on Safari, iOS",
    ],
    ["an empty string", "", "Velvet web on a browser, an unknown system"],
  ];
  for (const [name, ua, expected] of cases) {
    it(name, () => {
      expect(webDeviceName(ua)).toBe(expected);
    });
  }

  it("is at most 100 characters", () => {
    expect(webDeviceName("x".repeat(500)).length).toBeLessThanOrEqual(100);
  });
});
