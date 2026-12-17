import { createContext, useContext, useState, type ReactNode } from "react";
import { HeldStore } from "./held";

const StoreContext = createContext<HeldStore>(new HeldStore());

/** The board's holds (see `HeldStore`). Cards read through `HeldStore.select`, to be drawn again only for their own rows. */
export function useHeldStore(): HeldStore {
  return useContext(StoreContext);
}

/** `hold` and `release` only: the same on every draw, so rows that use them aren't drawn again when a hold starts or ends. */
export function useHold(): Pick<HeldStore, "hold" | "release"> {
  return useHeldStore();
}

/** The board's completed rows kept on screen for a moment (see `withHeld`). */
export function HeldProvider({ children }: { children: ReactNode }) {
  const [store] = useState(() => new HeldStore());
  return <StoreContext.Provider value={store}>{children}</StoreContext.Provider>;
}
