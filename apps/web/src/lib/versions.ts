/** Which of the two is behind when the app's and the server's versions differ (by any part); null when they are the same. */
export function olderSide(app: string, server: string): "app" | "server" | null {
  if (app === server) return null;
  const [a, s] = [app, server].map((v) => v.split(/[.+-]/).map((part) => Number.parseInt(part, 10) || 0));
  for (let i = 0; i < 3; i++) {
    const d = (a![i] ?? 0) - (s![i] ?? 0);
    if (d !== 0) return d < 0 ? "app" : "server";
  }
  // Only a suffix differs ("1.0.0-rc.1"): the one that has it came first.
  return app.length > server.length ? "app" : "server";
}
