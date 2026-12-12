import { describe, expect, it } from "vitest";
import { BUSY_TEXT, EngineError } from "../engine/rpc";
import { removeDataMessage } from "./AccountDialog";
import { passwordErrorText } from "./PasswordPrompt";
import { signInErrorText } from "./SignInFlow";

describe("error text", () => {
  it("a busy refusal reads as something else changing this device's sync", () => {
    const busy = new EngineError({ kind: "invalid_input", message: "anything", code: "busy" });
    expect(passwordErrorText(busy)).toBe(BUSY_TEXT);
    expect(signInErrorText(busy)).toBe(BUSY_TEXT);
  });
});

describe("removeDataMessage", () => {
  it("warns about an unfinished key replacement's new key only when the device holds one", () => {
    expect(removeDataMessage(false)).toBe("Tasks that haven't synced are lost. Export them first if you need them.");
    expect(removeDataMessage(true)).toContain("new key of an unfinished key replacement: removing the data loses it.");
  });
});
