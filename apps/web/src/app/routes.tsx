import { useMemo, useSyncExternalStore, type MouseEvent, type ReactNode } from "react";
import { parseRoute, routeHref, type Route } from "./route";

export type { Route } from "./route";

const NAV_EVENT = "velvet:navigate";

function subscribe(cb: () => void): () => void {
  window.addEventListener("popstate", cb);
  window.addEventListener(NAV_EVENT, cb);
  return () => {
    window.removeEventListener("popstate", cb);
    window.removeEventListener(NAV_EVENT, cb);
  };
}

// The address is the snapshot (stable between changes); callers parse it.
const snapshot = (): string => location.pathname + location.search;

/** The current page; any unknown address shows the All tasks board. */
export function useRoute(): Route {
  const at = useSyncExternalStore(subscribe, snapshot);
  return useMemo(() => {
    const q = at.indexOf("?");
    return q === -1 ? parseRoute(at, "") : parseRoute(at.slice(0, q), at.slice(q));
  }, [at]);
}

/** The address of `to` from here (keeping query parameters that aren't search's, such as `test=1`). */
export const hrefOf = (to: Route): string => routeHref(to, location.search);

/**
 * Goes to `to` as a new history entry with `state`; with `replace`, changes the current entry instead (keeping its state
 * unless `state` is given).
 */
export function navigate(to: Route, opts: { replace?: boolean; state?: unknown } = {}) {
  const href = hrefOf(to);
  if (opts.replace) history.replaceState(opts.state === undefined ? history.state : opts.state, "", href);
  else {
    if (href === snapshot()) return;
    history.pushState(opts.state ?? null, "", href);
  }
  window.dispatchEvent(new Event(NAV_EVENT));
}

/** A real anchor (middle-click and copy-link work) that navigates without a page load. */
export function RouteLink({ to, children, ...rest }: { to: Route; children: ReactNode } & Omit<React.ComponentProps<"a">, "href" | "onClick">) {
  const onClick = (e: MouseEvent<HTMLAnchorElement>) => {
    if (e.defaultPrevented || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
    e.preventDefault();
    navigate(to);
  };
  return (
    <a href={hrefOf(to)} onClick={onClick} {...rest}>
      {children}
    </a>
  );
}
