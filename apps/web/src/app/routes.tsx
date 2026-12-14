import { useSyncExternalStore, type MouseEvent, type ReactNode } from "react";

export type Route = "/" | "/starred";

const NAV_EVENT = "velvet:navigate";

function subscribe(cb: () => void): () => void {
  window.addEventListener("popstate", cb);
  window.addEventListener(NAV_EVENT, cb);
  return () => {
    window.removeEventListener("popstate", cb);
    window.removeEventListener(NAV_EVENT, cb);
  };
}

const snapshot = (): Route => (location.pathname === "/starred" ? "/starred" : "/");

/** The current route; any unknown path shows the All tasks board. */
export function useRoute(): Route {
  return useSyncExternalStore(subscribe, snapshot);
}

export function navigate(to: Route) {
  if (snapshot() === to && location.pathname === to) return;
  history.pushState(null, "", to + location.search);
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
    <a href={to + location.search} onClick={onClick} {...rest}>
      {children}
    </a>
  );
}
