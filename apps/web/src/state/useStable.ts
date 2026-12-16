import { useMemo } from "react";

/** `value`, as the same object for as long as its JSON stays the same: for props and dependencies built while rendering. */
export function useStable<T>(value: T): T {
  const json = JSON.stringify(value);
  return useMemo(() => JSON.parse(json) as T, [json]);
}
