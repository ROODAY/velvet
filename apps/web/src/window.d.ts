import type { EngineClient } from "./engine/client";

declare global {
  interface Window {
    /** Test-only engine access (see testHook.ts). */
    __velvet?: Pick<EngineClient, "call" | "on"> & { readonly syncState: EngineClient["syncState"] };
  }
}
